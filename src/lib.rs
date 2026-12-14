mod chips;
mod recipe;
mod storage;
#[cfg(target_arch = "wasm32")]
mod wasm;

use anyhow::{Context, Result, ensure};
use chips::Inputs;
use recipe::{Game, Target};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::Read,
    path::Path,
};

const LIMIT: usize = 192 * 1024 * 1024;
const TABLE: &str = include_str!("../data/games.json");

fn digest(buf: &[u8]) -> String {
    hex::encode(Sha256::digest(buf))
}
fn read_bounded(p: &Path) -> Result<Vec<u8>> {
    let file = File::open(p).with_context(|| format!("opening {}", p.display()))?;
    let len = file.metadata()?.len();
    ensure!(len <= LIMIT as u64, "oversize file {}", p.display());
    let mut buf = Vec::with_capacity(len as usize);
    file.take(len + 1).read_to_end(&mut buf)?;
    ensure!(buf.len() == len as usize, "file changed while reading");
    Ok(buf)
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Mode {
    Audit,
    Missing,
    Repair,
}
#[derive(Default, Debug)]
pub struct Stats {
    pub verified: usize,
    pub ready: usize,
    pub written: usize,
    pub kept: usize,
    pub missing: usize,
    pub errors: usize,
}

fn installed(root: &Path, t: &Target) -> Result<bool> {
    let p = storage::checked(root, &format!("Cores/{}/core.json", t.core))?;
    if !p.try_exists()? {
        return Ok(false);
    }
    let core: serde_json::Value = serde_json::from_slice(&read_bounded(&p)?)?;
    let meta = &core["core"]["metadata"];
    ensure!(
        meta["platform_ids"][0].as_str() == t.path.split('/').next(),
        "platform changed"
    );
    ensure!(
        meta["version"].as_str() == Some(t.version.as_str()),
        "supported version {} (found {})",
        t.version,
        meta["version"]
    );
    Ok(true)
}
fn valid(g: &Game, bytes: &[u8]) -> bool {
    g.size.is_none_or(|n| n == bytes.len()) && digest(bytes) == g.sha
}

fn obtain(root: &Path, g: &Game, inputs: &Inputs) -> Result<Option<Vec<u8>>> {
    if let Some(path) = inputs.images.get(&g.sha) {
        return Ok(Some(read_bounded(path)?));
    }
    // The two EmDav launchers can use the same bytes even when only one is installed.
    if g.targets.len() > 1 {
        for t in &g.targets {
            let p = storage::checked(root, &format!("Assets/{}", t.path))?;
            if p.try_exists()? {
                let data = read_bounded(&p)?;
                if valid(g, &data) {
                    return Ok(Some(data));
                }
            }
        }
    }
    if !g.reuse.is_empty() {
        let rel = &g.targets[0].path;
        let fields: Vec<_> = rel.splitn(3, '/').collect();
        let donors = if g.reuse == "sega" {
            let name = if fields[2] == "flickya.rom" {
                "flicky.rom"
            } else {
                fields[2]
            };
            vec![
                format!("segasys1/common/{name}"),
                format!("segasystem1/common/{name}"),
                rel.to_owned(),
            ]
        } else {
            vec![format!("{}/common/{}", fields[0], fields[2])]
        };
        for donor in donors {
            let p = storage::checked(root, &format!("Assets/{donor}"))?;
            if p.try_exists()? && p.metadata()?.len() < g.size.unwrap() as u64 {
                let data = g.convert(&read_bounded(&p)?, inputs)?;
                if valid(g, &data) {
                    return Ok(Some(data));
                }
            }
        }
    }
    if g.complete(inputs) {
        return Ok(Some(g.assemble(inputs)?));
    }
    Ok(None)
}

fn process(
    root: &Path,
    g: &Game,
    targets: &[&Target],
    inputs: &Inputs,
    mode: Mode,
    stats: &mut Stats,
    log: &mut impl FnMut(&str),
) -> Result<()> {
    let mut pending = vec![];
    for t in targets {
        let p = storage::checked(root, &format!("Assets/{}", t.path))?;
        let old = storage::current(&p)?;
        if old.as_deref() == Some(&g.sha) {
            stats.verified += 1;
            continue;
        }
        if old.is_some() && mode == Mode::Missing {
            stats.kept += 1;
            log(&format!("Kept different file  {}", t.path));
            continue;
        }
        pending.push((*t, old));
    }
    if pending.is_empty() {
        return Ok(());
    }
    let Some(bytes) = obtain(root, g, inputs)? else {
        stats.missing += pending.len();
        for (t, old) in pending {
            if old.is_some() {
                stats.kept += 1;
                log(&format!("No verified replacement for {}", t.path));
            }
        }
        return Ok(());
    };
    ensure!(
        valid(g, &bytes),
        "image hash mismatch. Check the input set and revision"
    );
    for (t, old) in pending {
        stats.ready += 1;
        if mode == Mode::Audit {
            let kind = if old.is_some() {
                "Repair available"
            } else {
                "Can install"
            };
            log(&format!("{kind}  {}", t.path));
        } else {
            storage::commit(root, &t.path, &bytes, &g.sha, old.as_deref())?;
            stats.written += 1;
            let kind = if old.is_some() {
                "Backed up and repaired"
            } else {
                "Installed"
            };
            log(&format!("{kind}  {}", t.path));
        }
    }
    Ok(())
}

pub fn run(root: &Path, mode: Mode, mut log: impl FnMut(&str)) -> Result<Stats> {
    log(&format!(
        "Pocket Arcade Builder {} / {mode:?}",
        env!("CARGO_PKG_VERSION")
    ));
    let games: Vec<Game> = serde_json::from_str(TABLE)?;
    let inputs = Inputs::scan(&storage::checked(root, "Assets/arcade-import")?, &mut log)?;
    let mut stats = Stats::default();
    let mut cores = HashMap::new();
    let mut needs = BTreeMap::<&str, Vec<String>>::new();
    for g in &games {
        let targets: Vec<_> = g
            .targets
            .iter()
            .filter(|t| {
                *cores
                    .entry(&t.core)
                    .or_insert_with(|| match installed(root, t) {
                        Ok(v) => v,
                        Err(e) => {
                            log(&format!("Skipped {} ({e:#})", t.core));
                            false
                        }
                    })
            })
            .collect();
        if targets.is_empty() {
            continue;
        }
        let prev = stats.missing;
        if let Err(err) = process(root, g, &targets, &inputs, mode, &mut stats, &mut log) {
            stats.errors += 1;
            log(&format!("Failed {} ({err:#})", targets[0].path));
        }
        if stats.missing > prev {
            let label = if g.has_recipe() {
                g.archives.join(" + ")
            } else {
                format!(
                    "{} (finished ROM)",
                    targets[0].path.rsplit('/').next().unwrap()
                )
            };
            needs.entry(&targets[0].core).or_default().push(label);
        }
    }
    let count = cores.values().filter(|&&v| v).count();
    if count == 0 {
        log("No supported core versions found. Install the cores first.")
    }
    for (core, list) in needs {
        log(&format!(
            "{core} needs {} set(s). Example input: {}",
            list.len(),
            list[0]
        ));
    }
    log(&format!(
        "{count} cores | {} verified | {} buildable | {} written | {} conflicting files kept | {} need inputs | {} errors",
        stats.verified, stats.ready, stats.written, stats.kept, stats.missing, stats.errors
    ));
    if stats.missing > 0 {
        log(
            "Put ZIPs, loose chips or verified .rom files in Assets/arcade-import. See GAMES.md for all inputs.",
        )
    }
    Ok(stats)
}

#[cfg(test)]
mod tests;

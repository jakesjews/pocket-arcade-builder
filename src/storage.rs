use crate::{digest, read_bounded};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File},
    io::Write,
    path::{Component, Path, PathBuf},
};

// Only compiled-in paths are passed here. Reject symlinks even on the native test host.
pub fn checked(root: &Path, rel: &str) -> Result<PathBuf> {
    let mut p = root.to_path_buf();
    for seg in Path::new(rel).components() {
        ensure!(matches!(seg, Component::Normal(_)), "unsafe relative path");
        p.push(seg);
        match p.symlink_metadata() {
            Ok(m) => ensure!(!m.is_symlink(), "symlink in {}", p.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(e.into()),
        }
    }
    ensure!(
        Path::new(rel)
            .components()
            .all(|s| matches!(s, Component::Normal(_))),
        "invalid path"
    );
    Ok(root.join(rel))
}
pub fn current(p: &Path) -> Result<Option<String>> {
    if !p.try_exists()? {
        return Ok(None);
    }
    Ok(Some(digest(&read_bounded(p)?)))
}
fn write_new(p: &Path, bytes: &[u8], sha: &str) -> Result<()> {
    let mut f = File::create_new(p).with_context(|| format!("cannot create {}", p.display()))?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    ensure!(
        current(p)?.as_deref() == Some(sha),
        "readback failed for {}",
        p.display()
    );
    Ok(())
}
pub fn commit(
    root: &Path,
    rel: &str,
    bytes: &[u8],
    expected: &str,
    original: Option<&str>,
) -> Result<()> {
    let dst = checked(root, &format!("Assets/{rel}"))?;
    ensure!(digest(bytes) == expected, "refusing unverified image");
    fs::create_dir_all(dst.parent().unwrap())?;
    if let Some(old) = original {
        let backup = checked(root, &format!("Backups/PocketArcade/{rel}.{old}.bak"))?;
        fs::create_dir_all(backup.parent().unwrap())?;
        if !backup.try_exists()? {
            let existing = read_bounded(&dst)?;
            ensure!(digest(&existing) == old, "source changed before backup");
            write_new(&backup, &existing, old)?;
        }
        ensure!(
            current(&backup)?.as_deref() == Some(old),
            "backup does not match, original kept"
        );
    }
    let tmp = dst.with_extension("rom.arcade-part");
    write_new(&tmp, bytes, expected)?;
    ensure!(
        current(&dst)?.as_deref() == original,
        "destination changed, keeping both files"
    );
    fs::rename(&tmp, &dst).with_context(|| format!("cannot install {}", dst.display()))?;
    ensure!(
        current(&dst)?.as_deref() == Some(expected),
        "final readback failed"
    );
    Ok(())
}

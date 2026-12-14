//! Read ZIP members by CRC without extracting names from untrusted archives.
use crate::{LIMIT, digest, read_bounded};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufReader, Read},
    path::{Path, PathBuf},
};
use zip::ZipArchive;

#[derive(Default)]
pub struct Inputs {
    parts: HashMap<u32, (PathBuf, Option<usize>)>,
    pub images: HashMap<String, PathBuf>,
}

impl Inputs {
    pub fn scan(path: &Path, log: &mut impl FnMut(&str)) -> Result<Self> {
        let mut index = Self::default();
        if !path.try_exists()? {
            return Ok(index);
        }
        let mut paths = fs::read_dir(path)?
            .map(|e| e.map(|e| e.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        paths.sort();
        for p in paths {
            if p.file_name().unwrap().to_string_lossy().starts_with('.')
                || !p.symlink_metadata()?.is_file()
            {
                continue;
            }
            if let Err(e) = index.add(&p) {
                log(&format!("Ignored {} ({e:#})", p.display()));
            }
        }
        Ok(index)
    }
    fn add(&mut self, path: &Path) -> Result<()> {
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        if ext == "zip" {
            ensure!(
                path.metadata()?.len() <= 1024 * 1024 * 1024,
                "ZIP exceeds 1 GiB"
            );
            let zip = ZipArchive::new(BufReader::new(File::open(path)?))?;
            ensure!(zip.len() <= 65536, "too many members");
            for i in 0..zip.len() {
                let entry = zip.by_index_data(i)?;
                if entry.size() > 0 && entry.size() <= LIMIT as u64 {
                    self.parts
                        .entry(entry.crc32())
                        .or_insert_with(|| (path.to_owned(), Some(i)));
                }
            }
        } else if !matches!(ext.as_str(), "txt" | "md" | "json" | "7z") {
            let data = read_bounded(path)?;
            self.parts
                .insert(crc32fast::hash(&data), (path.to_owned(), None));
            if ext == "rom" {
                self.images.insert(digest(&data), path.to_owned());
            }
        }
        Ok(())
    }
    pub fn contains(&self, crc: u32) -> bool {
        self.parts.contains_key(&crc)
    }
    pub fn get(&self, crc: u32) -> Result<Vec<u8>> {
        let (path, idx) = self
            .parts
            .get(&crc)
            .with_context(|| format!("missing chip {crc:08x}"))?;
        let bytes = if let Some(i) = idx {
            let mut zip = ZipArchive::new(BufReader::new(File::open(path)?))?;
            let part = zip.by_index(*i)?;
            let size = part.size() as usize;
            ensure!(size <= LIMIT, "oversized member");
            let mut buf = Vec::with_capacity(size);
            part.take(size as u64 + 1).read_to_end(&mut buf)?;
            ensure!(buf.len() == size, "ZIP member size mismatch");
            buf
        } else {
            read_bounded(path)?
        };
        ensure!(crc32fast::hash(&bytes) == crc, "bad CRC for {crc:08x}");
        Ok(bytes)
    }
}

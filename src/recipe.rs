//! Declarative layouts compiled from upstream descriptors in tools/catalog.py.
use crate::{LIMIT, chips::Inputs};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize)]
pub struct Target {
    pub core: String,
    pub version: String,
    pub path: String,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Part {
    crc: Option<u32>,
    hex: String,
    offset: usize,
    length: Option<usize>,
    repeat: Option<usize>,
    ascii: bool,
    map: String,
    lanes: Vec<Part>,
    at: usize,
    region: String,
    gfx: bool,
    step: usize,
}

#[derive(Deserialize)]
struct Galaxy {
    sizes: HashMap<String, usize>,
    fill: u8,
    controls: u8,
    board: u8,
    transform: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Game {
    pub targets: Vec<Target>,
    pub archives: Vec<String>,
    pub sha: String,
    pub size: Option<usize>,
    #[serde(default)]
    parts: Vec<Part>,
    #[serde(default)]
    prefix: String,
    #[serde(default)]
    pub reuse: String,
    patch: Option<Part>,
    #[serde(default)]
    checksum: bool,
    #[serde(default)]
    toki: bool,
    ssv: Option<usize>,
    galaxian: Option<Galaxy>,
    speech: Option<String>,
    upl: Option<Upl>,
}

impl Part {
    fn bytes(&self, index: &Inputs) -> Result<Vec<u8>> {
        if !self.lanes.is_empty() {
            return interleave(&self.lanes, index);
        }
        let mut bytes = if let Some(crc) = self.crc {
            let mut src = index.get(crc)?;
            let end = if let Some(n) = self.length {
                self.offset.checked_add(n).context("bad length")?
            } else {
                src.len()
            };
            ensure!(
                self.offset <= end && end <= src.len(),
                "chip slice exceeds {crc:08x}"
            );
            src.truncate(end);
            if self.offset > 0 {
                src.drain(..self.offset);
            }
            if self.ascii {
                src.retain(|b| !b.is_ascii_whitespace());
                hex::decode(src)?
            } else {
                src
            }
        } else {
            hex::decode(&self.hex)?
        };
        if let Some(n) = self.repeat {
            ensure!(bytes.len().saturating_mul(n) <= LIMIT, "repeat too large");
            if bytes.len() == 1 {
                bytes.resize(n, bytes[0]);
            } else {
                bytes = bytes.repeat(n);
            }
        }
        Ok(bytes)
    }
}

// MRA maps count lanes from the right. A single '12' swaps adjacent bytes.
fn interleave(parts: &[Part], inputs: &Inputs) -> Result<Vec<u8>> {
    let width = parts[0].map.len();
    ensure!((1..=8).contains(&width), "invalid lane width");
    let mut out = Vec::new();
    let mut filled = vec![false; width];
    for p in parts {
        let data = p.bytes(inputs)?;
        let map = p.map.as_bytes();
        ensure!(
            map.len() == width && map.iter().all(u8::is_ascii_digit),
            "invalid lane map"
        );
        let step = (*map.iter().max().unwrap() - b'0') as usize;
        ensure!(
            step > 0 && data.len().is_multiple_of(step),
            "invalid lane stride"
        );
        let size = data.len() / step * width;
        ensure!(size <= LIMIT && size > 0, "invalid interleave length");
        if out.is_empty() {
            out.resize(size, 0);
        }
        ensure!(size == out.len(), "mismatched lane lengths");
        for (lane, &v) in map.iter().rev().enumerate() {
            if v == b'0' {
                continue;
            }
            ensure!(!filled[lane], "duplicate lane");
            filled[lane] = true;
            let start = (v - b'1') as usize;
            for (dst, src) in out[lane..]
                .iter_mut()
                .step_by(width)
                .zip(data[start..].iter().step_by(step))
            {
                *dst = *src
            }
        }
    }
    ensure!(filled.iter().all(|b| *b), "unfilled lane");
    Ok(out)
}

impl Game {
    pub fn has_recipe(&self) -> bool {
        !self.parts.is_empty()
    }
    pub fn complete(&self, index: &Inputs) -> bool {
        !self.parts.is_empty()
            && self
                .parts
                .iter()
                .flat_map(|p| std::iter::once(p).chain(&p.lanes))
                .filter_map(|p| p.crc)
                .all(|x| index.contains(x))
    }

    pub fn assemble(&self, index: &Inputs) -> Result<Vec<u8>> {
        if let Some(u) = &self.upl {
            return u.build(&self.parts, index);
        }
        if let Some(g) = &self.galaxian {
            return g.build(&self.parts, index);
        }
        if let Some(quarter) = self.ssv {
            let mut out = vec![0; self.size.unwrap()];
            for p in &self.parts {
                for (i, b) in p.bytes(index)?.into_iter().enumerate() {
                    let pos = if p.gfx {
                        let addr = p.at + i;
                        let w = addr % quarter;
                        w / 4 * 16 + addr / quarter * 4 + w % 4
                    } else {
                        p.at + i * p.step
                    };
                    *out.get_mut(pos).context("SSV chip exceeds region")? = b;
                }
            }
            return Ok(out);
        }
        let mut out = hex::decode(&self.prefix)?;
        for p in &self.parts {
            let data = p.bytes(index)?;
            ensure!(out.len() + data.len() <= LIMIT, "assembled image too large");
            out.extend_from_slice(&data);
        }
        if let Some(game) = &self.speech {
            ensure!(out.len() == 33280, "wrong speech image length");
            if game == "gorf" {
                out[0x33fb] = 0x14;
            }
            let table = decode_speech(&out[32768..])?;
            out[32768..].copy_from_slice(&table);
        }
        if self.checksum {
            let n = self.size.unwrap() - 4;
            ensure!(out.len() <= n, "payload exceeds container");
            out.resize(n, 0);
            out.extend_from_slice(&crc32fast::hash(&out).to_be_bytes());
        }
        if self.toki {
            encode_tiles(&mut out)?;
        }
        if self.reuse == "sega" {
            self.finish_sega(&mut out, index)?;
        }
        Ok(out)
    }

    fn finish_sega(&self, out: &mut Vec<u8>, index: &Inputs) -> Result<()> {
        let n = self.size.unwrap();
        ensure!(out.len() <= n, "Sega payload too long");
        out.resize(n, 0);
        if let Some(p) = &self.patch {
            let bytes = p.bytes(index)?;
            out.get_mut(p.at..p.at + bytes.len())
                .context("table exceeds image")?
                .copy_from_slice(&bytes);
        }
        Ok(())
    }

    pub fn convert(&self, body: &[u8], index: &Inputs) -> Result<Vec<u8>> {
        let mut out = hex::decode(&self.prefix)?;
        if self.reuse == "sega" {
            out.extend_from_slice(body);
            self.finish_sega(&mut out, index)?;
        } else {
            for p in self.parts.iter().take_while(|p| !p.hex.is_empty()) {
                out.extend(p.bytes(index)?)
            }
            out.extend_from_slice(body);
            let suffix = self
                .parts
                .iter()
                .rposition(|p| p.hex.is_empty())
                .context("no chip data")?;
            for p in &self.parts[suffix + 1..] {
                out.extend(p.bytes(index)?)
            }
        }
        Ok(out)
    }
}

// The Toki loader expects a first-occurrence dictionary of 8x8 character tiles.
fn encode_tiles(out: &mut [u8]) -> Result<()> {
    let region = out
        .get_mut(0x290000..0x2b0000)
        .context("missing character region")?;
    let mut seen = HashMap::new();
    let mut table = Vec::new();
    let mut ids = Vec::new();
    for i in 0..4096 {
        let mut tile = [0; 32];
        for j in 0..8 {
            let off = i * 16 + j * 2;
            tile[j * 4..j * 4 + 2].copy_from_slice(&region[off..off + 2]);
            tile[j * 4 + 2..j * 4 + 4].copy_from_slice(&region[65536 + off..65538 + off]);
        }
        let id = seen.entry(tile).or_insert_with(|| {
            table.extend_from_slice(&tile);
            (table.len() / 32 - 1) as u16
        });
        ids.extend_from_slice(&id.to_be_bytes());
    }
    ensure!(seen.len() == 2080, "unexpected tile count");
    region.fill(0);
    region[..8].copy_from_slice(b"TCD3\0\x01\x08\x20");
    region[16..8208].copy_from_slice(&ids);
    region[8208..8208 + table.len()].copy_from_slice(&table);
    ensure!(crc32fast::hash(region) == 0x9eae18f8, "tile CRC mismatch");
    Ok(())
}

impl Galaxy {
    fn build(&self, parts: &[Part], index: &Inputs) -> Result<Vec<u8>> {
        let mut regions: HashMap<_, _> = self
            .sizes
            .iter()
            .map(|(n, &len)| {
                (
                    n.as_str(),
                    vec![if n == "maincpu" { self.fill } else { 0 }; len],
                )
            })
            .collect();
        for p in parts {
            let src = p.bytes(index)?;
            let buf = regions
                .get_mut(p.region.as_str())
                .context("unknown Galaxian region")?;
            buf.get_mut(p.at..p.at + src.len())
                .context("region overflow")?
                .copy_from_slice(&src);
        }
        let mut main = regions.remove("maincpu").unwrap();
        let mut gfx = regions.remove("gfx1").unwrap();
        match self.transform.as_str() {
            "mooncrst" => {
                for (i, b) in main.iter_mut().take(0x4000).enumerate() {
                    *b ^= ((*b & 2) << 5) ^ ((*b & 32) >> 3);
                    if i % 2 == 0 {
                        *b = (*b & 0xbb) | ((*b & 4) << 4) | ((*b & 64) >> 4);
                    }
                }
            }
            "victoryc" => {
                for (i, b) in main.iter_mut().enumerate() {
                    let mut v = *b;
                    for (mask, xor) in [(128, 128), (32, 4), (4, 64), (1, 8)] {
                        if i & mask != 0 {
                            v ^= xor
                        }
                    }
                    *b = [6, 3, 5, 4, 2, 7, 1, 0]
                        .into_iter()
                        .fold(0, |sum, bit| (sum << 1) | ((v >> bit) & 1));
                }
            }
            "separate_gfx" => {
                let other = &regions["gfx2"];
                gfx = [&gfx[..2048], &other[..2048], &gfx[2048..], &other[2048..]].concat();
            }
            "none" => (),
            _ => anyhow::bail!("unknown Galaxian transform"),
        }
        main.resize(65536, 0);
        let mut out = vec![0; 64];
        out[..8].copy_from_slice(&[b'G', b'X', b'H', b'W', 1, self.board, self.controls, 0]);
        for (i, region) in [main, gfx, regions.remove("proms").unwrap()]
            .iter()
            .enumerate()
        {
            out[8 + 4 * i..12 + 4 * i].copy_from_slice(&(region.len() as u32).to_be_bytes());
            out[28 + 4 * i..32 + 4 * i].copy_from_slice(&crc32fast::hash(region).to_be_bytes());
            out.extend_from_slice(region);
        }
        let len = out.len() as u32;
        out[48..52].copy_from_slice(&len.to_be_bytes());
        let sum = crc32fast::hash(&out[..52]);
        out[52..56].copy_from_slice(&sum.to_be_bytes());
        Ok(out)
    }
}

// Votrax SC-01 bit positions, in Pocket coefficient order. See NOTICES.md.
fn decode_speech(raw: &[u8]) -> Result<[u8; 512]> {
    let mut table = [0; 512];
    let mut seen = 0u64;
    for record in raw.as_chunks::<8>().0 {
        let word = u64::from_le_bytes(*record);
        let index = ((word >> 56) & 63) as usize;
        ensure!(seen & (1 << index) == 0, "duplicate phoneme");
        seen |= 1 << index;
        let field = |bits: &[u32]| bits.iter().fold(0u64, |v, b| (v << 1) | ((word >> b) & 1));
        let mut value = 0;
        for (n, i) in [0, 2, 4, 5, 1, 6, 3].into_iter().enumerate() {
            value |= field(&[i, i + 7, i + 14, i + 21]) << (4 * n);
        }
        value |= field(&[35, 33, 31, 29]) << 28 | field(&[34, 32, 30, 28]) << 32;
        value |= (field(&[37, 38, 39, 40, 41, 42, 43]) ^ 127) << 36 | field(&[36]) << 43;
        if matches!(index, 3 | 62) {
            value |= 1 << 44
        }
        table[8 * index..8 * index + 8].copy_from_slice(&value.to_le_bytes());
    }
    ensure!(seen == u64::MAX, "incomplete speech table");
    Ok(table)
}

#[derive(Deserialize)]
struct Upl {
    mode: u8,
    sizes: HashMap<String, usize>,
}

impl Upl {
    fn build(&self, parts: &[Part], index: &Inputs) -> Result<Vec<u8>> {
        let mut regions: HashMap<_, _> = self
            .sizes
            .iter()
            .map(|(k, &n)| (k.as_str(), vec![0; n]))
            .collect();
        for p in parts {
            let data = p.bytes(index)?;
            let buf = regions
                .get_mut(p.region.as_str())
                .context("unknown UPL region")?;
            buf.get_mut(p.at..p.at + data.len())
                .context("UPL region overflow")?
                .copy_from_slice(&data);
        }
        if self.mode == 0 {
            let mut sound = regions.remove("soundcpu").unwrap();
            let mut ops = vec![0; 65536];
            if let Some(key) = regions.get("soundcpu:key") {
                ensure!(
                    key.len() == 8192 && sound.len() == 65536,
                    "unexpected MC8123 input sizes"
                );
                let lut = include_bytes!("../data/mc8123.bin");
                for (a, b) in sound.iter_mut().take(32768).enumerate() {
                    let k = [15, 14, 13, 12, 11, 10, 8, 6, 4, 2, 1, 0]
                        .into_iter()
                        .fold(0usize, |v, i| (v << 1) | ((a >> i) & 1));
                    ops[a] = lut[65536 + 256 * key[k] as usize + *b as usize];
                    *b = lut[256 * key[k | 4096] as usize + *b as usize];
                }
            } else {
                ensure!(sound.len() == 131072, "unexpected decoded audio size");
                ops[..32768].copy_from_slice(&sound[65536..98304]);
                sound.truncate(65536);
            }
            ops.extend_from_slice(&regions["pcm"]);
            regions.insert("tiles2", ops);
            regions.insert("soundcpu", sound);
        }
        let mut image = Vec::with_capacity(2260996);
        for (name, len) in [
            ("maincpu", 0x50000),
            ("soundcpu", 0x10000),
            ("tiles1", 0x80000),
            ("tiles2", 0x80000),
            ("tiles3", 0x80000),
            ("chars", 0x8000),
            ("sprites", 0x40000),
        ] {
            let mut data = regions.remove(name).unwrap_or_default();
            if matches!(self.mode, 0 | 1 | 5) && matches!(name, "chars" | "sprites" | "tiles1") {
                let n = if name == "chars" { 8192 } else { 16384 };
                ensure!(data.len().is_multiple_of(n * 2), "bad graphics block size");
                let mut swapped = Vec::with_capacity(data.len());
                for block in data.chunks_exact(n * 2) {
                    for i in 0..n {
                        swapped.extend_from_slice(&[block[i], block[n + i]]);
                    }
                }
                data = swapped;
                if data.len() == 0x30000 {
                    data.extend_from_within(..0x10000)
                }
            }
            if name == "sprites" && data.len() == 0x20000 {
                data.extend_from_within(..)
            }
            ensure!(data.len() <= len, "oversize UPL region");
            data.resize(len, 0);
            image.extend(data);
        }
        image.extend_from_slice(&[b'U', b'P', b'L', self.mode]);
        Ok(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speech_records_use_phoneme_index() {
        let records: Vec<u8> = (0..64u64)
            .rev()
            .flat_map(|n| ((n << 56) | ((n & 1) << 43)).to_le_bytes())
            .collect();
        let table = decode_speech(&records).unwrap();
        for n in 0..64 {
            let val = u64::from_le_bytes(table[n * 8..n * 8 + 8].try_into().unwrap());
            assert_eq!((val >> 36) & 127, 127 - (n % 2) as u64);
            assert_eq!(val >> 44, u64::from(matches!(n, 3 | 62)));
        }
        assert!(decode_speech(&[0; 512]).is_err());
    }
}

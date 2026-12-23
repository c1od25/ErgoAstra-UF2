use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Identity {
    pub target: String,
    pub board: String,
    pub lineage: String,
    pub version: String,
    pub build: String,
}

impl Identity {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let end = bytes
            .iter()
            .position(|&b| b == 0)
            .context("unterminated identity")?;
        ensure!(end < 46, "oversize identity");
        let fields: Vec<_> = std::str::from_utf8(&bytes[..end])?.split(':').collect();
        let ["EAU1", target, board, lineage, version, build] = fields[..] else {
            bail!("invalid application identity")
        };
        let parts: Vec<_> = version
            .strip_prefix('v')
            .context("version")?
            .split('.')
            .collect();
        ensure!(
            parts.len() == 3
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())),
            "bad version"
        );
        ensure!(
            build.len() == 16 && hex::decode(build).is_ok(),
            "bad build ID"
        );
        match (target, board, lineage) {
            ("00030101" | "00030201" | "00030302", "051", "N")
            | ("01010101" | "01010201" | "01010301", "NN2", "E") => (),
            _ => bail!("unsupported target, hardware or radio profile"),
        }
        Ok(Self {
            target: target.into(),
            board: board.into(),
            lineage: lineage.into(),
            version: version.into(),
            build: build.into(),
        })
    }

    pub fn model(&self) -> &'static str {
        if self.lineage == "N" {
            "EA3"
        } else {
            "EAair"
        }
    }

    pub fn role(&self) -> &'static str {
        match &self.target[4..6] {
            "01" => "left",
            "02" => "right",
            _ => "dongle",
        }
    }

    pub fn esp(&self) -> bool {
        self.target == "00030302"
    }
}

#[derive(Deserialize)]
struct Index {
    schema: u32,
    model: String,
    images: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    file: String,
    sha256: String,
    #[serde(flatten)]
    id: Identity,
}

#[derive(Debug)]
pub struct Image {
    pub id: Identity,
    pub sha256: String,
    pub data: Vec<u8>,
}

fn word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

pub(crate) fn parse_uf2(data: &[u8]) -> Result<Identity> {
    let (blocks, tail) = data.as_chunks::<512>();
    ensure!(!blocks.is_empty() && tail.is_empty(), "invalid UF2 length");
    let family = word(data, 28);
    let (mut next, limit) = match family {
        0xada52840 => (0x26000, 0xec000),
        0xc47e5767 => (0, 0x200000),
        _ => bail!("unsupported UF2 family"),
    };
    let mut payload = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        let (address, size) = (word(b, 12), word(b, 16));
        ensure!(
            word(b, 0) == 0x0a324655
                && word(b, 4) == 0x9e5d5157
                && word(b, 508) == 0x0ab16f30
                && word(b, 8) == 0x2000
                && word(b, 28) == family
                && word(b, 20) == i as u32
                && word(b, 24) as usize == data.len() / 512
                && size == 256
                && (i != 0 || address == next)
                && address >= next
                && address % 256 == 0
                && address <= limit - size,
            "invalid UF2 block {i}"
        );
        if address != next {
            payload.push(0);
        }
        payload.extend_from_slice(&b[32..32 + size as usize]);
        next = address + size;
    }
    let mut matches = payload
        .windows(5)
        .enumerate()
        .filter(|(_, b)| *b == b"EAU1:");
    let (start, _) = matches
        .next()
        .context("not an updater application (unsupported image)")?;
    ensure!(matches.next().is_none(), "multiple identities");
    let id = Identity::parse(&payload[start..])?;
    ensure!(id.esp() == (family == 0xc47e5767), "chip family mismatch");
    Ok(id)
}

fn read_image(file: &Path, sha: &str) -> Result<Image> {
    ensure!(
        file.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("uf2"))
            && !file
                .to_string_lossy()
                .to_lowercase()
                .contains("settings_reset"),
        "expected an application UF2"
    );
    ensure!(
        file.is_file() && file.metadata()?.len() <= 4194304,
        "missing or oversize image"
    );
    let data = fs::read(file)?;
    let sha256 = hex::encode(Sha256::digest(&data));
    ensure!(
        sha256.eq_ignore_ascii_case(sha),
        "SHA256 mismatch: {}",
        file.display()
    );
    let id = parse_uf2(&data).with_context(|| file.display().to_string())?;
    Ok(Image { id, sha256, data })
}

fn checksum(path: &Path) -> Result<String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .context("invalid filename")?;
    let text = fs::read_to_string(path.with_file_name("SHA256SUMS"))
        .context("missing SHA256SUMS; use --sha256 with a standalone file")?;
    let mut rows = text
        .lines()
        .filter_map(|l| l.split_once("  "))
        .filter(|(_, n)| *n == name);
    let hash = rows.next().context("missing SHA256SUMS entry")?.0;
    ensure!(rows.next().is_none(), "duplicate checksum");
    Ok(hash.into())
}

pub fn load(path: &Path, sha: Option<&str>) -> Result<Vec<Image>> {
    if !path.is_dir() {
        let expected = match sha {
            Some(s) => s.to_owned(),
            None => checksum(path)?,
        };
        return Ok(vec![read_image(path, &expected)?]);
    }
    ensure!(sha.is_none(), "--sha256 requires --file");
    let index: Index = serde_json::from_slice(&fs::read(path.join("firmware.json"))?)?;
    ensure!(
        index.schema == 1 && index.images.len() == 3,
        "expected a v1 three-application package"
    );
    let mut images: Vec<Image> = Vec::new();
    for entry in index.images {
        ensure!(
            entry
                .file
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
            "unsafe filename"
        );
        let file = path.join(entry.file);
        ensure!(
            checksum(&file)? == entry.sha256,
            "manifest checksum mismatch"
        );
        let img = read_image(&file, &entry.sha256)?;
        ensure!(
            img.id == entry.id && img.id.model() == index.model,
            "manifest identity mismatch"
        );
        ensure!(images.iter().all(|other| other.id.version==img.id.version && other.id.role()!=img.id.role()),"duplicate role or mixed versions");
        images.push(img);
    }
    Ok(images)
}

#[cfg(test)]
mod host_tests;

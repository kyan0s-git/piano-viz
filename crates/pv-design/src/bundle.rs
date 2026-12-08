//! `.pvd` Design bundles: a zip holding `design.toml` and its assets.
//!
//! A small reader and writer for the part of the zip format bundles use
//! (stored and deflated entries, no encryption, no zip64), so sharing a
//! Design needs no zip library. Bundles come from strangers: every name is
//! checked for escapes, sizes are capped, and checksums are verified.

use crate::{Design, DesignError, Loaded};
use std::path::{Component, Path, PathBuf};

/// Limits that keep a hostile bundle from filling the disk.
const MAX_ENTRIES: usize = 256;
const MAX_TOTAL: u64 = 256 << 20;

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;

fn bad(msg: impl Into<String>) -> DesignError {
    DesignError::Bundle(msg.into())
}

fn u16_at(b: &[u8], i: usize) -> Result<u16, DesignError> {
    b.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| bad("truncated"))
}

fn u32_at(b: &[u8], i: usize) -> Result<u32, DesignError> {
    b.get(i..i + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| bad("truncated"))
}

/// A name inside the bundle that stays inside it once extracted.
fn safe_name(name: &str) -> bool {
    let p = Path::new(name);
    !name.is_empty()
        && !name.contains('\\')
        && !name.contains(':')
        && p.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// Every file in a zip, as (name, contents). Directories are skipped.
pub fn read_zip(b: &[u8]) -> Result<Vec<(String, Vec<u8>)>, DesignError> {
    // The end record sits in the last 64 KiB plus its own 22 bytes.
    let from = b.len().saturating_sub(22 + 0xFFFF);
    let end = (from..b.len().saturating_sub(21))
        .rev()
        .find(|&i| u32_at(b, i).ok() == Some(END))
        .ok_or_else(|| bad("not a zip file"))?;
    let count = u16_at(b, end + 10)? as usize;
    let mut at = u32_at(b, end + 16)? as usize;
    if count > MAX_ENTRIES {
        return Err(bad(format!("{count} files is more than a Design needs")));
    }
    let mut out = Vec::new();
    let mut total = 0u64;
    for _ in 0..count {
        if u32_at(b, at)? != CENTRAL {
            return Err(bad("damaged directory"));
        }
        let flags = u16_at(b, at + 8)?;
        let method = u16_at(b, at + 10)?;
        let crc = u32_at(b, at + 16)?;
        let csize = u32_at(b, at + 20)? as usize;
        let usize_ = u32_at(b, at + 24)? as u64;
        let (nlen, elen, clen) = (
            u16_at(b, at + 28)? as usize,
            u16_at(b, at + 30)? as usize,
            u16_at(b, at + 32)? as usize,
        );
        let local = u32_at(b, at + 42)? as usize;
        let name = b.get(at + 46..at + 46 + nlen).ok_or_else(|| bad("truncated"))?;
        let name = String::from_utf8_lossy(name).into_owned();
        at += 46 + nlen + elen + clen;
        if name.ends_with('/') {
            continue;
        }
        if flags & 1 != 0 {
            return Err(bad(format!("{name} is encrypted")));
        }
        if !safe_name(&name) {
            return Err(bad(format!("{name} would land outside the bundle")));
        }
        total += usize_;
        if total > MAX_TOTAL {
            return Err(bad("bundle unpacks to more than 256 MB"));
        }
        if u32_at(b, local)? != LOCAL {
            return Err(bad(format!("{name}: damaged entry")));
        }
        let data_at =
            local + 30 + u16_at(b, local + 26)? as usize + u16_at(b, local + 28)? as usize;
        let raw =
            b.get(data_at..data_at + csize).ok_or_else(|| bad(format!("{name}: truncated")))?;
        let data = match method {
            0 => raw.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, usize_ as usize)
                .map_err(|_| bad(format!("{name}: can't decompress")))?,
            m => return Err(bad(format!("{name}: compression method {m} isn't supported"))),
        };
        if data.len() as u64 != usize_ || crc32fast::hash(&data) != crc {
            return Err(bad(format!("{name}: checksum mismatch")));
        }
        out.push((name, data));
    }
    Ok(out)
}

/// Write files as a zip: text deflated, images (already compressed) stored.
pub fn write_zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let crc = crc32fast::hash(data);
        let deflate =
            !name.ends_with(".png") && !name.ends_with(".jpg") && !name.ends_with(".jpeg");
        let packed =
            if deflate { miniz_oxide::deflate::compress_to_vec(data, 8) } else { data.clone() };
        let (method, body) =
            if deflate && packed.len() < data.len() { (8u16, packed) } else { (0, data.clone()) };
        let offset = out.len() as u32;
        let head = |sig: u32, v: &mut Vec<u8>| {
            v.extend_from_slice(&sig.to_le_bytes());
            if sig == CENTRAL {
                v.extend_from_slice(&20u16.to_le_bytes()); // made by
            }
            v.extend_from_slice(&20u16.to_le_bytes()); // needed
            v.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
            v.extend_from_slice(&method.to_le_bytes());
            v.extend_from_slice(&0u16.to_le_bytes()); // time
            v.extend_from_slice(&0x21u16.to_le_bytes()); // date: 1980-01-01
            v.extend_from_slice(&crc.to_le_bytes());
            v.extend_from_slice(&(body.len() as u32).to_le_bytes());
            v.extend_from_slice(&(data.len() as u32).to_le_bytes());
            v.extend_from_slice(&(name.len() as u16).to_le_bytes());
            v.extend_from_slice(&0u16.to_le_bytes()); // extra
        };
        head(LOCAL, &mut out);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&body);
        head(CENTRAL, &mut central);
        central.extend_from_slice(&[0; 6]); // comment length, disk, internal attributes
        central.extend_from_slice(&0u32.to_le_bytes()); // external attributes
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_at = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&END.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    let n = (files.len() as u16).to_le_bytes();
    out.extend_from_slice(&n);
    out.extend_from_slice(&n);
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Open a `.pvd`: unpack it to a cache folder named by its contents, then
/// load it like a bundle folder. Reopening the same bundle reuses the folder.
pub fn open(path: &Path) -> Result<Loaded, DesignError> {
    let bytes = std::fs::read(path)
        .map_err(|source| DesignError::Io { path: path.display().to_string(), source })?;
    let files = read_zip(&bytes).map_err(|e| bad(format!("{}: {e}", path.display())))?;
    // A bundle zipped from its folder has everything under one top folder.
    let toml = files
        .iter()
        .map(|(n, _)| n.as_str())
        .filter(|n| n.ends_with("design.toml"))
        .min_by_key(|n| n.len())
        .ok_or_else(|| bad(format!("{}: no design.toml inside", path.display())))?;
    let root = toml.strip_suffix("design.toml").unwrap_or("").to_owned();
    let dir = std::env::temp_dir().join("piano-viz-designs").join(format!(
        "{:08x}{:x}",
        crc32fast::hash(&bytes),
        bytes.len()
    ));
    let io = |e: std::io::Error| DesignError::Io { path: dir.display().to_string(), source: e };
    if !dir.join("design.toml").is_file() {
        for (name, data) in &files {
            let Some(rel) = name.strip_prefix(&root) else { continue };
            let dest = dir.join(rel);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(io)?;
            }
            std::fs::write(&dest, data).map_err(io)?;
        }
    }
    crate::load(&dir)
}

/// Pack `design` and the files it uses into a `.pvd`. Assets come from
/// `bundle_dir` (a relative path) or from wherever an absolute path points;
/// inside the bundle they live under `assets/`.
pub fn save(design: &Design, bundle_dir: Option<&Path>, out: &Path) -> Result<(), DesignError> {
    let mut d = design.clone();
    let mut files = Vec::new();
    if !d.background.image.is_empty() {
        let src = Path::new(&d.background.image);
        let from: PathBuf = if src.is_absolute() {
            src.to_path_buf()
        } else {
            crate::resolve_asset(bundle_dir.unwrap_or(Path::new(".")), &d.background.image)?
        };
        let data = std::fs::read(&from)
            .map_err(|source| DesignError::Io { path: from.display().to_string(), source })?;
        let name =
            from.file_name().map_or("background".into(), |n| n.to_string_lossy().into_owned());
        d.background.image = format!("assets/{name}");
        files.push((d.background.image.clone(), data));
    }
    files.insert(0, ("design.toml".to_owned(), crate::to_toml(&d).into_bytes()));
    std::fs::write(out, write_zip(&files))
        .map_err(|source| DesignError::Io { path: out.display().to_string(), source })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_round_trips_stored_and_deflated() {
        let files = vec![
            ("design.toml".to_owned(), b"[meta]\nname = \"x\"\n".repeat(50)),
            ("assets/bg.png".to_owned(), vec![7u8; 1000]),
            ("tiny.txt".to_owned(), b"a".to_vec()),
        ];
        assert_eq!(read_zip(&write_zip(&files)).unwrap(), files);
    }

    #[test]
    fn hostile_names_are_refused() {
        for name in ["../evil.toml", "/etc/passwd", "a/../../b", "C:\\x", "assets\\..\\x"] {
            let zip = write_zip(&[(name.to_owned(), b"x".to_vec())]);
            assert!(read_zip(&zip).is_err(), "{name} accepted");
        }
    }

    #[test]
    fn corruption_is_an_error_not_a_panic() {
        let zip = write_zip(&[("design.toml".to_owned(), b"[meta]\nname = \"x\"\n".repeat(20))]);
        // A flipped byte in the data fails the checksum.
        let mut z = zip.clone();
        z[30 + "design.toml".len() + 4] ^= 0xFF;
        assert!(read_zip(&z).is_err());
        for cut in [0, 10, zip.len() / 2, zip.len() - 1] {
            assert!(read_zip(&zip[..cut]).is_err());
        }
        assert!(read_zip(b"not a zip at all").is_err());
    }

    #[test]
    fn a_bundle_saves_opens_and_keeps_its_image() {
        let dir = std::env::temp_dir().join(format!("pv-pvd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = dir.join("stars.png");
        std::fs::write(&img, b"\x89PNG fake").unwrap();
        let mut d = crate::builtin("aurora");
        d.background.kind = crate::BackgroundKind::Image;
        d.background.image = img.display().to_string();
        let out = dir.join("Night.pvd");
        save(&d, None, &out).unwrap();
        let back = open(&out).unwrap();
        assert_eq!(back.design.background.image, "assets/stars.png");
        let asset =
            crate::resolve_asset(back.bundle_dir.as_ref().unwrap(), &back.design.background.image)
                .unwrap();
        assert_eq!(std::fs::read(asset).unwrap(), b"\x89PNG fake");
        assert_eq!(back.design.notes, d.notes);
        // And through the ordinary loader, by extension.
        assert_eq!(crate::load(&out).unwrap().design.meta, back.design.meta);
    }

    #[test]
    fn a_folder_zipped_with_its_top_folder_still_opens() {
        let dir = std::env::temp_dir().join(format!("pv-pvd-top-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip =
            write_zip(&[("Mine/design.toml".to_owned(), b"[meta]\nname = \"Mine\"\n".to_vec())]);
        let p = dir.join("mine.pvd");
        std::fs::write(&p, zip).unwrap();
        assert_eq!(open(&p).unwrap().design.meta.name, "Mine");
    }
}

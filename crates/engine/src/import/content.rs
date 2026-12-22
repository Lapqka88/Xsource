//! Read-only search paths. Asset names from maps never become absolute files.
use anyhow::{Context, Result, anyhow, ensure};
use std::{
    collections::HashMap,
    fs,
    io::{Cursor, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use vformats::{
    Limits,
    vpk::{self, VpkLocation},
};

#[derive(Debug)]
enum Entry {
    File(PathBuf),
    Packed {
        path: PathBuf,
        offset: u64,
        len: u64,
        prefix: Vec<u8>,
    },
    Embedded(Vec<u8>),
}

#[derive(Default, Debug)]
pub struct Content {
    entries: HashMap<String, Entry>,
    roots: Vec<PathBuf>,
    pub warnings: Vec<String>,
}

pub fn clean(name: &str) -> Option<String> {
    let path = name.trim().replace('\\', "/").to_ascii_lowercase();
    if path.starts_with('/') || path.contains([':', '\0']) || path.len() > 1024 {
        return None;
    }
    let mut parts = Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => continue,
            ".." => return None,
            _ if p.ends_with([' ', '.']) => return None,
            _ => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn accepted(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext,
            "vmt" | "vtf" | "mdl" | "vvd" | "vtx" | "bsp" | "vmf" | "png" | "tga" | "jpg"
        )
    })
}
pub fn read_limited(path: &Path, max: u64) -> Result<Vec<u8>> {
    let file = fs::File::open(path).with_context(|| path.display().to_string())?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= max,
        "Invalid or oversized file: {}",
        path.display()
    );
    let mut out = Vec::with_capacity(meta.len() as usize);
    file.take(max + 1).read_to_end(&mut out)?;
    ensure!(out.len() as u64 <= max, "File exceeds size limit");
    Ok(out)
}

impl Content {
    pub fn mount(&mut self, root: &Path) -> Result<()> {
        let root = root.canonicalize()?;
        if root.is_file() {
            return self.vpk(&root);
        }
        if self.roots.contains(&root) {
            return Ok(());
        }
        self.roots.push(root.clone());
        for name in ["models", "materials", "maps"] {
            let sub = root.join(name);
            if sub.is_dir() && !sub.is_symlink() {
                self.index(&root, &sub, 0);
            }
        }
        let mut vpks = fs::read_dir(root)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let f = p
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                f.ends_with("_dir.vpk") && !f.contains("_sound") && !p.is_symlink()
            })
            .collect::<Vec<_>>();
        vpks.sort();
        for path in vpks {
            if let Err(e) = self.vpk(&path) {
                self.warnings.push(format!("{}: {e}", path.display()));
            }
        }
        Ok(())
    }
    fn index(&mut self, base: &Path, sub: &Path, depth: u32) {
        if depth > 24 {
            return;
        }
        let Ok(dir) = fs::read_dir(sub) else {
            return;
        };
        for entry in dir.flatten() {
            if self.entries.len() > 1_000_000 {
                return;
            }
            let path = entry.path();
            let Ok(ty) = entry.file_type() else { continue };
            if ty.is_dir() {
                self.index(base, &path, depth + 1);
            } else if ty.is_file()
                && let Some(key) = clean(&path.strip_prefix(base).unwrap().to_string_lossy())
                && accepted(&key)
            {
                self.entries.entry(key).or_insert(Entry::File(path));
            }
        }
    }
    fn vpk(&mut self, path: &Path) -> Result<()> {
        let limits = Limits::default();
        let bytes = read_limited(path, limits.max_input_bytes)?;
        let pack = vpk::parse(&bytes, &limits)?;
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        for e in pack.entries() {
            let Some(key) = clean(&e.path) else { continue };
            if !accepted(&key) || e.size() > limits.max_entry_bytes {
                continue;
            }
            let (path, offset, len) = match e.location {
                VpkLocation::InDirectory { offset, len } => (path.to_owned(), offset, len),
                VpkLocation::InArchive {
                    archive,
                    offset,
                    len,
                } => {
                    let Some(name) = vpk::sibling_archive_name(&file, archive) else {
                        continue;
                    };
                    (path.with_file_name(name), offset, len)
                }
            };
            self.entries.entry(key).or_insert_with(|| Entry::Packed {
                path,
                offset,
                len,
                prefix: e.preload.to_vec(),
            });
        }
        Ok(())
    }
    pub(super) fn embed(&mut self, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let mut remaining = 384u64 << 20;
        // The Source ZIP reader also handles Valve's LZMA variant.
        let zip = vformats::bsp::ZipReader::parse(bytes)?;
        let mut deflate = None;
        for e in zip.entries() {
            let Some(key) = clean(&e.path) else { continue };
            if !accepted(&key) || e.uncompressed_size > remaining || e.uncompressed_size > 128 << 20
            {
                continue;
            }
            let data = match zip.entry_bytes(e, &Limits::default()) {
                Ok(data) => data.into_owned(),
                Err(_) => {
                    if deflate.is_none() {
                        deflate = Some(zip::ZipArchive::new(Cursor::new(bytes))?);
                    }
                    let mut buf = Vec::new();
                    let Ok(file) = deflate.as_mut().unwrap().by_name(&e.path) else {
                        continue;
                    };
                    if file
                        .take(e.uncompressed_size + 1)
                        .read_to_end(&mut buf)
                        .is_err()
                        || buf.len() as u64 != e.uncompressed_size
                    {
                        continue;
                    }
                    buf
                }
            };
            remaining -= data.len() as u64;
            self.entries.insert(key, Entry::Embedded(data));
        }
        Ok(())
    }
    pub fn list(&self) -> Vec<String> {
        let mut out = self
            .entries
            .keys()
            .filter(|k| !k.ends_with(".vvd") && !k.ends_with(".vtx"))
            .cloned()
            .collect::<Vec<_>>();
        out.sort_unstable();
        out
    }
    pub fn exists(&self, key: &str) -> bool {
        clean(key).is_some_and(|k| {
            self.entries.contains_key(&k) || self.roots.iter().any(|r| r.join(&k).is_file())
        })
    }
    pub fn read(&self, key: &str) -> Result<Vec<u8>> {
        let k = clean(key).context("Invalid content path")?;
        ensure!(accepted(&k), "Unsupported content type");
        match self.entries.get(&k) {
            Some(Entry::File(p)) => read_limited(p, 256 << 20),
            Some(Entry::Embedded(v)) => Ok(v.clone()),
            Some(Entry::Packed {
                path,
                offset,
                len,
                prefix,
            }) => {
                let mut out = prefix.clone();
                if *len != 0 {
                    ensure!(!path.is_symlink(), "Archive must be a regular file");
                    let mut file =
                        fs::File::open(path).with_context(|| path.display().to_string())?;
                    ensure!(
                        offset.saturating_add(*len) <= file.metadata()?.len(),
                        "Truncated VPK for {k}"
                    );
                    file.seek(SeekFrom::Start(*offset))?;
                    out.resize(prefix.len() + *len as usize, 0);
                    file.read_exact(&mut out[prefix.len()..])?;
                }
                Ok(out)
            }
            None => {
                for r in &self.roots {
                    if let Ok(p) = r.join(&k).canonicalize()
                        && p.starts_with(r)
                    {
                        return read_limited(&p, 256 << 20);
                    }
                }
                Err(anyhow!("Missing asset: {k}"))
            }
        }
    }
    pub(super) fn add(&mut self, key: &str, data: Vec<u8>) {
        if let Some(k) = clean(key) {
            self.entries.insert(k, Entry::Embedded(data));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_are_relative() {
        assert_eq!(
            clean(r"Materials\Brick//a.vtf").as_deref(),
            Some("materials/brick/a.vtf")
        );
        for path in [
            "../a",
            "models/../x",
            "/root",
            "C:/foo",
            r"\\server\file",
            "a.. /x",
        ] {
            assert!(clean(path).is_none());
        }
    }
}

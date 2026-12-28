//! Read-only search paths. Asset names from maps never become absolute files.
use anyhow::{Context, Result, anyhow, ensure};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Cursor, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use vformats::{
    Limits, keyvalues,
    vpk::{self, VpkLocation},
};

#[derive(Clone, Debug, Default)]
pub struct GameInfoSummary {
    pub title: String,
    pub root: PathBuf,
    pub search_paths: Vec<PathBuf>,
    pub maps: Vec<String>,
    pub models: usize,
    pub materials: usize,
    pub archives: usize,
    pub warnings: Vec<String>,
}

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
    archives: usize,
    mounted_packs: HashSet<PathBuf>,
    game_title: Option<String>,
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
    if path == "scenes/scenes.image" {
        return true;
    }
    path.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext,
            "vmt"
                | "vtf"
                | "mdl"
                | "vvd"
                | "vtx"
                | "ani"
                | "phy"
                | "bsp"
                | "vmf"
                | "png"
                | "tga"
                | "jpg"
                | "vcd"
                | "wav"
                | "mp3"
                | "ogg"
        ) || (ext == "txt" && (path.starts_with("scripts/") || path.starts_with("resource/")))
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
        self.mount_inner(root, 0)
    }
    pub fn mount_game(&mut self, root: &Path) -> Result<GameInfoSummary> {
        let canonical = root
            .canonicalize()
            .with_context(|| root.display().to_string())?;
        self.mount_inner(&canonical, 0)?;
        Ok(self.summary(&canonical))
    }
    pub fn summary(&self, root: &Path) -> GameInfoSummary {
        let mut maps = Vec::new();
        let mut models = 0usize;
        let mut materials = 0usize;
        for key in self.entries.keys() {
            if key.ends_with(".bsp") || key.ends_with(".vmf") {
                maps.push(key.clone());
            } else if key.ends_with(".mdl") {
                models += 1;
            } else if key.ends_with(".vmt") || key.ends_with(".vtf") {
                materials += 1;
            }
        }
        maps.sort_unstable();
        let fallback_title = root
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Source Mod".into());
        GameInfoSummary {
            title: self.game_title.clone().unwrap_or(fallback_title),
            root: root.to_owned(),
            search_paths: self.roots.clone(),
            maps,
            models,
            materials,
            archives: self.archives,
            warnings: self.warnings.clone(),
        }
    }
    fn mount_inner(&mut self, root: &Path, depth: u32) -> Result<()> {
        if depth > 4 {
            return Ok(());
        }
        let root = root.canonicalize()?;
        if root.is_file() {
            return if root
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("gma"))
            {
                self.gma(&root)
            } else {
                self.vpk(&root)
            };
        }
        if self.roots.contains(&root) {
            return Ok(());
        }
        self.roots.push(root.clone());
        for name in [
            "models",
            "materials",
            "maps",
            "scenes",
            "scripts",
            "sound",
            "resource",
        ] {
            let sub = root.join(name);
            if sub.is_dir() && !sub.is_symlink() {
                self.index(&root, &sub, 0);
            }
        }
        let mut vpks = Vec::new();
        let mut gmas = Vec::new();
        for entry in fs::read_dir(&root)?.flatten() {
            let p = entry.path();
            if p.is_symlink() || !p.is_file() {
                continue;
            }
            let f = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            if f.ends_with("_dir.vpk") {
                vpks.push(p);
            } else if f.ends_with(".gma") {
                gmas.push(p);
            }
        }
        // The first archive wins per file. Prefer locally installed Russian
        // voices, keeping the normal lexical order for all other archives.
        vpks.sort_by_cached_key(|p| {
            let n = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase();
            (!n.ends_with("_vo_russian_dir.vpk"), n)
        });
        gmas.sort();
        for path in vpks {
            if let Err(e) = self.vpk(&path) {
                self.warnings.push(format!("{}: {e}", path.display()));
            }
        }
        for path in gmas {
            if let Err(e) = self.gma(&path) {
                self.warnings.push(format!("{}: {e}", path.display()));
            }
        }
        for extra in ["custom", "addons"] {
            let sub = root.join(extra);
            if sub.is_dir() && !sub.is_symlink() {
                self.mount_wildcard_dir(&sub, depth + 1);
            }
        }
        let gameinfo = root.join("gameinfo.txt");
        if gameinfo.is_file()
            && !gameinfo.is_symlink()
            && let Err(e) = self.parse_gameinfo(&root, &gameinfo, depth)
        {
            self.warnings.push(format!("gameinfo.txt: {e}"));
        }
        Ok(())
    }
    fn mount_wildcard_dir(&mut self, dir: &Path, depth: u32) {
        if depth > 4 {
            return;
        }
        let Ok(read) = fs::read_dir(dir) else {
            return;
        };
        let mut children = read.flatten().map(|e| e.path()).collect::<Vec<_>>();
        children.sort();
        for path in children {
            if path.is_symlink() {
                continue;
            }
            if path.is_dir() {
                if let Err(e) = self.mount_inner(&path, depth) {
                    self.warnings.push(format!("{}: {e}", path.display()));
                }
            } else if path.is_file() {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                if name.ends_with("_dir.vpk") {
                    if let Err(e) = self.vpk(&path) {
                        self.warnings.push(format!("{}: {e}", path.display()));
                    }
                } else if name.ends_with(".gma")
                    && let Err(e) = self.gma(&path)
                {
                    self.warnings.push(format!("{}: {e}", path.display()));
                }
            }
        }
    }
    fn parse_gameinfo(&mut self, root: &Path, path: &Path, depth: u32) -> Result<()> {
        let raw = read_limited(path, 1 << 20)?;
        let text = String::from_utf8_lossy(&raw);
        let doc = keyvalues::parse(
            text.trim_start_matches('\u{feff}').trim_end_matches('\0'),
            &Limits::default(),
        )?;
        let Some(info) = doc.blocks("gameinfo").next() else {
            return Ok(());
        };
        if self.game_title.is_none()
            && let Some(title) = info
                .get_str("game")
                .or_else(|| info.get_str("title"))
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            self.game_title = Some(title.to_owned());
        }
        let Some(fs_block) = info.blocks("filesystem").next() else {
            return Ok(());
        };
        let Some(sp_block) = fs_block.blocks("searchpaths").next() else {
            return Ok(());
        };
        for pair in &sp_block.pairs {
            let key = pair.key.to_ascii_lowercase();
            if !(key.contains("game") || key.contains("mod") || key.contains("platform")) {
                continue;
            }
            let Some(raw_val) = pair.value.as_str() else {
                continue;
            };
            let val = raw_val.trim().replace('\\', "/");
            if val.is_empty() || val.contains('\0') {
                continue;
            }
            let (base, rel, wildcard) = if let Some(rest) = val.strip_prefix("|gameinfo_path|") {
                let (r, w) = strip_wildcard(rest);
                (Some(root.to_owned()), r, w)
            } else if let Some(rest) = val.strip_prefix("|all_source_engine_paths|") {
                let (r, w) = strip_wildcard(rest);
                (root.parent().map(Path::to_owned), r, w)
            } else {
                let (r, w) = strip_wildcard(&val);
                let candidate = root.join(r);
                if candidate.exists() {
                    (Some(root.to_owned()), r, w)
                } else {
                    (root.parent().map(Path::to_owned), r, w)
                }
            };
            let Some(base_dir) = base else {
                continue;
            };
            if rel.contains(':') || rel.starts_with('/') || rel.split('/').any(|p| p == "..") {
                continue;
            }
            let mut target = if rel.is_empty() || rel == "." {
                base_dir
            } else {
                base_dir.join(rel)
            };
            if !target.exists()
                && target
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("vpk"))
                && let Some(stem) = target.file_stem().and_then(|s| s.to_str())
            {
                target = target.with_file_name(format!("{stem}_dir.vpk"));
            }
            if !target.exists() {
                if wildcard {
                    continue;
                }
                self.warnings.push(format!("SearchPath отсутствует: {val}"));
                continue;
            }
            if target.is_symlink() {
                continue;
            }
            if wildcard {
                if target.is_dir() {
                    self.mount_wildcard_dir(&target, depth + 1);
                }
            } else if let Err(e) = self.mount_inner(&target, depth + 1) {
                self.warnings.push(format!("{}: {e}", target.display()));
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
                // Some installs leave empty loose MDL placeholders above valid VPK entries.
                && (!(key.ends_with(".bsp") || key.ends_with(".mdl")) || entry.metadata().is_ok_and(|m| m.len() > 0))
            {
                self.entries.entry(key).or_insert(Entry::File(path));
            }
        }
    }
    fn vpk(&mut self, path: &Path) -> Result<()> {
        if self.mounted_packs.contains(path) {
            return Ok(());
        }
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
        self.mounted_packs.insert(path.to_owned());
        self.archives += 1;
        Ok(())
    }
    fn gma(&mut self, path: &Path) -> Result<()> {
        if self.mounted_packs.contains(path) {
            return Ok(());
        }
        let index = super::gma_index::index(path)?;
        ensure!(
            self.entries.len() + index.records.len() <= 2_000_000,
            "Слишком много ресурсов"
        );
        for rec in index.records {
            // A Source VVD header occupies 64 bytes. Some Workshop attachments
            // are bone-only anchors with a header but no vertices to preview.
            if accepted(&rec.name) && !(rec.name.ends_with(".vvd") && rec.size == 64) {
                self.entries
                    .entry(rec.name)
                    .or_insert_with(|| Entry::Packed {
                        path: path.to_owned(),
                        offset: rec.offset,
                        len: rec.size,
                        prefix: vec![],
                    });
            }
        }
        self.mounted_packs.insert(path.to_owned());
        self.archives += 1;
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
            .filter(|k| !k.ends_with(".vvd") && !k.ends_with(".vtx") && !k.ends_with(".ani"))
            .cloned()
            .collect::<Vec<_>>();
        out.sort_unstable();
        out
    }
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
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
                        "Truncated archive for {k}"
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

fn strip_wildcard(raw: &str) -> (&str, bool) {
    let trimmed = raw.trim().trim_end_matches('/');
    if let Some(dir) = trimmed.strip_suffix("/*") {
        (dir, true)
    } else if trimmed == "*" {
        (".", true)
    } else {
        (trimmed, false)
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

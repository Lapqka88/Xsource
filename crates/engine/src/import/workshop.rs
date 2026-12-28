//! Explicit, bounded search for local Workshop archives. No script interpreter in Player.
use super::{Content, actors::catalog, content::read_limited};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub const MAX_ARCHIVE: u64 = 256 << 20;

/// Only the requested directory and numbered item subdirectories. Ignore links.
pub fn archives(root: &Path) -> Result<Vec<PathBuf>> {
    let mut list = Vec::new();
    let mut bytes = 0u64;
    let mut dirs = vec![root.to_path_buf()];
    let mut count = 0;
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).context("Не удалось прочитать папку Workshop")?
        {
            count += 1;
            ensure!(count <= 32768, "Слишком много файлов Workshop");
            let entry = entry?;
            let ty = entry.file_type()?;
            let path = entry.path();
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if entry.metadata()?.file_attributes() & 0x400 != 0 {
                    continue;
                }
            }
            if dir == root
                && ty.is_dir()
                && entry
                    .file_name()
                    .to_str()
                    .is_some_and(|s| s.parse::<u64>().is_ok())
            {
                dirs.push(path);
            } else if ty.is_file()
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("gma"))
            {
                let len = entry.metadata()?.len();
                ensure!(len <= MAX_ARCHIVE, "Архив превышает 256 МиБ");
                bytes += len;
                ensure!(
                    list.len() < 512 && bytes <= 1024 << 20,
                    "Выберите до 512 архивов общим размером до 1 ГиБ"
                );
                list.push(path);
            }
        }
    }
    list.sort();
    ensure!(!list.is_empty(), "В каталоге Workshop нет архивов GMA");
    Ok(list)
}

pub fn mount(content: &mut Content, root: &Path) -> Result<Vec<String>> {
    for path in archives(root)? {
        content
            .mount(&path)
            .with_context(|| format!("Ошибка GMA — {}", path.display()))?;
    }
    Ok(catalog(content))
}

/// Data passed from the separate opt-in conversion process. Model keys must
/// also be present in the mounted archives. No filesystem paths or functions.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Item {
    pub title: String,
    pub class: String,
    pub view: String,
    pub kind: String,
    pub clip: i32,
    pub damage: f32,
    pub rpm: f32,
    pub reach: f32,
    pub automatic: bool,
    pub sound: String,
    pub heal: f32,
    pub regen: f32,
    pub delay: f32,
}
pub type Items = BTreeMap<String, Item>;

pub fn definitions(path: &Path, keys: &[String]) -> Result<Items> {
    let mut defs: Items = serde_json::from_slice(&read_limited(path, 1 << 20)?)?;
    ensure!(defs.len() <= 2048, "Слишком много описаний предметов");
    let known = keys.iter().collect::<std::collections::BTreeSet<_>>();
    defs.retain(|k, _| known.contains(k));
    for d in defs.values_mut() {
        if !known.contains(&d.view) {
            d.view.clear();
        }
        ensure!(
            [&d.title, &d.class, &d.kind, &d.sound]
                .iter()
                .all(|s| s.len() <= 192 && !s.chars().any(char::is_control)),
            "Ошибочное описание предмета"
        );
        ensure!(
            d.class
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "Недопустимый класс предмета"
        );
        ensure!(
            [d.damage, d.rpm, d.reach, d.heal, d.regen, d.delay]
                .iter()
                .all(|n| n.is_finite()),
            "Неверные параметры предмета"
        );
    }
    Ok(defs)
}

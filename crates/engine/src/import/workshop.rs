//! Explicit, bounded search for local Workshop archives. No script interpreter in Player.
use super::{Content, actors::catalog, content::read_limited};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub use super::gma_index::MAX_ARCHIVE;
mod swep;
pub use swep::read_loadout;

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
                ensure!(len <= MAX_ARCHIVE, "Архив превышает 8 ГиБ");
                bytes += len;
                ensure!(
                    list.len() < 512 && bytes <= 32 << 30,
                    "Выберите до 512 архивов общим размером до 32 ГиБ"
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
    pub pellets: u8,
    pub spread: f32,
    pub heal_time: f32,
    pub irons: Option<[f32; 3]>,
    pub optic: f32,
    pub recoil: f32,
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
            [
                d.damage,
                d.rpm,
                d.reach,
                d.heal,
                d.regen,
                d.delay,
                d.spread,
                d.heal_time,
                d.optic,
                d.recoil
            ]
            .iter()
            .all(|n| n.is_finite())
                && d.irons
                    .is_none_or(|v| v.iter().all(|x| x.is_finite() && x.abs() <= 24.)),
            "Неверные параметры предмета"
        );
    }
    Ok(defs)
}

/// Bind native trials only to geometry present on this machine.
/// Tuning is local to the sandbox, not loaded from a game DLL.
pub fn arsenal(fs: &Content, items: &mut Items) {
    // World, first person, class, label, action, magazine, damage, rpm, sound.
    let rows = [
        (
            "w_crowbar",
            "crowbar",
            "crowbar",
            "Монтировка",
            "melee",
            0,
            42.,
            105.,
            "iceaxe/iceaxe_swing1",
        ),
        (
            "w_stunbaton",
            "stunstick",
            "stunstick",
            "Электродубинка",
            "melee",
            0,
            54.,
            94.,
            "stunstick/stunstick_swing1",
        ),
        (
            "w_pistol",
            "pistol",
            "pistol",
            "Пистолет 9 мм",
            "gun",
            18,
            16.,
            340.,
            "pistol/pistol_fire2",
        ),
        (
            "w_357",
            "357",
            "357",
            "Револьвер .357",
            "gun",
            6,
            74.,
            76.,
            "357/357_fire2",
        ),
        (
            "w_smg1",
            "smg1",
            "smg1",
            "Пистолет-пулемёт SMG1",
            "gun",
            45,
            13.,
            800.,
            "smg1/smg1_fire1",
        ),
        (
            "w_irifle",
            "irifle",
            "ar2",
            "Импульсная винтовка AR2",
            "gun",
            30,
            24.,
            600.,
            "ar2/fire1",
        ),
        (
            "w_shotgun",
            "shotgun",
            "shotgun",
            "Дробовик",
            "gun",
            6,
            14.,
            64.,
            "shotgun/shotgun_fire6",
        ),
        (
            "w_crossbow",
            "crossbow",
            "crossbow",
            "Арбалет",
            "bow",
            1,
            115.,
            58.,
            "crossbow/fire1",
        ),
        (
            "w_grenade",
            "grenade",
            "frag",
            "Осколочная граната",
            "blast",
            1,
            130.,
            52.,
            "grenade/tick1",
        ),
        (
            "w_rocket_launcher",
            "rpg",
            "rocket_launcher",
            "Ракетомёт RPG",
            "blast",
            1,
            180.,
            45.,
            "rpg/rocketfire1",
        ),
        (
            "w_slam",
            "slam",
            "slam",
            "Заряд SLAM",
            "blast",
            1,
            170.,
            55.,
            "slam/throw",
        ),
        (
            "w_bugbait",
            "bugbait",
            "bugbait",
            "Феромоны",
            "bait",
            0,
            0.,
            72.,
            "bugbait/bugbait_squeeze1",
        ),
        (
            "w_physics",
            "physcannon",
            "physcannon",
            "Гравипушка",
            "gravity",
            0,
            64.,
            95.,
            "physcannon/physcannon_charge",
        ),
        (
            "v_superphyscannon",
            "superphyscannon",
            "superphyscannon",
            "Гравипушка • усиленная",
            "gravity",
            0,
            110.,
            115.,
            "physcannon/superphys_launch1",
        ),
        (
            "w_alyx_gun",
            "pistol",
            "alyxgun",
            "Пистолет Аликс • NPC",
            "gun",
            30,
            19.,
            560.,
            "pistol/pistol_fire3",
        ),
        (
            "w_annabelle",
            "shotgun",
            "annabelle",
            "Аннабель • NPC",
            "gun",
            2,
            92.,
            56.,
            "357/357_fire3",
        ),
    ];
    for (world, view, id, title, kind, clip, damage, rpm, sound) in rows {
        let path = format!("models/weapons/{world}.mdl");
        let view = format!("models/weapons/v_{view}.mdl");
        if [&path, &view]
            .iter()
            .all(|p| fs.exists(p) && fs.exists(&p.replace(".mdl", ".vvd")))
        {
            items.insert(
                path,
                Item {
                    title: title.into(),
                    class: id.into(),
                    view,
                    kind: kind.into(),
                    clip,
                    damage,
                    rpm,
                    sound: format!("weapons/{sound}.wav"),
                    automatic: matches!(id, "smg1" | "ar2" | "alyxgun"),
                    reach: if kind == "melee" { 92. } else { 0. },
                    delay: match id {
                        "frag" => 2.6,
                        "slam" => 4.,
                        _ => 0.,
                    },
                    ..Default::default()
                },
            );
        }
    }
}

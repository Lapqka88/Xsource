//! Data-only adapter. Read literal SWEP assignments, never evaluate GLua.
//! Neither archive paths nor expressions are used as host filenames.
use super::{Item, Items, archives};
use crate::import::{Content, clean, gma_index};
use anyhow::{Result, ensure};
use std::{collections::BTreeMap, path::Path};

const HANDS: &str = "models/arty/stalker/gunslinger mod/hands/hand_";

/// Add installed view/world pairs to the local catalogue. Explicit definitions win.
pub fn read_loadout(fs: &Content, root: &Path, keys: &[String], items: &mut Items) -> Result<()> {
    let known = keys
        .iter()
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>();
    let mut remaining = 16_u64 << 20;
    for file in archives(root)? {
        let dir = gma_index::index(&file)?;
        let mut f = std::fs::File::open(file)?;
        for r in dir.records {
            let id = r
                .name
                .strip_prefix("lua/weapons/weapon_iwp_")
                .and_then(|s| s.strip_suffix(".lua"))
                .filter(|s| identifier(s));
            let supply = r
                .name
                .strip_prefix("lua/entities/sandswep_")
                .and_then(|s| s.strip_suffix(".lua"))
                .filter(|id| matches!(*id, "ammo_box" | "resupply_crate"));
            let gloves = r.name == "lua/autorun/gunslingerproject.lua";
            if !(gloves || supply.is_some() || id.is_some()) || r.size > 256 << 10 {
                continue;
            }
            ensure!(r.size <= remaining, "Превышен лимит описаний SWEP");
            remaining -= r.size;
            let data = r.script(&mut f)?;
            let Ok(src) = std::str::from_utf8(&data) else {
                continue;
            };
            if gloves {
                for (key, item) in hand_profiles(src) {
                    if known.contains(key.as_str()) {
                        items.entry(key).or_insert(item);
                    }
                }
            }
            if let Some(name) = supply
                && let Some((key, d)) = supply_profile(name, src)
                && known.contains(key.as_str())
            {
                items.entry(key).or_insert(d);
            }
            if let Some((world, mut item)) = id.and_then(|id| parse(id, src))
                && known.contains(world.as_str())
                && known.contains(item.view.as_str())
            {
                if !fs.exists(&format!("sound/{}", item.sound)) {
                    item.sound.clear();
                }
                items.entry(world).or_insert(item);
            }
        }
    }
    ensure!(items.len() <= 2048, "Слишком много описаний предметов");
    Ok(())
}

fn hand_profiles(src: &str) -> impl Iterator<Item = (String, Item)> + '_ {
    src.lines().filter_map(|line| {
        let args = line
            .trim()
            .strip_prefix("player_manager.AddValidHands")?
            .trim()
            .strip_prefix('(')?;
        let key = clean(quoted(args.split(',').nth(1)?)?)?;
        let id = key.strip_prefix(HANDS)?.strip_suffix(".mdl")?;
        if !identifier(id) {
            return None;
        }
        let d = Item {
            kind: "hands".into(),
            class: format!("gunslinger_{id}"),
            title: format!("Gunslinger · руки {}", id.replace('_', " ").to_uppercase()),
            reach: 65.,
            rpm: 110.,
            damage: 22.,
            ..Default::default()
        };
        Some((key, d))
    })
}

fn supply_profile(id: &str, src: &str) -> Option<(String, Item)> {
    let field = |name: &str| {
        src.lines()
            .filter_map(|l| l.trim().strip_prefix("ENT.")?.split_once('='))
            .find(|(k, _)| k.trim() == name)
            .map(|(_, v)| v.trim())
    };
    let path = clean(quoted(field("Model")?)?)?;
    if path != format!("models/sandswep/supply/{id}.mdl") || field("Spawnable")? != "true" {
        return None;
    }
    let title = if id == "ammo_box" {
        "Коробка патронов"
    } else {
        "Ящик снабжения"
    };
    Some((
        path,
        Item {
            title: format!("Sandstorm · {title}"),
            kind: "supply".into(),
            class: format!("sandswep_{id}"),
            ..Default::default()
        },
    ))
}

fn identifier(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn quoted(s: &str) -> Option<&str> {
    let s = s.trim().trim_end_matches(';').trim_end();
    let q = s.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let text = s.strip_prefix(q)?.strip_suffix(q)?;
    (text.len() <= 160 && !text.contains(q) && !text.chars().any(char::is_control)).then_some(text)
}
fn number(s: &str) -> Option<f32> {
    s.trim().parse::<f32>().ok().filter(|v| v.is_finite())
}
fn vector(line: &str) -> Option<[f32; 3]> {
    let (_, args) = line.split_once("Vector(")?;
    let mut xyz = args.split_once(')')?.0.split(',');
    let p = [
        number(xyz.next()?)?,
        number(xyz.next()?)?,
        number(xyz.next()?)?,
    ];
    (xyz.next().is_none() && p.iter().all(|v| v.abs() <= 24.)).then_some(p)
}
fn parse(id: &str, src: &str) -> Option<(String, Item)> {
    let mut fields = BTreeMap::new();
    let mut section = "";
    let mut irons = None;
    let mut optic = 0.;
    let mut close = None;
    let mut warhead = None;
    let mut comment = None;
    for line in src.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if let Some(end) = comment {
            if line.contains(end) {
                comment = None;
            }
            continue;
        }
        if let Some((_, end)) = [("--[[", "]]"), ("/*", "*/"), ("[[", "]]")]
            .into_iter()
            .find(|(beg, _)| line.starts_with(beg))
        {
            if !line.contains(end) {
                comment = Some(end);
            }
            continue;
        }
        let line = line.split("--").next()?.split("//").next()?.trim();
        if line.starts_with('}') {
            section = "";
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        if matches!(key.trim(), "SWEP.Grenade" | "SWEP.Rocket")
            || matches!(section, "Grenade" | "Rocket")
        {
            for pair in line.split(',') {
                if let Some((field, v)) = pair.split_once('=')
                    && field.trim() == "Damage"
                    && warhead.is_none()
                {
                    warhead = number(v);
                }
            }
        }
        if let Some(name) = key.trim().strip_prefix("SWEP.") {
            if fields.len() >= 512 {
                return None;
            }
            fields.entry(name).or_insert(value);
            section = name;
        } else if section == "FireSounds" && key.trim() == "Close" {
            let first = value.trim_start_matches('{').split([',', '}']).next()?;
            close = quoted(first)
                .and_then(clean)
                .filter(|s| s.starts_with("iwp/") && s.ends_with(".ogg") && s.len() <= 192);
        } else if section == "Sights" && line.contains("Name") && irons.is_none() {
            irons = vector(line);
            if line.contains("\"SCOPE\"") {
                optic = line
                    .split_once("Magnification")
                    .and_then(|(_, v)| v.trim_start().strip_prefix('='))
                    .and_then(|v| number(v.split([',', '}']).next()?))
                    .unwrap_or(4.)
                    .clamp(1.5, 12.);
            }
        }
    }
    let get = |name: &str| fields.get(name).copied().unwrap_or("");
    let num = |name: &str| number(get(name)).unwrap_or_default();
    let world = clean(quoted(get("WorldModel"))?)?;
    let view = clean(quoted(get("ViewModel"))?)?;
    if world != format!("models/weapons/w_iwp_{id}.mdl")
        || view != format!("models/weapons/v_iwp_{id}.mdl")
        || get("Spawnable") != "true"
    {
        return None;
    }
    let mut d = Item {
        title: format!("IWP · {}", quoted(get("PrintName"))?),
        class: format!("iwp_{id}"),
        view,
        irons,
        optic,
        recoil: num("Primary.Recoil").clamp(0.3, 8.),
        clip: num("Primary.ClipSize").clamp(0., 250.) as i32,
        ..Default::default()
    };
    match quoted(get("Base"))? {
        "weapon_iwp_base" => {
            let damage = if get("Launcher") == "true" {
                warhead?
            } else {
                num("Primary.Damage")
            };
            if d.clip == 0 || num("Primary.RPM") <= 0. || damage <= 0. {
                return None;
            }
            d.kind = if get("Launcher") == "true" {
                "blast"
            } else {
                "gun"
            }
            .into();
            d.damage = damage.clamp(1., 500.);
            d.rpm = num("Primary.RPM").clamp(20., 1000.);
            d.pellets = num("Primary.NumShots").clamp(1., 16.) as u8;
            d.spread = num("Primary.Spread").clamp(0., 0.15);
            d.automatic = quoted(get("DefaultFireMode")) == Some("auto");
            d.sound = close.unwrap_or_default();
        }
        "weapon_iwp_knife_base" => {
            d.kind = "melee".into();
            d.damage = num("LightDamage").clamp(10., 125.);
            d.reach = num("Reach").clamp(35., 94.);
            d.rpm = 105.;
            d.sound = "iwp/knife/knife_kick_1.ogg".into();
        }
        "weapon_iwp_med_base" => {
            let effect = |name: &str| {
                get("Effect")
                    .trim_matches(['{', '}'])
                    .split(',')
                    .filter_map(|s| s.split_once('='))
                    .find_map(|(k, v)| (k.trim() == name).then(|| number(v)).flatten())
                    .unwrap_or(0.)
            };
            d.regen = effect("Heal").clamp(0., 100.);
            d.heal_time = effect("HealTime").clamp(0., 120.);
            d.kind = if d.regen > 0. { "heal" } else { "use" }.into();
            d.delay = num("UseTime").clamp(0.5, 5.);
            d.rpm = 60. / d.delay;
            let fx = match id {
                s if s.starts_with("medkit") => "medkit",
                s if s.starts_with("bandage") => "bandage",
                "biotik" => "anabiotic",
                "stimulator" | "antirad" | "hercules" => id,
                _ => "pills",
            };
            d.sound = format!("iwp/interface/item_usage/{fx}_use_held.ogg");
        }
        "weapon_sand_base" if id == "pda" => {
            d.kind = "pda".into();
            d.rpm = 120.;
        }
        _ => return None,
    }
    Some((world, d))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: &str = r#"
--[[
SWEP.PrintName = "wrong"
]]
SWEP.Base = "weapon_iwp_base"
SWEP.PrintName = "Test"
SWEP.Spawnable = true
SWEP.WorldModel = "models/weapons/w_iwp_demo.mdl"
SWEP.ViewModel = "models/weapons/v_iwp_demo.mdl"
SWEP.Primary.ClipSize = 4
SWEP.Primary.RPM = 90
SWEP.Primary.Damage = 12
SWEP.Primary.NumShots = 7
SWEP.DefaultFireMode = "auto"
SWEP.Sights = {
 { Name = "IRONS", Pos = Vector(-1, -2, 0.5) },
}
SWEP.FireSounds = {
    Close = { "iwp/a.ogg", "iwp/b.ogg" },
}
"#;
    #[test]
    fn pairs_and_literals_only() {
        let (_, d) = parse("demo", SAMPLE).unwrap();
        assert_eq!(d.title, "IWP · Test");
        assert_eq!(d.irons, Some([-1., -2., 0.5]));
        assert_eq!(d.sound, "iwp/a.ogg");
        assert_eq!(d.pellets, 7);
        assert!(d.automatic);
        assert!(parse("other", SAMPLE).is_none());
        assert!(parse("demo", &SAMPLE.replace("= 90", "= run()")).is_none());
        assert!(parse("demo", &SAMPLE.replace("= 90", "= NaN")).is_none());
        assert!(parse("demo", &SAMPLE.replace("w_iwp", "../w_iwp")).is_none());
        assert!(
            parse("demo", &SAMPLE.replace("iwp/a", "iwp/../a"))
                .unwrap()
                .1
                .sound
                .is_empty()
        );
    }
}

//! Explicit local registration pass, separate from the game and normal import.
use anyhow::{Context, Result, ensure};
use mlua::{HookTriggers, Lua, LuaOptions, StdLib, Table, VmState, chunk::ChunkMode};
use std::{cell::Cell, collections::BTreeMap, fs, path::Path};
use vformats::{Limits, gma};
use xsource::import::{
    clean,
    workshop::{self, Item, Items},
};

// GLua operators occur outside strings and comments. Never accept bytecode.
fn translate(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek().copied()) {
            ('"' | '\'', _) => {
                out.push(c);
                while let Some(v) = chars.next() {
                    out.push(v);
                    if v == c {
                        break;
                    }
                    if v == '\\'
                        && let Some(n) = chars.next()
                    {
                        out.push(n)
                    }
                }
            }
            ('-', Some('-')) | ('/', Some('/')) => {
                chars.next();
                out.push_str("--");
                for v in chars.by_ref() {
                    out.push(v);
                    if v == '\n' {
                        break;
                    }
                }
            }
            ('/', Some('*')) => {
                chars.next();
                out.push(' ');
                while let Some(v) = chars.next() {
                    if v == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        break;
                    }
                    if v == '\n' {
                        out.push(v)
                    }
                }
            }
            ('!', Some('=')) => {
                chars.next();
                out.push_str("~=")
            }
            ('!', _) => out.push_str(" not "),
            ('&', Some('&')) => {
                chars.next();
                out.push_str(" and ")
            }
            ('|', Some('|')) => {
                chars.next();
                out.push_str(" or ")
            }
            _ => out.push(c),
        }
    }
    out
}

fn execute(src: &str, assets: &[String]) -> Result<(Lua, Table)> {
    ensure!(
        src.len() <= 256 << 10 && !src.as_bytes().contains(&0),
        "Требуется исходный текст Lua до 256 КиБ"
    );
    let lua = Lua::new_with(
        StdLib::MATH | StdLib::TABLE | StdLib::STRING,
        LuaOptions::default(),
    )?;
    lua.set_memory_limit(8 << 20)?;
    let left = Cell::new(500);
    lua.set_hook(
        HookTriggers::new().every_nth_instruction(1000),
        move |_, _| {
            if left.get() == 0 {
                return Err(mlua::Error::runtime("Лимит инструкций"));
            }
            left.set(left.get() - 1);
            Ok(VmState::Continue)
        },
    )?;
    let env = lua.create_table()?;
    let global = lua.globals();
    for key in [
        "pairs", "ipairs", "type", "tonumber", "tostring", "math", "next", "select", "unpack",
    ] {
        env.set(key, global.get::<mlua::Value>(key)?)?;
    }
    let string = global.get::<Table>("string")?;
    // Strings also expose the library through their metatable.
    for k in [
        "dump", "rep", "format", "pack", "unpack", "packsize", "gsub", "find", "gmatch", "match",
    ] {
        string.set(k, mlua::Nil)?;
    }
    env.set("string", string)?;
    let arrays = lua.create_table()?;
    let table = global.get::<Table>("table")?;
    for k in ["insert", "remove", "unpack", "concat"] {
        arrays.set(k, table.get::<mlua::Function>(k)?)?;
    }
    env.set("table", arrays)?;
    let files = lua.create_table()?;
    // Only names in the supplied archive are visible, never the local filesystem.
    let listing = lua.create_table()?;
    for path in assets.iter().take(4096) {
        if let Some((dir, name)) = path.rsplit_once('/')
            && let Some((_, ext)) = name.rsplit_once('.')
        {
            for key in [format!("{dir}/*.{ext}"), format!("{dir}/*")] {
                let group = match listing.raw_get::<Option<Table>>(key.as_str())? {
                    Some(t) => t,
                    None => {
                        let t = lua.create_table()?;
                        listing.raw_set(key, t.clone())?;
                        t
                    }
                };
                group.raw_push(name)?;
            }
        }
    }
    files.set(
        "Find",
        lua.create_function(move |lua, (mask, _): (String, mlua::Value)| {
            Ok((
                listing
                    .raw_get::<Option<Table>>(mask.to_ascii_lowercase())?
                    .unwrap_or(lua.create_table()?),
                lua.create_table()?,
            ))
        })?,
    )?;
    env.set("file", files)?;
    for src in [include_str!("env.lua"), &translate(src)] {
        lua.load(src)
            .set_name("registration")
            .set_environment(env.clone())
            .set_mode(ChunkMode::Text)
            .exec()?;
    }
    Ok((lua, env))
}

fn field(t: &Table, name: &str) -> String {
    t.raw_get::<String>(name)
        .ok()
        .filter(|s| s.len() <= 192 && !s.chars().any(char::is_control))
        .unwrap_or_default()
}
fn num(t: &Table, name: &str) -> f32 {
    t.raw_get::<f32>(name)
        .ok()
        .filter(|v| v.is_finite())
        .unwrap_or_default()
}

fn extract(
    env: &Table,
    key: &str,
    defs: &mut Items,
    sounds: &mut BTreeMap<String, String>,
) -> Result<()> {
    for pair in env
        .raw_get::<Table>("sounds")?
        .pairs::<mlua::Value, mlua::Value>()
        .take(1024)
    {
        if let (mlua::Value::String(k), mlua::Value::String(v)) = pair?
            && k.as_bytes().len() < 160
            && v.as_bytes().len() < 160
            && let Some(path) = clean(v.to_string_lossy().trim_start_matches(['^', '*', '#', ')']))
        {
            sounds.insert(k.to_string_lossy().to_lowercase(), path);
        }
    }
    let mut class = key
        .trim_end_matches(".lua")
        .trim_end_matches("/shared")
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    class.retain(|c| c.is_ascii_alphanumeric() || c == '_');
    class.truncate(80);
    let mut item = Item {
        class,
        ..Item::default()
    };
    let raw = if key.starts_with("lua/weapons/") {
        let w = env.raw_get::<Table>("SWEP")?;
        if !w.raw_get::<bool>("Spawnable")? {
            return Ok(());
        }
        let p = w.raw_get::<Table>("Primary")?;
        item.title = field(&w, "PrintName");
        item.view = clean(&field(&w, "ViewModel")).unwrap_or_default();
        item.heal = num(&w, "HealAmount");
        item.regen = num(&w, "RegenAmount");
        item.delay = num(&p, "Delay");
        item.damage = num(&p, "Damage");
        item.clip = num(&p, "ClipSize") as i32;
        item.rpm = num(&p, "RPM");
        item.reach = num(&p, "Range");
        item.sound = field(&p, "Sound");
        item.automatic = p.raw_get("Automatic")?;
        let kind = field(&w, "Type").to_lowercase();
        item.kind = if item.heal > 0. {
            "heal"
        } else if kind.contains("bow") || item.class.contains("bow") {
            "bow"
        } else if kind.contains("melee") {
            "melee"
        } else if kind.contains("explosive")
            || kind.contains("grenade")
            || kind.contains("rocket")
            || item.class.contains("launcher")
        {
            "blast"
        } else {
            "gun"
        }
        .into();
        field(&w, "WorldModel")
    } else if key.starts_with("lua/entities/") {
        let e = env.raw_get::<Table>("ENT")?;
        if !e.raw_get::<bool>("Spawnable")? || num(&e, "RotorRadius") <= 0. {
            return Ok(());
        }
        item.kind = "rotor".into();
        item.title = field(&e, "PrintName");
        field(&e, "MDL")
    } else {
        item.title = field(env, "modelName");
        item.view = clean(&field(env, "handsPath")).unwrap_or_default();
        let model = field(env, "modelPath");
        item.kind = if model.contains("/c_arms") {
            "hands"
        } else {
            "actor"
        }
        .into();
        model
    };
    if let Some(k) = clean(&raw).filter(|s| s.starts_with("models/") && s.ends_with(".mdl")) {
        defs.entry(k).or_insert(item);
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(
        args.len() == 3 && args[0] == "--run-lua",
        "xsource-addons --run-lua ПАПКА_WORKSHOP НОВЫЙ_ФАЙЛ.json"
    );
    let mut defs = Items::new();
    let mut sounds = BTreeMap::new();
    let (mut ran, mut failed) = (0, 0);
    for path in workshop::archives(Path::new(&args[1]))? {
        let bytes = xsource::import::read_limited(&path, workshop::MAX_ARCHIVE)?;
        let archive = gma::parse(&bytes, &Limits::default())?;
        let assets: Vec<_> = archive
            .entries()
            .iter()
            .filter_map(|e| clean(&e.path))
            .filter(|n| n.starts_with("sound/"))
            .collect();
        let before = defs.len();
        let start = ran;
        for (i, e) in archive.entries().iter().enumerate() {
            let Some(name) =
                clean(&e.path).filter(|s| s.starts_with("lua/") && s.ends_with(".lua"))
            else {
                continue;
            };
            ensure!(ran + failed < 2048, "Лимит числа сценариев");
            let result = (|| -> Result<()> {
                ensure!(
                    !e.path_is_unsafe() && e.size <= 256 << 10,
                    "Границы скрипта"
                );
                let src = std::str::from_utf8(archive.entry_bytes(i)?)?;
                let (_lua, env) = execute(src, &assets)?;
                extract(&env, &name, &mut defs, &mut sounds)
            })();
            match result {
                Ok(()) => ran += 1,
                Err(e) => {
                    failed += 1;
                    eprintln!(
                        "Пропуск {name} — {}",
                        e.to_string().lines().next().unwrap_or_default()
                    );
                }
            }
        }
        println!(
            "{} • запусков {} • записей {}",
            archive.metadata.name,
            ran - start,
            defs.len() - before
        );
    }
    for d in defs.values_mut() {
        if let Some(sound) = sounds.get(&d.sound.to_lowercase()) {
            d.sound = sound.clone();
        }
    }
    let data = serde_json::to_vec_pretty(&defs)?;
    ensure!(
        !defs.is_empty() && data.len() <= 1 << 20,
        "Проверьте размер каталога"
    );
    let mut file = fs::File::create_new(&args[2]).context("Укажите новый файл JSON")?;
    std::io::Write::write_all(&mut file, &data)?;
    println!(
        "Выполнено {ran}, пропущено {failed}, описаний {}, звуков {}",
        defs.len(),
        sounds.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registration_only() {
        let src = r#"if SERVER && !CLIENT then SWEP.Primary.Damage=12 end // test
        assert_value="a!b//c" "#;
        let (_lua, env) = execute(src, &[]).unwrap();
        assert_eq!(field(&env, "assert_value"), "a!b//c");
        assert_eq!(
            num(
                &env.raw_get::<Table>("SWEP")
                    .unwrap()
                    .raw_get::<Table>("Primary")
                    .unwrap(),
                "Damage"
            ),
            12.
        );
        for key in [
            "os",
            "load",
            "loadfile",
            "dofile",
            "require",
            "debug",
            "io",
            "package",
            "pcall",
            "coroutine",
            "_G",
        ] {
            assert!(env.raw_get::<mlua::Value>(key).unwrap().is_nil());
        }
        assert!(execute("while true do end", &[]).is_err());
        assert!(execute("s='12345' while true do s=s..s end", &[]).is_err());
        assert!(execute("\x1bLua", &[]).is_err());
    }
}

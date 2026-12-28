//! A portable, user-initiated profile. Only video properties go into the file.
//! Render and benchmark jobs never depend on the neighbouring executable state.
use super::{CONTROLS, Options};
use anyhow::{Context, Result, bail, ensure};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use xsource_renderer::UpscaleMode;
const MAGIC: &str = "Xsource Video 1";
const MODES: &[(&str, UpscaleMode)] = &{
    use UpscaleMode::*;
    [
        ("off", Off),
        ("native", TaauNative),
        ("quality", TaauQuality),
        ("balanced", TaauBalanced),
        ("performance", TaauPerformance),
        ("ultra", TaauUltra),
        ("fsr-native", FsrNative),
        ("fsr-quality", FsrQuality),
        ("fsr-balanced", FsrBalanced),
        ("fsr-performance", FsrPerformance),
        ("dlaa", Dlaa),
        ("dlss", DlssQuality),
        ("dlss-balanced", DlssBalanced),
        ("dlss-performance", DlssPerformance),
        ("dlss-ultra", DlssUltra),
    ]
};

fn path() -> Result<PathBuf> {
    let mut p = std::env::current_exe()?;
    p.set_file_name("xsource-video.ini");
    Ok(p)
}

fn encode(o: &Options) -> String {
    let key = MODES
        .iter()
        .find(|(_, m)| *m == o.upscale)
        .expect("all scale modes")
        .0;
    let mut text = format!("{MAGIC}\nupscale={key}\n");
    for (name, b) in [
        ("shadows", o.shadows),
        ("ao", o.ao),
        ("fxaa", o.aa),
        ("normals", o.normal_maps),
        ("rt-shadows", o.rtx_shadows),
        ("rt-reflections", o.rtx_reflections),
        ("rt-gi", o.rtx_gi),
        ("path-tracing", o.path_tracing),
        ("rt-relight", o.rtx_relight),
    ] {
        text.push_str(&format!("{name}={b}\n"));
    }
    for c in CONTROLS {
        text.push_str(&format!("{}={}\n", c.key, o.dial(c.id)));
    }
    text
}

fn decode(text: &str, o: &mut Options) -> Result<()> {
    let mut out = *o;
    let mut lines = text.lines();
    ensure!(lines.next() == Some(MAGIC), "Неизвестный формат настроек");
    for line in lines.filter(|s| !s.trim().is_empty()) {
        let (key, value) = line
            .split_once('=')
            .context("Не указано значение параметра")?;
        match key {
            "upscale" => {
                out.upscale =
                    UpscaleMode::from_cli(value).context("Неизвестный метод реконструкции")?
            }
            "shadows" => out.shadows = value.parse()?,
            "ao" => out.ao = value.parse()?,
            "fxaa" => out.aa = value.parse()?,
            "normals" => out.normal_maps = value.parse()?,
            "rt-shadows" => out.rtx_shadows = value.parse()?,
            "rt-reflections" => out.rtx_reflections = value.parse()?,
            "rt-gi" => out.rtx_gi = value.parse()?,
            "path-tracing" => out.path_tracing = value.parse()?,
            "rt-relight" => out.rtx_relight = value.parse()?,
            _ => {
                if let Some(c) = CONTROLS.iter().find(|c| c.key == key) {
                    let v: f32 = value.parse()?;
                    ensure!(v.is_finite(), "Некорректное число");
                    out.adjust(c.id, v);
                } else {
                    bail!("Неизвестный параметр видео");
                }
            }
        }
    }
    *o = out;
    Ok(())
}

fn read(p: &Path) -> Result<String> {
    ensure!(
        p.symlink_metadata()?.file_type().is_file(),
        "Профиль должен быть обычным файлом"
    );
    let mut s = String::new();
    std::fs::File::open(p)?.take(8193).read_to_string(&mut s)?;
    ensure!(s.len() <= 8192, "Слишком большой профиль");
    Ok(s)
}
fn save_to(o: &Options, path: &Path) -> Result<()> {
    if path.try_exists()? {
        ensure!(
            read(path)?.lines().next() == Some(MAGIC),
            "Этот файл занят другим приложением"
        );
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = std::fs::File::create_new(&tmp)?;
    let result = (|| -> Result<()> {
        file.write_all(encode(o).as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}
pub(super) fn save(o: &Options) -> Result<()> {
    save_to(o, &path()?)
}
pub(super) fn load(o: &mut Options) -> Result<()> {
    decode(&read(&path()?)?, o)
}
pub(crate) fn apply_local(o: &mut Options) {
    if path().is_ok_and(|p| p.is_file())
        && let Err(e) = load(o)
    {
        eprintln!("Настройки экрана пропущены. {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scale_names_and_grades_round_trip_without_editor_state() {
        for mode in UpscaleMode::ALL {
            let mut input = Options {
                upscale: mode,
                shadows: false,
                rtx_gi: true,
                path_tracing: true,
                aa: false,
                normal_maps: false,
                ..Default::default()
            };
            for c in CONTROLS {
                input.adjust(c.id, c.max);
            }
            let mut dest = Options {
                selected: Some(4),
                grid: true,
                time: 4.,
                ..Default::default()
            };
            decode(&encode(&input), &mut dest).unwrap();
            assert_eq!(mode, dest.upscale);
            assert_eq!(encode(&input), encode(&dest));
            assert!(dest.grid && dest.selected == Some(4) && dest.time == 4.);
        }
    }
    #[test]
    fn corrupted_profile_does_not_apply_partial_changes_or_overwrite_another_file() {
        let mut dest = Options::default();
        let before = encode(&dest);
        for bad in [
            "upscale=broken",
            "exposure=NaN",
            "normals=abc",
            "file=some/path",
        ] {
            assert!(decode(&format!("{MAGIC}\nupscale=dlss\n{bad}"), &mut dest).is_err());
            assert_eq!(before, encode(&dest));
        }
        let dir = std::env::temp_dir().join(format!("xsource-settings-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let p = dir.join("video.ini");
        save_to(&dest, &p).unwrap();
        save_to(&dest, &p).unwrap();
        assert_eq!(read(&p).unwrap(), before);
        std::fs::write(&p, "user data").unwrap();
        assert!(save_to(&dest, &p).is_err());
        assert_eq!(read(&p).unwrap(), "user data");
        std::fs::remove_file(&p).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
}

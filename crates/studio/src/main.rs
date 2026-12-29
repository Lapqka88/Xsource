mod audio_out;
mod builder_tools;
mod capture;
mod cartography;
mod commands;
mod editor;
mod glass;
mod graphics_device;
mod icons;
mod io_inspector;
mod motion_lab;
mod palette;
mod panels;
mod play_hud;
mod profiler;
mod project_ui;
mod terrain_panel;
mod theme;
mod video;
mod viewport;
mod workspace;

use anyhow::{Context, Result, bail, ensure};
use std::{path::PathBuf, time::Instant};
use xsource::import;
use xsource_renderer::Options;

mod terrain_args;
#[derive(Clone, Default)]
pub(crate) struct Args {
    pub terrain: terrain_args::TerrainArgs,
    pub file: Option<PathBuf>,
    pub mounts: Vec<PathBuf>,
    pub render: Option<PathBuf>,
    pub record: Option<PathBuf>,
    pub duration: Option<f32>,
    pub live_frames: u32,
    pub sweep: bool,
    pub ui_capture: Option<PathBuf>,
    pub select: Option<usize>,
    pub tabs: Option<String>,
    pub frames: u32,
    pub size: [u32; 2],
    pub play: bool,
    pub options: Options,
    pub camera: Option<[f32; 5]>,
    pub motion: motion_lab::MotionArgs,
    pub coast: bool,
    pub camp: bool,
    pub take: Option<xsource::coast::Take>,
    pub at: f32,
    pub sun: Option<f32>,
    pub surge: bool,
    pub weir: bool,
}

fn finite_value(text: &str) -> Result<f32> {
    let value: f32 = text.parse().context("Ожидается число")?;
    ensure!(value.is_finite(), "Требуется конечное число");
    Ok(value)
}

fn main() -> Result<()> {
    let mut a = Args {
        size: [1440, 900],
        ..Default::default()
    };
    if !std::env::args().skip(1).any(|s| {
        matches!(
            s.as_str(),
            "--render" | "--record" | "--ui-capture" | "--bench" | "--live-bench" | "--defaults"
        )
    }) {
        video::profile::apply_local(&mut a.options);
    }
    let mut args = std::env::args().skip(1);
    while let Some(s) = args.next() {
        let mut value = || args.next().with_context(|| format!("{s} требует значение"));
        if a.terrain.parse(&s, &mut value)? || a.motion.parse(&s, &mut value)? {
            continue;
        }
        if let Some((id, v)) = video::parse(&s, &mut value)? {
            a.options.adjust(id, v);
            continue;
        }
        match s.as_str() {
            "--mount" => a.mounts.push(value()?.into()),
            "--play" => a.play = true,
            "--defaults" => {}
            "--coast" => a.coast = true,
            "--camp" => {
                a.coast = true;
                a.camp = true;
            }
            "--take" => a.take = Some(value()?.parse().map_err(anyhow::Error::msg)?),
            "--at" => a.at = finite_value(&value()?)?.clamp(0., 900.),
            "--sun" => a.sun = Some(finite_value(&value()?)?),
            "--surge" => a.surge = true,
            "--weir" => a.weir = true,
            "--render" => a.render = Some(value()?.into()),
            "--record" => a.record = Some(value()?.into()),
            "--duration" => a.duration = Some(finite_value(&value()?)?),
            "--sweep" => a.sweep = true,
            "--live-bench" => a.live_frames = value()?.parse::<u32>()?.clamp(1, 100000),
            "--ui-capture" => a.ui_capture = Some(value()?.into()),
            "--select" => a.select = Some(value()?.parse()?),
            "--tabs" => a.tabs = Some(value()?),
            "--bench" => a.frames = value()?.parse::<u32>()?.clamp(1, 100000),
            "--no-shadows" => a.options.shadows = false,
            "--no-ao" => a.options.ao = false,
            "--no-normal-maps" => a.options.normal_maps = false,
            "--show-normals" => a.options.view = xsource_renderer::View::Normal,
            "--no-aa" => a.options.aa = false,
            "--flashlight" => a.options.flashlight = true,
            "--rtx" | "--rtx-relight" | "--path-tracing" => {
                a.options.rtx_shadows = true;
                a.options.rtx_reflections = true;
                a.options.rtx_gi = true;
                a.options.path_tracing |= s == "--path-tracing";
                a.options.rtx_relight |= s != "--rtx";
                if a.options.upscale == xsource_renderer::UpscaleMode::Off {
                    a.options.upscale = xsource_renderer::UpscaleMode::TaauNative;
                }
            }
            "--upscale" => {
                let mode = value()?;
                a.options.upscale = xsource_renderer::UpscaleMode::from_cli(&mode).context(
                    "Используйте --upscale off|native|quality|balanced|performance|ultra|fsr-native|fsr|fsr-balanced|fsr-performance|dlaa|dlss|dlss-balanced|dlss-performance|dlss-ultra",
                )?;
            }
            "--camera" => {
                let mut v = [0.; 5];
                for x in &mut v {
                    *x = finite_value(&value()?)?;
                }
                ensure!(
                    v[4].abs() < 90.,
                    "Наклон камеры должен быть между −90 и 90 градусами"
                );
                a.camera = Some(v);
            }
            "--size" => {
                let text = value()?;
                let (w, h) = text
                    .split_once('x')
                    .context("Используйте --size 1920x1080")?;
                a.size = [w.parse()?, h.parse()?];
                ensure!(
                    a.size.iter().all(|s| (64..=8192).contains(s)),
                    "Каждая сторона кадра должна быть от 64 до 8192 пикселей"
                );
            }
            "-h" | "--help" => {
                println!(
                    "Xsource Studio {} | Rust + wgpu\nxsource [ФАЙЛ|ПРОЕКТ] [--mount ПАПКА] [--play] [--size 1280x720]\n  --walk    Процедурная ходьба NPC. T — остановка, G — темп, R — заново, E и Shift+E — толчок\n  --motion  [--shove Н·с] [--at СЕКУНДЫ]  Стенд манекена, толчок в грудь через 0,4 с\n    --render КАДР.png или --record КЛИП.mp4 [--duration СЕКУНДЫ]\n  --forest [--weir] [--valley5] [--seed 731] [--span 1024|2048|4096|8192] [--density 1] [--relief 1] [--start forest|river|meadow|beach|ridge|snow|vista|surf|trail|field | --point X_М Y_М] [--sun 34] [--weather clear|mist|rain|thunder]\n  --coast | --camp  [--take lift|roll|pour|coat|fire|douse|soak|hearth|mix|quench]  [--sun ВЫСОТА_В_ГРАДУСАХ]  [--surge]  [--at СЕКУНДЫ]\n  --record КЛИП.mp4 [--duration СЕКУНДЫ]  --live-bench КАДРЫ  [--sweep]\n  --render КАДР.png  --bench КАДРЫ  --camera X Y Z YAW PITCH\n  --rtx  --rtx-relight  --path-tracing  --upscale off|native|quality|balanced|performance|ultra|fsr-native|fsr|fsr-balanced|fsr-performance|dlaa|dlss|dlss-balanced|dlss-performance|dlss-ultra\n  --no-shadows  --no-ao  --no-aa  --no-normal-maps  --show-normals\n  --exposure ЧИСЛО  --bloom ЧИСЛО  --sharpness ЧИСЛО  --contrast ЧИСЛО  --saturation ЧИСЛО\n  --temperature ЧИСЛО  --tint ЧИСЛО  --gamma ЧИСЛО  --lift ЧИСЛО  --highlights ЧИСЛО\n  --grain ЧИСЛО  --vignette ЧИСЛО  --occlusion ЧИСЛО  --bloom-threshold ЧИСЛО\n  --flashlight  --ui-capture ОКНО.png\n  --select ИНДЕКС  --tabs map|hierarchy|palette,object|io|materials|scene|graphics,project|content|profiler|console  --defaults\n  --volume-steps 4..24  --refraction 0..2  --contact-radius 0.4..2  --air-density 0.3..2\nСм. docs/graphics.md. Без файла откроется сцена «Док 07».",
                    env!("CARGO_PKG_VERSION")
                );
                return Ok(());
            }
            _ if !s.starts_with('-') && a.file.is_none() => a.file = Some(s.into()),
            _ => bail!("Неизвестный аргумент: {s}"),
        }
    }
    if let Some(root) = a.file.as_deref().and_then(import::map_root)
        && !a.mounts.contains(&root)
    {
        a.mounts.insert(0, root);
    }
    let t = Instant::now();
    let lab = a.motion.lab.is_some();
    let lab_capture = lab && a.ui_capture.is_some() && (a.play || a.at > 0.);
    ensure!(
        a.motion.shove.is_none()
            || (lab && (a.render.is_some() || a.record.is_some() || lab_capture)),
        "Для --shove укажите --motion или --walk и режим --render, --record либо --ui-capture с --at"
    );
    if lab_capture {
        a.play = true;
    }
    let mut scene = if let Some(lab) = a.motion.lab {
        ensure!(
            !a.terrain.enabled && !a.coast && a.file.is_none(),
            "Для --motion и --walk не указывайте другой уровень или параметры генератора"
        );
        lab.scene()
    } else if a.terrain.enabled {
        a.terrain.generate(a.coast || a.file.is_some())?
    } else if a.coast {
        ensure!(a.file.is_none(), "Укажите либо --coast, либо файл сцены");
        if a.camp {
            xsource::coast::camp()
        } else {
            xsource::coast::beach()
        }
    } else if let Some(f) = &a.file {
        if f.is_dir()
            || f.file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case(xsource::project::PROJECT_FILE))
            || f.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            let (project, dir) = xsource::project::Project::load(f)?;
            let idx = project
                .levels
                .iter()
                .position(|l| l.id.eq_ignore_ascii_case(&project.start_level))
                .unwrap_or(0);
            let scene_path = project.level_path(&dir, &project.levels[idx].scene_file)?;
            xsource::Scene::load(&scene_path)?
        } else if f.is_file() {
            import::load(f, &a.mounts)?
        } else {
            let mut fs = import::Content::default();
            for path in &a.mounts {
                fs.mount(path)?;
            }
            import::open(fs, &f.to_string_lossy())?
        }
    } else {
        xsource::demo()
    };
    let valley = xsource::wild::Config::from_scene(&scene).is_some();
    let animation = a.record.is_some() || a.live_frames > 0;
    ensure!(
        !a.sweep || animation,
        "Панорама --sweep доступна для --record и --live-bench"
    );
    let offscreen = animation || a.render.is_some() || a.frames > 0;
    ensure!(
        !a.weir || (valley && offscreen && !a.surge),
        "Для --weir укажите долину и режим --live-bench, --bench, --render или --record без --surge"
    );
    if animation {
        ensure!(
            a.frames == 0
                && a.render.is_none()
                && a.ui_capture.is_none()
                && !(a.live_frames > 0 && a.record.is_some()),
            "Для записи, снимка и замера нужны отдельные запуски"
        );
        ensure!(
            xsource::coast::is_beach(&scene) || valley || lab,
            "Для --record или --live-bench нужен берег, долина, --motion или --walk"
        );
    }
    if let Some(duration) = a.duration {
        ensure!(
            a.record.is_some() && (1. / 60.0..=600.).contains(&duration),
            "Для --duration укажите --record и длительность от одного кадра до 600 секунд"
        );
    }
    if let Some(take) = a.take {
        take.check_scene(&scene).map_err(anyhow::Error::msg)?;
        if !offscreen {
            a.play = true;
        }
    }
    if (a.at > 0. && !lab) || a.surge || a.sun.is_some() {
        ensure!(
            xsource::coast::is_beach(&scene) || valley,
            "Для --sun и --surge нужен берег или долина, для --at также подходят --motion и --walk"
        );
    }
    ensure!(
        !a.surge || a.play || offscreen,
        "Для волны добавьте --play, --render или --bench"
    );
    ensure!(
        a.at == 0. || offscreen || lab_capture,
        "Для --at нужен снимок, замер или запись ролика"
    );
    if let Some(angle) = a.sun {
        xsource::coast::daylight(&mut scene, angle);
    }
    if let Some([x, y, z, yaw, pitch]) = a.camera {
        scene.camera.pos = xsource::Vec3::new(x, y, z);
        scene.camera.yaw = yaw;
        scene.camera.pitch = pitch;
    }
    if let Some(c) = xsource::wild::Config::from_scene(&scene) {
        println!(
            "{} | {} м | {} | рельеф и лес формируются при запуске",
            scene.name,
            c.span,
            c.layout.marker()
        );
    } else {
        println!(
            "{} | {} объектов | {} треугольников | импорт {:.1} мс",
            scene.name,
            scene.entities.len(),
            scene.triangles(),
            t.elapsed().as_secs_f64() * 1000.
        );
    }
    for note in &scene.notes {
        println!("{note}");
    }
    if offscreen {
        return capture::run(&a, &mut scene);
    }
    editor::run(&a, scene)
}

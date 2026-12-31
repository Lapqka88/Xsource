//! Standalone Xsource game runtime with a local content browser.
#[path = "../actors.rs"]
mod actors;
#[path = "../audio_out.rs"]
mod audio_out;
#[path = "../frame_probe.rs"]
mod frame_probe;
#[path = "../glass.rs"]
mod glass;
#[path = "../graphics_device.rs"]
mod graphics_device;
#[path = "../motion_lab.rs"]
mod motion_lab;
#[path = "../pause.rs"]
mod pause;
#[path = "../play_hud.rs"]
mod play_hud;
#[path = "../player_ui.rs"]
mod player_ui;
#[path = "../video.rs"]
mod video;

use anyhow::{Context, Result, bail, ensure};
use eframe::egui::{self, Color32, Key, Pos2, Rect, ViewportCommand};
use eframe::egui_wgpu;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use xsource::{
    Scene, import,
    project::{GameSettings, PROJECT_FILE, Project},
    sim::{PlayerInput, Simulation},
};
use xsource_renderer::{Options, Renderer, Stats, UpscaleMode};

#[path = "../terrain_args.rs"]
mod terrain_args;
#[derive(Clone)]
struct Args {
    console: bool,
    main_menu: bool,
    terrain: terrain_args::TerrainArgs,
    motion: motion_lab::MotionArgs,
    actors: Option<PathBuf>,
    actor: Option<String>,
    workshop: Option<PathBuf>,
    definitions: Option<PathBuf>,
    third_person: bool,
    ambush: bool,
    no_hud: bool,
    fire_frame: bool,
    shots: Option<u32>,
    check_sandbox: bool,
    earthwork: bool,
    aim: bool,
    clips: bool,
    coast: bool,
    camp: bool,
    game: Option<xsource::sim::BeachGame>,
    take: Option<xsource::coast::Take>,
    surge: bool,
    swell: bool,
    weir: bool,
    check_weir: bool,
    barricade: bool,
    sandbox: bool,
    range: Option<xsource::sim::ballistics::Payload>,
    sun: Option<f32>,
    target: Option<PathBuf>,
    mounts: Vec<PathBuf>,
    level: Option<String>,
    size: [u32; 2],
    rtx: bool,
    start_paused: bool,
    uncapped: bool,
    fps_bench: Option<usize>,
    defaults: bool,
    telemetry: bool,
    rtx_relight: bool,
    path_tracing: bool,
    upscale: Option<UpscaleMode>,
    controls: Vec<(xsource_renderer::Dial, f32)>,
    ui_capture: Option<PathBuf>,
    capture_time: Option<f32>,
    skip_intro: bool,
    normal_maps: bool,
    show_normals: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            terrain: Default::default(),
            motion: Default::default(),
            actors: None,
            actor: None,
            workshop: None,
            console: false,
            main_menu: false,
            definitions: None,
            third_person: false,
            ambush: false,
            no_hud: false,
            fire_frame: false,
            shots: None,
            check_sandbox: false,
            earthwork: false,
            aim: false,
            clips: false,
            coast: false,
            camp: false,
            game: None,
            take: None,
            surge: false,
            swell: false,
            weir: false,
            check_weir: false,
            barricade: false,
            sandbox: false,
            range: None,
            sun: None,
            target: None,
            mounts: Vec::new(),
            level: None,
            size: [1440, 900],
            rtx: false,
            start_paused: false,
            uncapped: false,
            fps_bench: None,
            defaults: false,
            telemetry: false,
            rtx_relight: false,
            path_tracing: false,
            upscale: None,
            controls: vec![],
            ui_capture: None,
            capture_time: None,
            skip_intro: false,
            normal_maps: true,
            show_normals: false,
        }
    }
}

fn parse_args() -> Result<Args> {
    let mut a = Args::default();
    let mut iter = std::env::args().skip(1);
    while let Some(arg) = iter.next() {
        let mut value = || {
            iter.next()
                .with_context(|| format!("{arg} требует значение"))
        };
        if a.terrain.parse(&arg, &mut value)? || a.motion.parse(&arg, &mut value)? {
            continue;
        }
        if let Some(setting) = video::parse(&arg, &mut value)? {
            a.controls.push(setting);
            continue;
        }
        match arg.as_str() {
            "--third-person" => a.third_person = true,
            "--ambush" => a.ambush = true,
            "--no-hud" => a.no_hud = true,
            "--fire-frame" => a.fire_frame = true,
            "--check-sandbox" => a.check_sandbox = true,
            "--console" => {
                a.console = true;
                a.start_paused = true;
            }
            "--menu" => {
                a.main_menu = true;
                a.start_paused = true;
            }
            "--earthwork" => a.earthwork = true,
            "--aim" => a.aim = true,
            "--clips" => a.clips = true,
            "--workshop" => a.workshop = Some(value()?.into()),
            "--definitions" => a.definitions = Some(value()?.into()),
            "--actors" => a.actors = Some(value()?.into()),
            "--actor" => a.actor = Some(value()?),
            "--coast" => a.coast = true,
            "--camp" => {
                a.coast = true;
                a.camp = true;
            }
            "--game" => a.game = Some(value()?.parse().map_err(anyhow::Error::msg)?),
            "--take" => a.take = Some(value()?.parse().map_err(anyhow::Error::msg)?),
            "--surge" => a.surge = true,
            "--swell" => a.swell = true,
            "--weir" => a.weir = true,
            "--check-weir" => {
                a.weir = true;
                a.check_weir = true;
            }
            "--barricade" => a.barricade = true,
            "--sandbox" => {
                a.sandbox = true;
                a.terrain.enabled = true;
                a.barricade = true;
            }
            "--range" => {
                use xsource::sim::ballistics::Payload::*;
                a.range = Some(match value()?.as_str() {
                    "shell" => Shell,
                    "tracer" => Tracer,
                    "flare" => Flare,
                    _ => anyhow::bail!("Для --range укажите shell, tracer или flare"),
                });
            }
            "--sun" => {
                let v: f32 = value()?.parse()?;
                ensure!(v.is_finite(), "Некорректная высота солнца");
                a.sun = Some(v);
            }
            "--mount" => a.mounts.push(value()?.into()),
            "--level" => a.level = Some(value()?),
            "--paused" => a.start_paused = true,
            "--defaults" => a.defaults = true,
            "--stats" => a.telemetry = true,
            "--uncapped" => a.uncapped = true,
            "--shots" => {
                let shots = value()?.parse()?;
                ensure!(
                    (1..=64).contains(&shots),
                    "Для серии нужно от 1 до 64 выстрелов"
                );
                a.shots = Some(shots);
                a.fire_frame = true;
            }
            "--fps-bench" => {
                let count = value()?.parse()?;
                ensure!(
                    (1..=100000).contains(&count),
                    "Для замера нужно от 1 до 100000 кадров"
                );
                a.fps_bench = Some(count);
            }
            "--rtx" => a.rtx = true,
            "--path-tracing" => {
                a.rtx = true;
                a.path_tracing = true;
                a.rtx_relight = true;
            }
            "--rtx-relight" => {
                a.rtx = true;
                a.rtx_relight = true;
            }
            "--upscale" => {
                let mode = value()?;
                a.upscale = Some(UpscaleMode::from_cli(&mode).context(
                    "Используйте --upscale off|native|quality|balanced|performance|ultra|fsr-native|fsr|fsr-balanced|fsr-performance|dlaa|dlss|dlss-balanced|dlss-performance|dlss-ultra",
                )?);
            }
            "--ui-capture" => a.ui_capture = Some(value()?.into()),
            "--at" => {
                let time = value()?.parse::<f32>()?;
                ensure!(
                    (0.0..=600.0).contains(&time),
                    "Время кадра должно быть от 0 до 600 секунд"
                );
                a.capture_time = Some(time);
            }
            "--skip-intro" => a.skip_intro = true,
            "--no-normal-maps" => a.normal_maps = false,
            "--show-normals" => a.show_normals = true,
            "--size" => {
                let text = value()?;
                let (w, h) = text
                    .split_once('x')
                    .context("Используйте --size 1920x1080")?;
                a.size = [w.parse()?, h.parse()?];
                ensure!(
                    a.size.iter().all(|&s| (64..=8192).contains(&s)),
                    "Некорректный размер окна"
                );
            }
            "-h" | "--help" => {
                println!(
                    "Xsource Player {} | Rust + wgpu\nxsource-player [ПРОЕКТ|СЦЕНА|КАТАЛОГ_ИГРЫ] [--level ИМЯ] [--mount ПАПКА]\n  --actors ПАПКА_ИГРЫ [--workshop ПАПКА [--definitions КАТАЛОГ.json]] [--mount АДДОН.gma] [--actor models/ИМЯ.mdl] [--third-person] [--ambush] [--fire-frame] [--earthwork]  Каталог местных моделей в зале. F2 — выбор, Home — манекен\n  --walk [--ambush]    Дуэль с --ambush. Процедурная ходьба NPC. T — остановка, G — темп, R — заново, E и Shift+E — толчок\n  --motion  Испытательный зал с активным манекеном\n  --forest [--sandbox [--check-sandbox]] [--swell] [--weir | --check-weir] [--range shell|tracer|flare] [--barricade] [--valley5] [--seed 731] [--span 1024|2048|4096|8192] [--density 1] [--relief 1] [--start forest|river|meadow|beach|ridge|snow|vista|surf|trail|field | --point X_М Y_М] [--sun 34] [--weather clear|mist|rain|thunder]\n  --coast | --camp  [--game free|aim|distance|mound] [--take lift|roll|pour|coat|fire|douse|soak|hearth|mix|quench]  [--sun ВЫСОТА_В_ГРАДУСАХ]  [--surge]\n  --menu    Меню Player   --console    Консоль (Ё или F3)   O    Кратность оптики\n  --no-hud  --defaults  --paused  --skip-intro  --stats  --uncapped  --fps-bench КАДРЫ [--range shell|tracer|flare --shots 1..64]  --size 1280x720\n  --rtx  --rtx-relight  --path-tracing  --clips  --aim  --upscale off|native|quality|balanced|performance|ultra|fsr-native|fsr|fsr-balanced|fsr-performance|dlaa|dlss|dlss-balanced|dlss-performance|dlss-ultra\n  --no-normal-maps  --show-normals  --ui-capture ОКНО.png [--at СЕКУНДЫ]\n  --volume-steps 4..24  --refraction 0..2  --contact-radius 0.4..2  --air-density 0.3..2\nСм. docs/graphics.md. Для паузы нажмите Esc.",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            _ if !arg.starts_with('-') && a.target.is_none() => a.target = Some(arg.into()),
            _ => bail!("Неизвестный аргумент: {arg}"),
        }
    }
    ensure!(
        a.actor.is_none() || a.actors.is_some(),
        "Для --actor нужна папка игры в --actors"
    );
    ensure!(
        a.workshop.is_none() || a.actors.is_some(),
        "Для --workshop нужен --actors"
    );
    ensure!(
        a.definitions.is_none() || a.workshop.is_some(),
        "Для --definitions нужен --workshop"
    );
    ensure!(
        !a.ambush
            || (a.actors.is_some() && a.terrain.enabled)
            || a.motion.lab == Some(motion_lab::Lab::Walk),
        "Для --ambush укажите --walk или --actors и --forest"
    );
    ensure!(
        !a.weir
            || (a.terrain.enabled
                && a.range.is_none()
                && !a.earthwork
                && !a.check_sandbox
                && !a.swell),
        "Для насыпи укажите --forest или --sandbox без других опытов"
    );
    ensure!(
        !a.check_weir || (a.capture_time.is_some_and(|t| t > 0.) && !a.start_paused),
        "Для --check-weir укажите --at и --ui-capture без паузы"
    );
    ensure!(
        !a.check_sandbox || (a.sandbox && a.capture_time.is_some() && !a.start_paused),
        "Для --check-sandbox укажите --sandbox, --at и --ui-capture без паузы"
    );
    ensure!(
        a.range.is_none()
            || (a.terrain.enabled && (a.actors.is_none() || a.sandbox) && !a.earthwork),
        "Для --range нужен --forest без --earthwork. При наличии --actors добавьте --sandbox"
    );
    anyhow::ensure!(
        !a.barricade || a.range.is_some() || a.sandbox,
        "Для щита --barricade укажите --forest и --range"
    );
    ensure!(
        a.shots.is_none() || (a.fps_bench.is_some() && a.range.is_some()),
        "Для --shots укажите --range и --fps-bench"
    );
    ensure!(
        !a.fire_frame
            || (a.fps_bench.is_some() && a.range.is_some())
            || ((a.actors.is_some() || a.ambush || a.range.is_some()) && a.capture_time.is_some()),
        "Для --fire-frame укажите --actors, --range или --ambush вместе с --at и --ui-capture либо --fps-bench и --range"
    );
    if a.actors.is_some() {
        ensure!(
            a.motion.lab.is_none() && a.motion.shove.is_none(),
            "Не совмещайте --actors с --motion, --walk или --shove"
        );
        if !a.terrain.enabled {
            a.motion.lab = Some(motion_lab::Lab::Mannequin);
            a.start_paused |= a.actor.is_none();
        }
    }
    if let Some(target) = a.target.clone() {
        if let Some(root) = import::map_root(&target) {
            if !a.mounts.contains(&root) {
                a.mounts.insert(0, root);
            }
        } else if target.is_dir()
            && !target.join(PROJECT_FILE).exists()
            && target.join("maps").is_dir()
            || target.is_file()
                && target
                    .file_name()
                    .is_some_and(|f| f.eq_ignore_ascii_case("gameinfo.txt"))
        {
            let root = if target.is_dir() {
                target
            } else {
                target.parent().context("Укажите папку игры")?.to_owned()
            };
            a.mounts.insert(0, root);
            a.target = None;
            if a.level.is_none() {
                a.level = Some(String::new());
            }
        }
    }
    ensure!(
        a.capture_time.is_none() || a.ui_capture.is_some(),
        "Для --at нужен --ui-capture"
    );
    ensure!(
        a.motion.shove.is_none() || (a.motion.lab.is_some() && a.capture_time.is_some()),
        "Для --shove укажите --motion или --walk вместе с --ui-capture и --at"
    );
    ensure!(
        a.fps_bench.is_none() || (!a.start_paused && a.ui_capture.is_none()),
        "Для --fps-bench запустите игру без паузы и снимка окна"
    );
    Ok(a)
}

fn named_map<'a>(maps: &'a [String], name: &str) -> Option<&'a String> {
    let key = name.trim().replace('\\', "/");
    maps.iter()
        .find(|m| m.eq_ignore_ascii_case(&key))
        .or_else(|| {
            maps.iter()
                .find(|m| m.eq_ignore_ascii_case(&format!("maps/{key}.bsp")))
        })
        .or_else(|| {
            maps.iter().find(|m| {
                Path::new(m)
                    .file_stem()
                    .is_some_and(|stem| stem.eq_ignore_ascii_case(&key))
            })
        })
}

type LoadedProject = (Project, PathBuf);

fn discover_initial(args: &Args) -> Result<(Option<LoadedProject>, Scene, usize, Vec<String>)> {
    let mut mounted_maps = Vec::new();
    if let Some(lab) = args.motion.lab {
        ensure!(
            !args.terrain.enabled && !args.coast && args.target.is_none() && args.level.is_none(),
            "Для --motion и --walk не указывайте другой уровень или параметры генератора"
        );
        let scene = if args.ambush {
            let mut duel = xsource::sim::motion::duel_scene();
            if !args.mounts.is_empty() {
                let mut fs = xsource::import::Content::default();
                for m in &args.mounts {
                    fs.mount(m)?;
                }
                xsource::sim::workshop::training_audio(&mut duel, &fs);
            }
            duel
        } else {
            lab.scene()
        };
        return Ok((None, scene, 0, mounted_maps));
    }
    if args.terrain.enabled {
        return Ok((
            None,
            args.terrain
                .generate(args.coast || args.target.is_some() || args.level.is_some())?,
            0,
            mounted_maps,
        ));
    }
    if args.coast {
        ensure!(
            args.target.is_none() && args.level.is_none(),
            "Укажите либо --coast, либо свой уровень"
        );
        return Ok((
            None,
            if args.camp {
                xsource::coast::camp()
            } else {
                xsource::coast::beach()
            },
            0,
            mounted_maps,
        ));
    }
    if !args.mounts.is_empty() {
        let mut fs = import::Content::default();
        for m in &args.mounts {
            fs.mount(m)?;
        }
        mounted_maps = fs
            .list()
            .into_iter()
            .filter(|s| s.ends_with(".bsp") || s.ends_with(".vmf"))
            .collect();
        if args.target.is_none()
            && let Some(wanted) = &args.level
        {
            let selected = if wanted.is_empty() {
                mounted_maps
                    .iter()
                    .find(|m| !m.starts_with("maps/background") && !m.starts_with("maps/credits"))
                    .or(mounted_maps.first())
            } else {
                named_map(&mounted_maps, wanted)
            }
            .context("Карта не найдена в подключённых каталогах")?;
            let scene = import::open(fs, selected)?;
            return Ok((None, scene, 0, mounted_maps));
        }
    }

    let target = args.target.clone().or_else(|| {
        let exe_manifest = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join(PROJECT_FILE)));
        if let Some(p) = exe_manifest
            && p.is_file()
        {
            return Some(p);
        }
        let cwd_manifest = PathBuf::from(PROJECT_FILE);
        cwd_manifest.is_file().then_some(cwd_manifest)
    });

    let Some(path) = target else {
        return Ok((None, xsource::demo(), 0, mounted_maps));
    };

    if path.is_dir()
        || path
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(PROJECT_FILE))
        || path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        let (project, dir) = Project::load(&path)?;
        let wanted = args.level.as_deref().unwrap_or(&project.start_level);
        let idx = project
            .levels
            .iter()
            .position(|l| l.id.eq_ignore_ascii_case(wanted))
            .unwrap_or(0);
        let scene_path = project.level_path(&dir, &project.levels[idx].scene_file)?;
        let scene = Scene::load(&scene_path)?;
        return Ok((Some((project, dir)), scene, idx, mounted_maps));
    }

    let scene = if path.is_file() {
        import::load(&path, &args.mounts)?
    } else {
        let mut fs = import::Content::default();
        for m in &args.mounts {
            fs.mount(m)?;
        }
        import::open(fs, &path.to_string_lossy())?
    };
    Ok((None, scene, 0, mounted_maps))
}

// Load starting pickups, templates and pose buffers before the very first
// frame, including when the player starts paused. Keep the source immutable.
fn prepare(
    scene: &mut Scene,
    settings: &GameSettings,
    transfer: Option<&xsource::sim::Transition>,
) -> Simulation {
    let mut sim = Simulation::start_with_settings(scene, settings);
    if let Some(transfer) = transfer {
        sim.arrive(scene, transfer);
    }
    sim.step(
        scene,
        PlayerInput {
            yaw: sim.yaw,
            pitch: sim.pitch,
            ..Default::default()
        },
        0.,
    );
    sim
}

// A camp has a different world scale and a separate solver. Keep it in
// memory across visits while only one level owns GPU resources or ticks.
struct ParkedWorld {
    roster: Option<actors::Roster>,
    scene: Scene,
    original: Scene,
    sim: Simulation,
    checkpoint: Option<(Scene, Simulation)>,
}
struct PlayerApp {
    shell: player_ui::PlayerUi,
    sandbox: bool,
    parked: Option<Box<ParkedWorld>>,
    roster: Option<actors::Roster>,
    render_state: egui_wgpu::RenderState,
    renderer: Renderer,
    tex_id: egui::TextureId,
    gpu_name: String,

    project: Option<(Project, PathBuf)>,
    mounts: Vec<PathBuf>,
    mounted_maps: Vec<String>,
    map_search: String,
    tab: pause::Tab,
    sensitivity: f32,
    show_controls: bool,
    skip_motion: bool,
    show_subtitles: bool,
    level_idx: usize,
    settings: GameSettings,
    scene: Scene,
    original: Scene,
    checkpoint: Option<(Scene, Simulation)>,
    entry: Option<xsource::sim::Transition>,
    telemetry: bool,
    sim: Simulation,
    audio_out: Option<audio_out::AudioOutput>,
    options: Options,
    stats: Stats,

    paused: bool,
    cursor_locked: bool,
    notice: Option<(String, Instant)>,

    frame_ms: f32,
    fps: f32,
    last_frame: Instant,

    ui_capture: Option<PathBuf>,
    fixed_capture: bool,
    check_sandbox: bool,
    frame_count: u32,
    probe: Option<frame_probe::FrameProbe>,
    probe_shots: u32,
    shots_fired: u32,
    peak_particles: usize,
    vsync: bool,
    capture_sent: bool,
    capture_done: Arc<AtomicBool>,
    capture_error: Arc<Mutex<Option<String>>>,
}

impl PlayerApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        project: Option<(Project, PathBuf)>,
        mut scene: Scene,
        level_idx: usize,
        mounted_maps: Vec<String>,
        args: &Args,
        ngx: bool,
    ) -> std::result::Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        // Assemble the immutable field fixtures before appending any variable
        // Workshop entities. This keeps their IDs stable across gear changes.
        let panel = if args.barricade && !args.weir {
            Some(xsource::sim::structures::place_barricade(&mut scene).map_err(|e| e.to_string())?)
        } else {
            None
        };
        let mut roster = args
            .actors
            .as_deref()
            .map(|root| {
                actors::Roster::open(
                    root,
                    &args.mounts,
                    args.workshop.as_deref(),
                    args.definitions.as_deref(),
                )
            })
            .transpose()?;
        if let Some(r) = &mut roster
            && args.terrain.enabled
        {
            scene = r.start_field(scene, args.actor.as_deref(), args.ambush)?;
            r.opened = args.start_paused;
        } else if let (Some(r), Some(path)) = (&mut roster, &args.actor) {
            scene = r.select_path(path)?;
        }
        if (args.main_menu || args.console)
            && let Some(r) = &mut roster
        {
            r.opened = false;
        }
        cc.egui_ctx.set_visuals(glass::visuals());

        let render_state = cc
            .wgpu_render_state
            .clone()
            .ok_or("Требуется wgpu backend для Xsource Player")?;
        let info = render_state.adapter.get_info();
        let gpu_name = info.name.clone();
        let mut renderer = Renderer::with_adapter(
            &render_state.device,
            &render_state.queue,
            &render_state.adapter,
            ngx,
        );

        let mut settings = project
            .as_ref()
            .map(|(p, _)| p.settings)
            .unwrap_or_default();
        let beach =
            xsource::coast::is_beach(&scene) || xsource::wild::Config::from_scene(&scene).is_some();
        if args.motion.lab.is_some() {
            // The player looks at the chest from eye level, unlike the lower studio camera.
            settings.fov = 49.;
        } else if project.is_none() && beach {
            settings.fov = scene.camera.fov;
        }
        scene.camera.fov = settings.fov;
        let rt_avail = renderer.capabilities().ray_tracing;
        let rtx_on = args.rtx
            && rt_avail
            && !xsource::coast::is_beach(&scene)
            && (!beach
                || scene
                    .entities
                    .iter()
                    .any(|e| e.mesh.is_some() && e.property("xsource_first_person").is_none()));
        let upscale = args.upscale.unwrap_or(if rtx_on || beach {
            UpscaleMode::TaauNative
        } else {
            UpscaleMode::Off
        });
        let mut options = Options {
            normal_maps: args.normal_maps,
            view: if args.show_normals {
                xsource_renderer::View::Normal
            } else {
                xsource_renderer::View::Lit
            },
            shadows: settings.shadows,
            ao: settings.ao,
            aa: settings.aa,
            exposure: settings.exposure,
            rtx_shadows: rtx_on,
            rtx_reflections: rtx_on,
            rtx_gi: rtx_on,
            rtx_relight: rtx_on && args.rtx_relight,
            path_tracing: rtx_on && args.path_tracing,
            upscale,
            ..Default::default()
        };
        if args.ui_capture.is_none() && !args.defaults {
            video::profile::apply_local(&mut options);
            if let Some(mode) = args.upscale {
                options.upscale = mode;
            }
            options.normal_maps &= args.normal_maps;
            if args.rtx {
                options.rtx_shadows = rtx_on;
                options.rtx_gi = rtx_on;
                options.rtx_reflections = rtx_on;
                options.rtx_relight = rtx_on && args.rtx_relight;
                options.path_tracing = rtx_on && args.path_tracing;
            }
        }
        for &(id, value) in &args.controls {
            options.adjust(id, value);
        }

        let original = scene.clone();
        let mut sim = prepare(&mut scene, &settings, None);
        sim.physical_animation = !args.clips;
        if let Some(game) = args.game {
            sim.beach_game(&scene, game, false);
        }
        if let Some(coast) = sim.coast.as_mut() {
            coast.take = args.take;
            if args.surge {
                coast.water.trigger_surge();
            }
        }
        if let Some(kind) = args.range {
            sim.ordnance.selected = Some(kind);
            sim.pitch = 10.5;
            if let Some(target) = panel {
                use xsource::sim::{ballistics::Payload, units::to_hammer};
                let mut cam = sim.camera(53.);
                let lift = match kind {
                    Payload::Flare => 0.47,
                    Payload::Shell => 0.21,
                    Payload::Tracer => 0.,
                };
                cam.look_at(target + xsource::Vec3::Z * to_hammer(lift));
                sim.pitch = cam.pitch;
                sim.yaw = cam.yaw;
            }
            if args.fire_frame && args.fps_bench.is_none() {
                sim.launch(&mut scene, kind);
            }
        }
        if args.swell {
            let at = xsource::sim::units::to_meters(sim.player_pos).truncate();
            if !sim
                .wilderness
                .as_mut()
                .is_some_and(|w| w.offshore_swell(at))
            {
                return Err("Для дальней волны нужен прибой и море в 112 м к западу. Попробуйте --forest --start surf --seed 731 --span 4096".into());
            }
        }
        if args.surge
            && let Some(w) = &mut sim.wilderness
        {
            w.surge();
        }
        if args.skip_intro && sim.in_cutscene_camera() {
            sim.skip_cinematic(&mut scene);
        }
        if args.weir {
            let volume = sim.build_weir().map_err(|e| e.to_string())?;
            sim.field_tools = true;
            eprintln!("Насыпь • перенесено {volume:.3} м³ грунта");
            if args.check_weir {
                sim.player_pos =
                    xsource::sim::units::to_hammer(xsource::Vec3::new(1005., 0., 170.));
            }
        }
        if args.earthwork {
            if sim.wilderness.is_none() {
                return Err("Для опыта с грунтом нужен --forest".into());
            }
            let stop = (args.capture_time.unwrap_or(4.).clamp(0., 20.) * 60.).round() as usize;
            let yaw = sim.yaw;
            for k in 0..=stop {
                let dig = (4..42).contains(&k);
                let dump = (48..128).contains(&k);
                sim.step(
                    &mut scene,
                    PlayerInput {
                        pitch: 51.,
                        yaw: yaw
                            + if dig {
                                14.
                            } else if dump {
                                -14.
                            } else {
                                0.
                            },
                        coast: xsource::sim::CoastInput {
                            dig,
                            dump,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    xsource::sim::FIXED_STEP,
                );
            }
            if let Some(w) = &sim.wilderness
                && let Some(s) = w.shore.as_ref()
            {
                eprintln!(
                    "Грунт • участков выемки {} • нависающих слоёв {} • запас {:.4} кг • невязка объёма {:.8} м³",
                    s.ground.exposed().count(),
                    s.ground.ledges().count(),
                    w.earth.mass_kg(),
                    s.ground.volume_error()
                );
            }
        } else if let Some(t) = args.capture_time {
            if args.motion.lab.is_some() {
                args.motion.seek(&mut scene, &mut sim, t)?;
            } else {
                sim.seek_preview(&mut scene, t);
                if args.check_weir {
                    sim.river_bank().map_err(|e| e.to_string())?;
                }
            }
        }
        if args.aim && args.capture_time.is_some() {
            for _ in 0..14 {
                sim.step(
                    &mut scene,
                    PlayerInput {
                        aim: true,
                        pitch: sim.pitch,
                        yaw: sim.yaw,
                        ..Default::default()
                    },
                    xsource::sim::FIXED_STEP,
                );
            }
        }
        if args.range.is_some() && args.fire_frame && args.fps_bench.is_none() {
            if args.barricade {
                let parts = &sim.structures;
                eprintln!(
                    "Щит • свободно {} из {} • от удара тел {} • горит {} • входов в воду {}",
                    parts.released,
                    parts.total(),
                    parts.collision_breaks,
                    parts.burning().count(),
                    parts.water_entries
                );
            }
            let o = &sim.ordnance;
            eprintln!(
                "Полигон • контактов {} • взрывов {} • путь {:.3} м • выемка {:.6} м³ • остаток {:.8} м³ • очагов {} • частиц {}",
                o.impacts,
                o.detonations,
                o.last_distance,
                o.excavated_m3,
                o.escaped_m3,
                o.fires.len(),
                o.particles.len()
            );
        }
        if args.fire_frame && args.range.is_none() {
            let cmd = xsource::sim::PlayerInput {
                primary_action: true,
                aim: args.aim,
                pitch: sim.pitch,
                yaw: sim.yaw,
                ..Default::default()
            };
            sim.step(&mut scene, cmd, xsource::sim::FIXED_STEP);
        }
        if args.third_person {
            sim.set_third_person(&mut scene, true);
        }
        renderer.resize_scaled([800, 600], options.upscale);
        if args.rtx || args.ambush {
            eprintln!(
                "Клипы NPC {} • прицел {:.2} • пути {}",
                sim.clip_count(),
                sim.aim_fraction,
                options.path_tracing
            );
            eprintln!(
                "Гибридная трассировка мешей {} • адаптер {} • противников {} • звуков {} • очереди {:?} • ОЗ {}",
                rtx_on,
                gpu_name,
                sim.combat.guards.len(),
                scene.audio_clips.len(),
                sim.combat
                    .guards
                    .values()
                    .map(|g| (g.intent, g.shots))
                    .collect::<Vec<_>>(),
                sim.health
            );
        }
        renderer.upload(&scene)?;
        let tex_id = render_state.renderer.write().register_native_texture(
            &render_state.device,
            renderer.view(),
            wgpu::FilterMode::Linear,
        );

        let audio_out = args.ui_capture.is_none().then(audio_out::AudioOutput::new);

        let mut cursor_locked = false;
        if args.ui_capture.is_none() && !args.start_paused && args.fps_bench.is_none() {
            cc.egui_ctx
                .send_viewport_cmd(ViewportCommand::CursorGrab(egui::CursorGrab::Locked));
            cc.egui_ctx
                .send_viewport_cmd(ViewportCommand::CursorVisible(false));
            cursor_locked = true;
        }

        let title = project
            .as_ref()
            .map(|(p, _)| format!("{} — {}", p.name, scene.name))
            .unwrap_or_else(|| format!("Xsource Player — {}", scene.name));
        cc.egui_ctx.send_viewport_cmd(ViewportCommand::Title(title));

        Ok(Self {
            shell: {
                let mut ui = player_ui::PlayerUi::new(roster.as_ref(), args.console);
                ui.hide_hud = args.no_hud;
                ui
            },
            sandbox: args.sandbox,
            parked: None,
            roster,
            render_state,
            renderer,
            tex_id,
            gpu_name,
            project,
            mounts: args.mounts.clone(),
            mounted_maps,
            map_search: String::new(),
            tab: pause::Tab::Home,
            sensitivity: 0.16,
            show_controls: false,
            skip_motion: true,
            show_subtitles: true,
            level_idx,
            settings,
            original,
            checkpoint: None,
            entry: None,
            telemetry: args.telemetry,
            scene,
            sim,
            audio_out,
            options,
            stats: Stats::default(),
            paused: args.start_paused,
            cursor_locked,
            notice: None,
            frame_ms: 0.0,
            fps: 0.0,
            last_frame: Instant::now(),

            ui_capture: args.ui_capture.clone(),
            fixed_capture: args.capture_time.is_some(),
            check_sandbox: args.check_sandbox,
            frame_count: 0,
            probe: args.fps_bench.map(frame_probe::FrameProbe::new),
            probe_shots: args.shots.unwrap_or(u32::from(args.fire_frame)),
            shots_fired: 0,
            peak_particles: 0,
            vsync: !args.uncapped,
            capture_sent: false,
            capture_done: Arc::new(AtomicBool::new(false)),
            capture_error: Arc::new(Mutex::new(None)),
        })
    }

    fn set_paused(&mut self, ctx: &egui::Context, paused: bool) {
        if self.paused != paused {
            self.shell.cue(if paused { 1 } else { 2 });
        }
        self.shell.hover = None;
        self.shell.menu_index = 0;
        self.paused = paused;
        self.skip_motion = true;
        self.tab = pause::Tab::Home;
        self.last_frame = Instant::now();
        if self.ui_capture.is_some() || self.probe.is_some() {
            return;
        }
        if paused && self.cursor_locked {
            ctx.send_viewport_cmd(ViewportCommand::CursorGrab(egui::CursorGrab::None));
            ctx.send_viewport_cmd(ViewportCommand::CursorVisible(true));
            self.cursor_locked = false;
        } else if !paused && !self.cursor_locked {
            ctx.send_viewport_cmd(ViewportCommand::CursorGrab(egui::CursorGrab::Locked));
            ctx.send_viewport_cmd(ViewportCommand::CursorVisible(false));
            self.cursor_locked = true;
        }
    }

    fn switch_camp(&mut self, ctx: &egui::Context) {
        let next = self.parked.get_or_insert_with(|| {
            let mut scene = xsource::coast::camp();
            scene.camera.fov = self.settings.fov;
            let original = scene.clone();
            let sim = prepare(&mut scene, &self.settings, None);
            Box::new(ParkedWorld {
                scene,
                original,
                sim,
                checkpoint: None,
                roster: None,
            })
        });
        if let Err(err) = self.renderer.upload(&next.scene) {
            self.notice = Some((format!("Ошибка перехода — {err:#}"), Instant::now()));
            return;
        }
        next.sim.audio.master_volume = self.sim.audio.master_volume;
        next.sim.camera_motion = self.sim.camera_motion;
        next.sim.physical_animation = self.sim.physical_animation;
        std::mem::swap(&mut self.scene, &mut next.scene);
        std::mem::swap(&mut self.original, &mut next.original);
        std::mem::swap(&mut self.sim, &mut next.sim);
        std::mem::swap(&mut self.checkpoint, &mut next.checkpoint);
        std::mem::swap(&mut self.roster, &mut next.roster);
        self.last_frame = Instant::now();
        self.skip_motion = true;
        self.notice = Some((
            format!("{}   •   F12 вернуться", self.scene.name),
            self.last_frame,
        ));
        ctx.send_viewport_cmd(ViewportCommand::Title(format!(
            "Xsource — {}",
            self.scene.name
        )));
    }

    fn replace_level(
        &mut self,
        ctx: &egui::Context,
        result: Result<Scene>,
        idx: Option<usize>,
        transfer: Option<xsource::sim::Transition>,
    ) {
        let result = result.and_then(|mut scene| {
            scene.camera.fov = self.settings.fov;
            let original = scene.clone();
            let sim = prepare(&mut scene, &self.settings, transfer.as_ref());
            self.renderer.upload(&scene)?;
            Ok((original, scene, sim))
        });
        let (original, scene, mut sim) = match result {
            Ok(result) => result,
            Err(e) => {
                self.notice = Some((format!("Ошибка загрузки карты — {e:#}"), Instant::now()));
                return;
            }
        };
        sim.audio.master_volume = self.sim.audio.master_volume;
        sim.camera_motion = self.sim.camera_motion;
        if let Some(i) = idx {
            self.level_idx = i;
        }
        let title = if idx.is_some() {
            self.project
                .as_ref()
                .map(|(p, _)| p.name.as_str())
                .unwrap_or("Xsource Player")
        } else {
            "Xsource Player"
        };
        self.original = original;
        self.checkpoint = None;
        self.entry = transfer;
        self.scene = scene;
        let physical_animation = self.sim.physical_animation;
        if self.roster.as_ref().is_some_and(|r| r.field.is_some()) && idx.is_none() {
            sim.inherit_bed(&mut self.sim);
        }
        self.sim = sim;
        self.sim.physical_animation = physical_animation;
        self.notice = Some((format!("Загружено — {}", self.scene.name), Instant::now()));
        ctx.send_viewport_cmd(ViewportCommand::Title(format!(
            "{title} — {}",
            self.scene.name
        )));
        if self.paused {
            self.set_paused(ctx, false);
        }
        self.last_frame = Instant::now();
    }

    fn select_actor(&mut self, ctx: &egui::Context, index: usize) {
        let Some(roster) = &mut self.roster else {
            return;
        };
        let field = roster.field.is_some();
        let old_field = roster.field.as_ref().map(|(_, kit)| kit.clone());
        let third = self.sim.third_person;
        let old_health = self.sim.health;
        let old_inventory = self.sim.inventory.clone();
        let result = if field {
            roster.field_scene(index, &self.sim, &self.scene)
        } else {
            roster.room(index)
        };
        let scene = match result {
            Ok(scene) => scene,
            Err(e) => {
                roster.error = Some(format!("Не удалось открыть модель — {e}"));
                roster.opened = true;
                self.set_paused(ctx, true);
                return;
            }
        };
        self.set_paused(ctx, true);
        self.replace_level(ctx, Ok(scene), None, None);
        let roster = self.roster.as_mut().unwrap();
        if self.paused {
            roster.opened = true;
            roster.error = self.notice.take().map(|(s, _)| s);
            if let (Some((_, kit)), Some(old)) = (&mut roster.field, old_field) {
                *kit = old;
            }
        } else {
            self.skip_motion = true;
            if field {
                self.sim.health = old_health.max(1.);
                if old_field
                    .as_ref()
                    .zip(roster.field.as_ref())
                    .is_some_and(|(old, (_, new))| old.tool == new.tool)
                {
                    self.sim.restore_equipped_inventory(old_inventory);
                }
                self.sim.ordnance.selected = None;
                self.sim.set_third_person(&mut self.scene, third);
            }
            roster.selected = index;
            roster.opened = false;
            roster.error = None;
            self.notice = None;
        }
    }

    fn load_level_index(
        &mut self,
        ctx: &egui::Context,
        idx: usize,
        transfer: Option<xsource::sim::Transition>,
    ) {
        let Some((project, dir)) = self.project.as_ref() else {
            return;
        };
        let Some(entry) = project.levels.get(idx) else {
            return;
        };
        let result = project
            .level_path(dir, &entry.scene_file)
            .and_then(|p| Scene::load(&p));
        self.replace_level(ctx, result, Some(idx), transfer);
    }
    fn load_mounted_map(
        &mut self,
        ctx: &egui::Context,
        asset: &str,
        transfer: Option<xsource::sim::Transition>,
    ) {
        let result = (|| {
            let mut fs = import::Content::default();
            for m in &self.mounts {
                fs.mount(m)?;
            }
            import::open_with_inventory(fs, asset, transfer.as_ref().map(|t| t.inventory()))
        })();
        self.replace_level(ctx, result, None, transfer);
    }
    fn restart_level(&mut self, ctx: &egui::Context) {
        self.replace_level(ctx, Ok(self.original.clone()), None, self.entry.clone());
    }
    fn soil_slot(&mut self, save: bool) -> Result<&'static str> {
        use std::io::{Read, Write};
        let cfg = self
            .sim
            .wilderness
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Грунт доступен в долине"))?
            .world
            .config;
        let path = std::env::current_exe()?.with_file_name(format!(
            "{}-{}-{}-{:x}-{:x}.xsoil",
            cfg.layout.marker(),
            cfg.seed,
            cfg.span,
            cfg.density.to_bits(),
            cfg.relief.to_bits()
        ));
        if save {
            let bytes = self.sim.save_soil()?;
            let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
            let mut out = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&tmp)?;
            let result = (|| -> Result<()> {
                out.write_all(&bytes)?;
                out.sync_all()?;
                drop(out);
                std::fs::rename(&tmp, &path)?;
                Ok(())
            })();
            if result.is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
            result?;
            Ok("Грунт, вода и запас земли сохранены    F10  Загрузить")
        } else {
            let mut data = Vec::new();
            std::fs::File::open(path)?
                .take(134217729)
                .read_to_end(&mut data)?;
            self.sim.load_soil(&data)?;
            Ok("Грунт, вода и запас земли восстановлены")
        }
    }

    fn quick_save(&mut self) {
        if self.sim.health <= 0. {
            return;
        }
        self.checkpoint = Some((self.scene.clone(), self.sim.clone()));
        self.notice = Some((
            "Точка возврата создана до выхода с карты".into(),
            Instant::now(),
        ));
    }
    fn quick_load(&mut self) {
        let Some((s, sim)) = self.checkpoint.as_ref() else {
            self.notice = Some((
                "Сначала создайте точку возврата клавишей F5".into(),
                Instant::now(),
            ));
            return;
        };
        if let Err(e) = self.renderer.upload(s) {
            self.notice = Some((format!("Ошибка восстановления — {e}"), Instant::now()));
            return;
        }
        let volume = self.sim.audio.master_volume;
        self.scene = s.clone();
        self.sim = sim.clone();
        self.sim.audio.master_volume = volume;
        self.notice = Some(("Состояние восстановлено".into(), Instant::now()));
        self.last_frame = Instant::now();
    }

    fn handle_changelevel(&mut self, ctx: &egui::Context) {
        let Some(transfer) = self.sim.take_transition(&self.scene) else {
            return;
        };
        let next_name = &transfer.destination;
        let found = self.project.as_ref().and_then(|(p, _)| {
            p.levels.iter().position(|l| {
                l.id.eq_ignore_ascii_case(next_name)
                    || l.title.eq_ignore_ascii_case(next_name)
                    || l.source_map.as_deref().is_some_and(|m| {
                        Path::new(m)
                            .file_stem()
                            .is_some_and(|s| s.eq_ignore_ascii_case(next_name))
                    })
            })
        });
        if let Some(idx) = found {
            self.load_level_index(ctx, idx, Some(transfer));
        } else if let Some(asset) = named_map(&self.mounted_maps, next_name).cloned() {
            self.load_mounted_map(ctx, &asset, Some(transfer));
        } else {
            self.notice = Some((format!("Карта «{next_name}» не найдена"), Instant::now()));
        }
    }
}

impl eframe::App for PlayerApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_frame);
        if self.probe.is_some() {
            self.peak_particles = self.peak_particles.max(self.sim.ordnance.particles.len());
        }
        if let Some(probe) = &mut self.probe
            && probe.sample(
                self.frame_count,
                elapsed.as_secs_f64(),
                self.sim.frame_stats(),
            )
        {
            if self.probe_shots > 0 {
                eprintln!(
                    "Полигон • выстрелов {}/{} • пик частиц {} • контактов {} • взрывов {} • оторвано {}",
                    self.shots_fired,
                    self.probe_shots,
                    self.peak_particles,
                    self.sim.ordnance.impacts,
                    self.sim.ordnance.detonations,
                    self.sim.structures.released
                );
            }
            probe.report(&self.renderer);
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let dt = if self.fixed_capture {
            0.
        } else {
            elapsed.as_secs_f32().min(0.1)
        };
        self.last_frame = now;
        if dt > 0.0001 {
            let ms = dt * 1000.0;
            self.frame_ms = if self.frame_ms == 0.0 {
                ms
            } else {
                self.frame_ms * 0.9 + ms * 0.1
            };
            self.fps = 1000.0 / self.frame_ms.max(0.01);
        }

        let console_frame = self.probe.is_some() || self.console_keys(&ctx);
        if !console_frame {
            // Draw both worlds through the regular F12 path in the capture probe.
            let visit = self.check_sandbox && matches!(self.frame_count, 1 | 3);
            if self.sandbox && !self.paused && (visit || ctx.input(|i| i.key_pressed(Key::F12))) {
                self.switch_camp(&ctx);
                if visit {
                    assert_eq!(self.sim.coast.is_some(), self.frame_count == 1);
                    assert_eq!(self.sim.wilderness.is_some(), self.frame_count == 3);
                    eprintln!(
                        "F12 • {} • оторвано {} • следов {} • каталог {}",
                        self.scene.name,
                        self.sim.structures.released,
                        self.sim.ordnance.decals.len(),
                        self.roster.is_some()
                    );
                    self.notice = None;
                }
            }
            let opened = self.roster.as_ref().is_some_and(|r| r.opened);
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                if let Some(r) = &mut self.roster {
                    r.opened = false;
                }
                if self.paused && self.tab != pause::Tab::Home && !opened {
                    self.tab = pause::Tab::Home;
                } else {
                    self.set_paused(&ctx, !self.paused);
                }
            } else if let Some(roster) = &mut self.roster
                && (ctx.input(|i| i.key_pressed(Key::F2))
                    || (!self.sim.field_tools
                        && !ctx.egui_wants_keyboard_input()
                        && ctx.input(|i| i.key_pressed(Key::Q))))
            {
                roster.opened = !opened;
                self.set_paused(&ctx, !opened);
            } else if let Some(roster) = &self.roster
                && !self.paused
                && let Some(index) = ctx.input(|i| roster.hotkey(i))
            {
                self.select_actor(&ctx, index);
            }

            if !self.paused && ctx.input(|i| i.key_pressed(Key::F4)) {
                self.sim
                    .set_third_person(&mut self.scene, !self.sim.third_person);
            }
            if ctx.input(|i| i.key_pressed(Key::F1)) {
                self.telemetry = !self.telemetry;
            }
            if ctx.input(|i| i.key_pressed(Key::F11)) {
                let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!full));
            }
            if !self.paused
                && self.ui_capture.is_none()
                && !ctx.input(|i| i.focused)
                && self.frame_count > 5
            {
                self.set_paused(&ctx, true);
            }
            if !opened
                && self.sim.wilderness.is_some()
                && ctx.input(|i| i.key_pressed(Key::F6) || i.key_pressed(Key::F10))
            {
                let save = ctx.input(|i| i.key_pressed(Key::F6));
                let message = match self.soil_slot(save) {
                    Ok(s) => s.to_string(),
                    Err(e) => format!("Грунт — {e}"),
                };
                self.last_frame = Instant::now();
                self.notice = Some((message, Instant::now()));
            }
            if !opened && ctx.input(|i| i.key_pressed(Key::F5)) {
                self.quick_save();
            }
            if !opened && ctx.input(|i| i.key_pressed(Key::F9)) {
                self.quick_load();
            }
        }
        let input = if self.probe.is_some() {
            if self.shots_fired < self.probe_shots
                && self.frame_count >= frame_probe::WARMUP
                && let Some(payload) = self.sim.ordnance.selected
                && self.sim.launch(&mut self.scene, payload)
            {
                self.shots_fired += 1;
            }
            Some(PlayerInput {
                pitch: self.sim.pitch,
                yaw: self.sim.yaw,
                ..Default::default()
            })
        } else if !self.paused && !console_frame {
            if ctx.input(|i| i.key_pressed(Key::O)) {
                self.sim.cycle_optic();
            }
            if (self.sim.health <= 0. && ctx.input(|i| i.key_pressed(Key::Enter)))
                || (ctx.input(|i| i.key_pressed(Key::R))
                    && (self.sim.trial.is_none() || ctx.input(|i| i.modifiers.shift))
                    && xsource::sim::motion::is_lab(&self.scene))
            {
                self.restart_level(&ctx);
            }
            if ctx.input(|i| i.key_pressed(Key::F)) {
                self.options.flashlight = !self.options.flashlight;
            }
            let mut yaw = self.sim.yaw;
            let mut pitch = self.sim.pitch;
            let mut input = PlayerInput::default();
            ctx.input(|i| {
                let delta = i.pointer.motion().unwrap_or(i.pointer.delta());
                if !self.skip_motion && delta.length_sq() > 0.0 && self.ui_capture.is_none() {
                    let base = (self.settings.fov.to_radians() * 0.5).tan();
                    let zoom = (self.sim.camera(self.settings.fov).fov.to_radians() * 0.5).tan();
                    let sensitivity = self.sensitivity * (zoom / base.max(0.1)).clamp(0.05, 1.);
                    yaw -= delta.x * sensitivity;
                    pitch = (pitch + delta.y * sensitivity).clamp(-89.0, 89.0);
                }
                if i.key_down(Key::W) || i.key_down(Key::ArrowUp) {
                    input.forward += 1.0;
                }
                if i.key_down(Key::S) || i.key_down(Key::ArrowDown) {
                    input.forward -= 1.0;
                }
                if i.key_down(Key::D) || i.key_down(Key::ArrowRight) {
                    input.right += 1.0;
                }
                if i.key_down(Key::A) || i.key_down(Key::ArrowLeft) {
                    input.right -= 1.0;
                }
                input.jump = i.key_down(Key::Space);
                input.sprint = i.modifiers.shift;
                input.crouch = i.modifiers.ctrl;
                input.interact = i.key_pressed(Key::E);
                play_hud::read_actions(i, &mut input);
                let secondary = i.pointer.secondary_pressed() || i.pointer.secondary_down();
                if self.sim.can_aim() {
                    input.aim = secondary;
                    input.secondary_action =
                        i.key_down(Key::X) || i.pointer.button_down(egui::PointerButton::Middle);
                } else {
                    input.secondary_action = secondary;
                }
                play_hud::walk_controls(i, &self.scene, &mut self.sim);
                input.toggle_noclip = i.key_pressed(Key::V);
            });
            self.skip_motion = false;
            input.yaw = yaw;
            input.pitch = pitch;
            if ctx.input(|i| i.key_pressed(Key::Enter)) && self.sim.in_cutscene_camera() {
                self.sim.skip_cinematic(&mut self.scene);
                input.yaw = self.sim.yaw;
                input.pitch = self.sim.pitch;
                self.skip_motion = true;
            }
            if self.sim.wilderness.is_some() && !self.sim.piloting() {
                if self.sim.trial.is_some() && ctx.input(|i| i.key_pressed(Key::F8)) {
                    self.sim.ordnance.selected = None;
                    self.sim.field_tools = !self.sim.field_tools;
                }
                if ctx.input(|i| i.key_pressed(Key::F7)) {
                    self.sim.field_tools = false;
                    self.sim.ordnance.selected = if self.sim.ordnance.selected.is_some() {
                        None
                    } else {
                        Some(xsource::sim::ballistics::Payload::Shell)
                    };
                }
                if let Some(mut kind) = self.sim.ordnance.selected {
                    if input.coast.tap {
                        kind = kind.next();
                        self.sim.ordnance.selected = Some(kind);
                    }
                    if input.primary_action {
                        self.sim.yaw = yaw;
                        self.sim.pitch = pitch;
                        self.sim.launch(&mut self.scene, kind);
                    }
                    input.primary_action = false;
                    input.secondary_action = false;
                    input.aim = false;
                    input.coast.grab = false;
                    input.coast.tap = false;
                    input.coast.press = false;
                }
            }
            Some(input)
        } else {
            None
        };
        if let Some(input) = input {
            self.sim.step(&mut self.scene, input, dt);
            if let Some(out) = self.audio_out.as_mut() {
                let cam = self.sim.camera(self.settings.fov);
                out.pump(&mut self.sim, &self.scene, &cam);
            }
            self.handle_changelevel(&ctx);
        }

        egui::CentralPanel::no_frame().show(ui, |ui| {
            let avail = ui.available_size();
            let size = egui::vec2(avail.x.max(64.0), avail.y.max(64.0));
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            let ppp = ctx.pixels_per_point();
            let px_w = (rect.width() * ppp).round().clamp(64.0, 8192.0) as u32;
            let px_h = (rect.height() * ppp).round().clamp(64.0, 8192.0) as u32;
            if self
                .renderer
                .resize_scaled([px_w, px_h], self.options.upscale)
            {
                self.render_state
                    .renderer
                    .write()
                    .update_egui_texture_from_wgpu_texture(
                        &self.render_state.device,
                        self.renderer.view(),
                        wgpu::FilterMode::Linear,
                        self.tex_id,
                    );
            }

            let cam = if self.paused && self.sim.time == 0. && self.sim.in_cutscene_camera() {
                self.scene.camera
            } else if self.fixed_capture {
                self.sim.camera(self.settings.fov)
            } else {
                self.sim.render_camera(self.settings.fov)
            };
            self.options.time = self.sim.time;
            self.options.held = if self.sim.scope_active() {
                None
            } else {
                self.sim.held_view(&cam)
            };
            self.options.secondary = self.sim.secondary_view(&self.scene, self.settings.fov);
            let started = self.probe.as_ref().map(|_| Instant::now());
            self.stats = self.renderer.draw_interpolated(
                &self.scene,
                &cam,
                self.options,
                (!self.fixed_capture
                    || self.sim.coast.is_some()
                    || self.sim.wilderness.is_some()
                    || self.sim.trial.is_some())
                .then_some(&self.sim),
            );

            if let (Some(started), Some(probe)) = (started, &mut self.probe) {
                probe.last_submission_ms = started.elapsed().as_secs_f64() * 1000.;
            }
            let painter = ui.painter_at(rect);
            painter.image(
                self.tex_id,
                rect,
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );

            if self.paused {
                return;
            }
            if self.sim.scope_active()
                && let Some(zoom) = self.sim.optic_zoom()
            {
                player_ui::scope(&painter, rect, zoom);
                return;
            }
            if self.shell.hide_hud {
                return;
            }
            let field_hud = self.sim.wilderness.is_some()
                && self.sim.trial.is_some()
                && !self.sim.field_tools
                && !self.sim.piloting()
                && self.sim.ordnance.selected.is_none();
            if !self.sim.piloting() {
                play_hud::draw_play_hud(
                    &painter,
                    rect,
                    &self.scene,
                    Some(&self.sim),
                    self.paused,
                    if self.sim.motion_states().next().is_some()
                        && xsource::sim::motion::is_lab(&self.scene)
                    {
                        if self.sim.trial.is_some() {
                            "Shift+R — заново      Esc — пауза"
                        } else {
                            "R — заново      Esc — пауза"
                        }
                    } else {
                        "Esc — пауза"
                    },
                    self.show_subtitles,
                );
            }

            if field_hud {
                player_ui::field_hud(&painter, rect, &self.sim);
            }
            if self.sandbox && !field_hud {
                let label = if self.sim.coast.is_some() {
                    "F12    Вернуться в долину"
                } else if self.sim.piloting() {
                    "F2    Сменить коптер     F12    Лагерь"
                } else if self.roster.is_some() {
                    "F2    Спавн     F7    Полигон     F8    Инструменты     F12    Лагерь"
                } else {
                    "F7    Полигон     F12    Лагерь"
                };
                glass::telemetry(&painter, rect.left_bottom() + egui::vec2(16., -33.), label);
            }
            if !field_hud && let Some(roster) = &self.roster {
                roster.hint(
                    &painter,
                    rect,
                    self.sim.motion_states().next().is_some(),
                    self.telemetry,
                    &self.sim,
                );
            }
            // Top-left telemetry badge
            let rtx_tag = if self.options.rtx_enabled() && self.renderer.capabilities().ray_tracing
            {
                "RTX  •  "
            } else {
                ""
            };
            let title = format!(
                "{rtx_tag}{}  •  {:.0} FPS ({:.1} ms)  •  {}  •  {}",
                self.renderer.active_upscale().short_label(),
                self.fps,
                self.frame_ms,
                self.scene.name,
                self.gpu_name
            );
            if self.telemetry {
                glass::telemetry(&painter, rect.left_top() + egui::vec2(12.0, 12.0), &title);
            }

            // Level transition notice
            if let Some((text, when)) = &self.notice {
                if when.elapsed().as_secs_f32() < 3.0 {
                    play_hud::draw_badge_centered(
                        &painter,
                        Pos2::new(rect.center().x, rect.top() + 56.0),
                        text,
                        glass::BORDER,
                    );
                } else {
                    self.notice = None;
                }
            }
        });

        if self.shell.console {
            self.console_panel(&ctx);
        } else if self.paused {
            if let Some(r) = &mut self.roster
                && r.opened
            {
                if let Some(index) = r.menu(ui) {
                    self.select_actor(&ctx, index);
                }
            } else {
                self.pause_menu(ui);
                if let Some(mut surface) = frame.wgpu_surface_config() {
                    let mode = if self.vsync {
                        wgpu::PresentMode::AutoVsync
                    } else {
                        wgpu::PresentMode::AutoNoVsync
                    };
                    if surface.present_mode != mode {
                        surface.present_mode = mode;
                        frame.set_wgpu_surface_config(surface);
                    }
                }
            }
        }

        self.ui_audio(&ctx);
        self.frame_count = self.frame_count.saturating_add(1);
        let capture_wait = if self.check_sandbox
            || self.options.upscale.is_temporal()
            || self.options.rtx_enabled()
        {
            10
        } else {
            4
        };
        if let Some(path) = self.ui_capture.clone() {
            if self.capture_done.load(Ordering::Acquire) {
                if let Some(err) = self.capture_error.lock().unwrap().take() {
                    eprintln!("ui-capture error: {err}");
                }
                ctx.send_viewport_cmd(ViewportCommand::Close);
            } else if self.frame_count >= capture_wait && !self.capture_sent {
                self.capture_sent = true;
                let done = Arc::clone(&self.capture_done);
                let err_slot = Arc::clone(&self.capture_error);
                let ctx_cb = ctx.clone();
                ctx.request_screenshot(move |img: Arc<egui::ColorImage>| {
                    let result = image::save_buffer(
                        &path,
                        img.as_raw(),
                        img.width() as u32,
                        img.height() as u32,
                        image::ColorType::Rgba8,
                    );
                    if let Err(e) = result {
                        *err_slot.lock().unwrap() = Some(e.to_string());
                    }
                    done.store(true, Ordering::Release);
                    ctx_cb.request_repaint();
                });
            }
        }
        if self.paused && self.ui_capture.is_none() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        } else {
            ctx.request_repaint();
        }
    }
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let (project, mut scene, level_idx, mounted_maps) = discover_initial(&args)?;
    if let Some(take) = args.take {
        take.check_scene(&scene).map_err(anyhow::Error::msg)?;
    }
    ensure!(
        (!args.surge && args.sun.is_none() && args.game.is_none())
            || xsource::coast::is_beach(&scene)
            || args.game.is_none() && xsource::wild::Config::from_scene(&scene).is_some(),
        "Для --game нужна сцена берега, --sun и --surge работают и в долине"
    );
    if let Some(angle) = args.sun {
        xsource::coast::daylight(&mut scene, angle);
    }
    let (mut wgpu_options, ngx) = crate::graphics_device::configuration()?;
    if args.uncapped {
        wgpu_options.surface.present_mode = wgpu::PresentMode::AutoNoVsync;
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Xsource Player • Sandbox 1.5")
            .with_inner_size([args.size[0] as f32, args.size[1] as f32])
            .with_min_inner_size([800.0, 600.0]),
        wgpu_options,
        ..Default::default()
    };
    eframe::run_native(
        "Xsource Player",
        options,
        Box::new(move |cc| {
            Ok(Box::new(PlayerApp::new(
                cc,
                project,
                scene,
                level_idx,
                mounted_maps,
                &args,
                ngx,
            )?))
        }),
    )
    .map_err(|e| anyhow::anyhow!("Ошибка запуска Xsource Player: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use xsource::{Entity, Kind, Vec3};

    #[test]
    fn paused_boot_collects_equipment_without_changing_source_or_advancing_time() {
        let mut source = Scene::empty_level();
        let mut item = Entity::new(
            "test",
            Kind::Point,
            source.spawn().unwrap().pos + Vec3::Z * 60.,
        );
        item.properties
            .push(("classname".into(), "weapon_test".into()));
        source.entities.push(item);
        let mut live = source.clone();
        let sim = prepare(&mut live, &GameSettings::default(), None);
        assert!(live.entities.last().unwrap().hidden);
        assert!(!source.entities.last().unwrap().hidden);
        assert_eq!(sim.inventory.active().unwrap().class, "weapon_test");
        assert_eq!(sim.time, 0.);
    }

    #[test]
    fn requests_only_resolve_mounted_entries() {
        let levels = vec![
            "maps/area_1.bsp".to_owned(),
            "maps/custom/area_2.vmf".to_owned(),
        ];
        assert_eq!(named_map(&levels, "AREA_1"), Some(&levels[0]));
        assert_eq!(
            named_map(&levels, "maps\\custom\\area_2.vmf"),
            Some(&levels[1])
        );
        assert_eq!(named_map(&levels, "../area_1"), None);
    }
}

//! Offline level builder. No scripts, import paths or external programs in the level.
use anyhow::{Context, Result, ensure};
use glam::{Vec2, Vec3, vec2, vec3};
use std::{f32::consts::TAU, fs, path::Path, sync::Arc};
use xsource::{
    Entity, Kind, Material, Mesh, Scene, Texture, Vertex,
    project::{GameSettings, LevelEntry, Project},
    sim::units::to_hammer,
};
mod audio;
mod detail;
mod landscape;
mod station;
mod woodland;

const ROAD: u32 = 0;
const STEEL: u32 = 1;
const WALL: u32 = 2;
const BARK: u32 = 3;
const PINE: u32 = 4;
const GRASS: u32 = 5;
const NETTLE: u32 = 6;
const WEED: u32 = 7;
const LITTER: u32 = 8;
const ROCK: u32 = 9;
const GRIT: u32 = 10;
const FIELD: u32 = 11;
const SIGN: u32 = 12;
const BLACK: u32 = 13;
const PAINT: u32 = 14;
const GLASS: u32 = 15;
const WIRE: u32 = 16;
const NEEDLES: u32 = 17;
const SCRUB: u32 = 18;
const MOSS: u32 = 19;
const MUD: u32 = 20;
const GRAVEL: u32 = 21;
const PIN: u32 = 22;

fn surfaces() -> Vec<Material> {
    let mut list = Vec::new();
    for (name, tint, style, rough, metal) in [
        ("asphalt_02", 0xd1c4ba, 41, 0.64, 0.),
        ("rusty_metal_sheet", 0xc3b7ad, 43, 0.65, 0.42),
        ("cracked_concrete_wall", 0xbdbfbd, 42, 0.9, 0.),
        ("pine_bark", 0xb7b2ac, 44, 0.84, 0.),
        ("fir_tree_01_twig", 0xc1bba4, 45, 0.75, 0.44),
        ("grass_medium_01", 0xdec7ae, 46, 0.81, 0.24),
        ("nettle_plant", 0xc6ba83, 46, 0.79, 0.21),
        ("weed_plant_02", 0xdfb57b, 46, 0.85, 0.31),
        ("forest_ground_04", 0xada18d, 40, 0.9, 0.),
        ("rock_surface", 0xb2aba4, 48, 0.91, 0.),
        ("dry_river_pebbles", 0xc0ad9b, 40, 0.88, 0.),
        ("grass_path_3", 0xb8a791, 40, 0.9, 0.),
        ("sign", 0xd3cace, 49, 0.55, 0.07),
        ("Графит", 0x171719, 0, 0.88, 0.),
        ("Эмаль", 0x72695e, 0, 0.52, 0.16),
        ("Закопчённое стекло", 0x242829, 0, 0.21, 0.06),
        ("Колючая проволока", 0x51483e, 0, 0.58, 0.6),
        ("pine_tree_01_twig", 0xe4ddca, 45, 0.72, 0.32),
        ("shrub_03", 0xced0ad, 46, 0.71, 0.31),
        ("moss_01", 0xe0d4b8, 46, 0.82, 0.42),
        ("mud_forest", 0xdac6af, 47, 0.76, 0.),
        ("Каменная крошка", 0x635c51, 0, 0.86, 0.),
        ("Хвоинки", 0x39402a, 0, 0.79, 0.),
    ] {
        let mut m = Material::new(name, tint);
        if style != 0 {
            m.name = format!("@hd/{name}");
        }
        m.style = style;
        m.roughness = rough;
        m.metal = metal;
        if style == 45 || style == 46 {
            m.alpha_test = true;
            m.detail.alpha_reference = Some(if style == 45 { 0.147 } else { 0.39 });
        }
        list.push(m);
    }
    list
}

struct Rand(u32);
impl Rand {
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16777216.
    }
    fn between(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
    fn pick(&mut self, n: usize) -> usize {
        (self.unit() * n as f32) as usize
    }
}

#[derive(Default)]
struct Model(Mesh);
impl Model {
    fn vert(&mut self, p: Vec3, n: Vec3, uv: Vec2, mat: u32) {
        let mut vertex = Vertex::new(to_hammer(p), n, uv, mat);
        if matches!(mat, GRASS | NETTLE | WEED | SCRUB) {
            vertex.lm.y = -1. - p.z.clamp(0., 1.).powi(2);
            vertex.lm.x = -2.;
        }
        self.0.vertex(vertex);
    }
    fn face(&mut self, points: [Vec3; 4], uv: [Vec2; 4], mat: u32) {
        let [a, b, c, _] = points;
        let n = (b - a).cross(c - a).normalize_or_zero();
        if n == Vec3::ZERO {
            return;
        }
        let j = self.0.vertices.len() as u32;
        for (p, t) in points.into_iter().zip(uv) {
            self.vert(p, n, t, mat);
        }
        self.0.indices.extend([j, j + 1, j + 2, j, j + 2, j + 3]);
    }
    fn rect(&mut self, c: Vec3, u: Vec3, v: Vec3, mat: u32) {
        let uv = vec2(u.length(), v.length()) / if mat == WALL { 3.6 } else { 1.6 };
        let off = vec2(c.x * 0.387 + c.y * 0.7, -c.z * 0.43);
        self.face(
            [c, c + u, c + u + v, c + v],
            [Vec2::Y, Vec2::ONE, Vec2::X, Vec2::ZERO].map(|p| off + p * uv),
            mat,
        );
    }
    fn block(&mut self, p: Vec3, size: Vec3, mat: u32) {
        let corner = p - size * 0.5;
        let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|d| size * d);
        for (u, v, w) in [(x, y, z), (y, z, x), (z, x, y)] {
            self.rect(corner, v, u, mat);
            self.rect(corner + w, u, v, mat);
        }
    }
    fn pole(&mut self, a: Vec3, b: Vec3, r: f32, end: f32, mat: u32, sides: usize) {
        let d = b - a;
        if d.length_squared() < 1e-10 {
            return;
        }
        let (u, v) = d.normalize().any_orthonormal_pair();
        let base = self.0.vertices.len() as u32;
        let density = if mat == BARK { 1.7 } else { 0.95 };
        for j in 0..=sides {
            let t = j as f32 / sides as f32;
            let (s, c) = (t * TAU).sin_cos();
            let n = c * u + s * v;
            let x = t * (r * TAU / density).ceil();
            self.vert(a + n * r, n, vec2(x, 0.), mat);
            self.vert(b + n * end, n, vec2(x, -d.length() / density), mat);
            if j < sides {
                let i = base + 2 * j as u32;
                self.0.indices.extend([i, i + 2, i + 3, i, i + 3, i + 1]);
            }
        }
    }
    fn bar(&mut self, a: Vec3, b: Vec3, r: f32, mat: u32) {
        self.pole(a, b, r, r, mat, 6);
    }
    fn register(self, s: &mut Scene) -> usize {
        let id = s.meshes.len();
        s.meshes.push(Arc::new(self.0));
        id
    }
    fn add(self, s: &mut Scene, name: &str, solid: bool) {
        let id = self.register(s);
        instance(s, id, name, Vec3::ZERO, 0., 1., solid);
    }
}

fn instance(s: &mut Scene, id: usize, name: &str, p: Vec3, yaw: f32, scale: f32, solid: bool) {
    let mut e = Entity::new(name, Kind::World, to_hammer(p));
    e.mesh = Some(id);
    e.angles.y = yaw;
    e.solid = solid;
    e.scale = Vec3::splat(scale);
    s.entities.push(e);
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if matches!(args.len(), 2 | 3) && args[0] == "--check" {
        return walk(Path::new(&args[1]), args.get(2).map(Path::new));
    }
    ensure!(
        args.len() == 3,
        "polygon: <каталог проекта> <материалы> <лес>"
    );
    let root = Path::new(&args[0]);
    let levels = root.join("levels");
    fs::create_dir_all(&levels)?;
    let mut s = Scene::new("Полигон • Пост 17");
    s.materials = surfaces();
    s.sun = vec3(0.65, -0.28, 0.64).normalize();
    s.sunlight = 0.47;
    s.haze = 0.000039;
    s.environment.skybox = Some(landscape::clouds(Path::new(&args[1]))?);
    s.environment.fog = Some(xsource::Fog {
        color: vec3(0.425, 0.433, 0.45),
        start: to_hammer(4.),
        end: to_hammer(760.),
        density: 0.91,
    });
    landscape::valley(&mut s);
    station::gate(&mut s);
    station::post(&mut s);
    audio::ambience(&mut s);
    woodland::forest(&mut s, Path::new(&args[2]))?;
    let spawn = landscape::site(0., 0.) + Vec3::Z * 0.025;
    s.camera = xsource::Camera {
        pos: to_hammer(spawn) + Vec3::Z * 64.,
        yaw: 0.,
        pitch: 5.2,
        fov: 52.,
    };
    let mut start = Entity::new("У ворот", Kind::Spawn, to_hammer(spawn));
    start.angles.x = s.camera.pitch;
    s.entities.push(start);
    let tris = s
        .entities
        .iter()
        .filter_map(|e| e.mesh)
        .map(|id| s.meshes[id].indices.len() / 3)
        .sum::<usize>();
    eprintln!(
        "{} объектов, {} мешей, {tris} треугольников",
        s.entities.len(),
        s.meshes.len()
    );
    s.save(&levels.join("sector.xscene"))?;
    Project {
        name: "Полигон • Пост 17".into(),
        slug: "polygon".into(),
        version: 1,
        start_level: "sector".into(),
        source_game: None,
        levels: vec![LevelEntry {
            id: "sector".into(),
            title: s.name.clone(),
            scene_file: "levels/sector.xscene".into(),
            source_map: None,
            next_levels: vec![],
            entities: s.entities.len(),
            triangles: tris,
        }],
        settings: GameSettings {
            fov: 52.,
            walk_speed: 72.,
            sprint_speed: 168.,
            exposure: 0.98,
            ..Default::default()
        },
    }
    .save(root)?;
    Ok(())
}

// Exercise the serialized project with the same capsule and speed as Player.
fn walk(root: &Path, views: Option<&Path>) -> Result<()> {
    use xsource::sim::{FIXED_STEP, PlayerInput, Simulation, units::to_meters};
    let (project, dir) = Project::load(root)?;
    let mut scene = Scene::load(&project.level_path(&dir, &project.levels[0].scene_file)?)?;
    for (i, m) in scene.meshes.iter().enumerate() {
        ensure!(
            !m.indices.is_empty()
                && m.indices.len().is_multiple_of(3)
                && m.indices.iter().all(|&j| (j as usize) < m.vertices.len()),
            "Неверные грани меша {i}"
        );
        ensure!(
            m.vertices.iter().all(|v| v.pos.is_finite()
                && v.normal.is_finite()
                && v.normal.length_squared() > 0.01
                && v.uv.is_finite()
                && (v.material as usize) < scene.materials.len()),
            "Ошибка координат или материала меша {i}"
        );
    }
    for e in &scene.entities {
        if let Some(value) = e.property("xsource_lod") {
            ensure!(
                value.split_ascii_whitespace().count() == 3
                    && value
                        .split_ascii_whitespace()
                        .all(|v| (v == "-" && !e.solid)
                            || v.parse::<usize>().is_ok_and(|j| j < scene.meshes.len())),
                "Неверные уровни детализации {}",
                e.name
            );
        }
    }
    let mut sim = Simulation::start_with_settings(&scene, &project.settings);
    let mut last = 0;
    let mut footsteps = [false; 4];
    let mut near_gate = false;
    for (index, target) in [
        vec2(4., -0.8),
        vec2(15., -1.6),
        vec2(29., -5.),
        vec2(42., -6.2),
        vec2(44.37, 3.07),
        vec2(47.63, 5.39),
        vec2(43.55, 2.49),
        vec2(43., -7.),
        vec2(68., -10.),
        vec2(105., -17.),
        vec2(147., -23.),
        vec2(197., -31.),
        vec2(242., -41.),
    ]
    .into_iter()
    .enumerate()
    {
        let mut done = false;
        for _ in 0..1100 {
            let p = to_meters(sim.player_pos);
            let delta = target - p.truncate();
            if index == 0
                && !near_gate
                && p.x >= 1.55
                && let Some(dir) = views
            {
                save_view(&scene, dir, "gate-close", sim.player_pos, 47., 13.)?;
                near_gate = true;
            }
            if delta.length() < 0.20 {
                eprintln!("Точка {index} · {p:.2} м · шаг {last}");
                if let Some(dir) = views {
                    let view = match index {
                        2 => Some((29., -1.)),
                        5 => Some((-145., 1.)),
                        8 => Some((-142., -26.)),
                        11 => Some((-9., 7.)),
                        12 => Some((-8., 16.)),
                        _ => None,
                    };
                    if let Some((yaw, pitch)) = view {
                        save_view(&scene, dir, &index.to_string(), sim.player_pos, yaw, pitch)?;
                    }
                }
                done = true;
                break;
            }
            let cmd = PlayerInput {
                yaw: delta.to_angle().to_degrees(),
                forward: 1.,
                sprint: delta.length() > 3.,
                ..Default::default()
            };
            sim.step(&mut scene, cmd, FIXED_STEP);
            last += 1;
            for voice in &sim.audio.voices {
                ensure!(
                    scene.audio_clips.contains_key(&voice.clip_key),
                    "Отсутствует клип {}",
                    voice.clip_key
                );
                for (i, seen) in footsteps.iter_mut().enumerate() {
                    if voice.clip_key == format!("sound/player/footsteps/walk{}.wav", i + 1) {
                        *seen = true;
                    }
                }
            }
            ensure!(
                !sim.noclip && sim.health > 0. && p.is_finite(),
                "Ошибка на маршруте"
            );
        }
        ensure!(
            done,
            "Не достигнута точка {index}, игрок в {:.3} м",
            to_meters(sim.player_pos)
        );
    }
    ensure!(
        footsteps.into_iter().all(|v| v),
        "Не прозвучали все варианты шага"
    );
    ensure!(
        sim.audio.voices.iter().filter(|v| v.looping).count() == 2,
        "Не запущены ветер и створка"
    );
    let mut mix = vec![0i16; 4800];
    sim.audio.mix_stereo_i16(
        &scene.audio_clips,
        sim.player_pos,
        -Vec3::Y,
        24000,
        &mut mix,
    );
    ensure!(mix.iter().any(|&v| v != 0), "Пустой звуковой буфер");
    eprintln!(
        "Голоса за время прохода · {} · все четыре варианта шага и два зацикленных источника",
        sim.audio.played_count
    );
    Ok(())
}

fn save_view(
    scene: &Scene,
    dir: &Path,
    name: &str,
    feet: Vec3,
    yaw: f32,
    pitch: f32,
) -> Result<()> {
    let mut copy = scene.clone();
    // Camera probes share the original bank in the capture harness.
    copy.surface_bank = None;
    let spawn = copy
        .entities
        .iter_mut()
        .find(|e| e.kind == Kind::Spawn)
        .context("Нет старта")?;
    spawn.angles = vec3(pitch, yaw, 0.);
    spawn.pos = feet + Vec3::Z;
    copy.camera.pos = spawn.pos + Vec3::Z * 64.;
    copy.camera.yaw = yaw;
    copy.camera.pitch = pitch;
    fs::create_dir_all(dir)?;
    copy.save(&dir.join(format!("view{name}.xscene")))?;
    Ok(())
}

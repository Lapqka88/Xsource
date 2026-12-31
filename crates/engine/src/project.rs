//! Project manifest, Source 1 mod import/recompilation pipeline and standalone export.
use crate::{
    Entity, Kind, Material, Scene, Vec3,
    import::{self, Content, GameInfoSummary},
    sim,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const PROJECT_VERSION: u32 = 1;
pub const PROJECT_FILE: &str = "xproject.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub name: String,
    pub slug: String,
    pub start_level: String,
    pub source_game: Option<SourceImportInfo>,
    pub levels: Vec<LevelEntry>,
    pub settings: GameSettings,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceImportInfo {
    pub game_title: String,
    pub imported_maps: usize,
    pub imported_models: usize,
    pub imported_materials: usize,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LevelEntry {
    pub id: String,
    pub title: String,
    pub scene_file: String,
    pub source_map: Option<String>,
    pub next_levels: Vec<String>,
    pub entities: usize,
    pub triangles: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct GameSettings {
    pub fov: f32,
    pub gravity: f32,
    pub walk_speed: f32,
    pub sprint_speed: f32,
    pub jump_speed: f32,
    pub shadows: bool,
    pub ao: bool,
    pub aa: bool,
    pub exposure: f32,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            fov: 65.0,
            gravity: sim::GRAVITY,
            walk_speed: sim::WALK_SPEED,
            sprint_speed: sim::SPRINT_SPEED,
            jump_speed: sim::JUMP_SPEED,
            shadows: true,
            ao: true,
            aa: true,
            exposure: 1.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProjectTemplate {
    Empty,
    Dock07,
    TestChamber,
}

impl ProjectTemplate {
    pub const ALL: [(Self, &'static str); 3] = [
        (Self::Dock07, "Док 07 (демо-сцена)"),
        (Self::TestChamber, "Тестовая камера"),
        (Self::Empty, "Пустой уровень"),
    ];
}

#[derive(Clone, Debug)]
pub struct ExportReport {
    pub output_dir: PathBuf,
    pub executable: Option<PathBuf>,
    pub levels_packed: usize,
    pub total_bytes: u64,
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut prev_sep = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if (ch == '_' || ch == '-' || ch.is_whitespace() || ch == '/')
            && !prev_sep
            && !out.is_empty()
        {
            out.push('_');
            prev_sep = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "xsource_game".into()
    } else {
        out
    }
}

pub fn safe_relative_path(dir: &Path, rel: &str) -> Result<PathBuf> {
    let cleaned =
        import::clean(rel).with_context(|| format!("Небезопасный относительный путь: {rel}"))?;
    Ok(dir.join(cleaned))
}

pub fn extract_changelevels(scene: &Scene) -> Vec<String> {
    let mut set = BTreeSet::new();
    for e in &scene.entities {
        if e.property("classname")
            .is_some_and(|c| c.eq_ignore_ascii_case("trigger_changelevel"))
            && let Some(map) = e.property("map").map(str::trim).filter(|s| !s.is_empty())
        {
            set.insert(map.to_owned());
        }
    }
    set.into_iter().collect()
}

fn sanitize_note(note: &str, source_dir: Option<&Path>) -> String {
    let mut s = note.to_owned();
    if let Some(dir) = source_dir {
        let raw = dir.to_string_lossy();
        if !raw.is_empty() {
            s = s.replace(raw.as_ref(), "<source>");
        }
        let fwd = raw.replace('\\', "/");
        if !fwd.is_empty() {
            s = s.replace(&fwd, "<source>");
        }
    }
    // Strip accidental Windows drive-letter paths or Unix home/temp paths.
    let bytes = s.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return s.rsplit(['\\', '/']).next().unwrap_or("asset").to_owned();
    }
    s
}

fn unique_level_id(base: &str, used: &mut BTreeSet<String>) -> String {
    let clean = slugify(base);
    if used.insert(clean.clone()) {
        return clean;
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{clean}_{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

fn test_chamber_scene() -> Scene {
    let mut s = Scene::new("Тестовая камера");
    let mut concrete = Material::new("Бетон", 0xa8aba8);
    concrete.style = 1;
    concrete.roughness = 0.88;
    let mut brick = Material::new("Стена", 0x9aa0a6);
    brick.style = 9;
    brick.roughness = 0.90;
    let mut metal = Material::new("Металл", 0x62707c);
    metal.style = 2;
    metal.metal = 0.45;
    metal.roughness = 0.42;
    s.materials = vec![concrete, brick, metal];

    s.entities.push(Entity::block(
        "Пол",
        Vec3::new(0.0, 0.0, -16.0),
        Vec3::new(1024.0, 768.0, 32.0),
        0,
    ));
    s.entities.push(Entity::block(
        "Стена запад",
        Vec3::new(-528.0, 0.0, 160.0),
        Vec3::new(32.0, 800.0, 320.0),
        1,
    ));
    s.entities.push(Entity::block(
        "Стена восток",
        Vec3::new(528.0, 0.0, 160.0),
        Vec3::new(32.0, 800.0, 320.0),
        1,
    ));
    s.entities.push(Entity::block(
        "Стена юг",
        Vec3::new(0.0, -400.0, 160.0),
        Vec3::new(1024.0, 32.0, 320.0),
        1,
    ));
    s.entities.push(Entity::block(
        "Стена север",
        Vec3::new(0.0, 400.0, 160.0),
        Vec3::new(1024.0, 32.0, 320.0),
        1,
    ));
    s.entities.push(Entity::block(
        "Перегородка лево",
        Vec3::new(96.0, 228.0, 96.0),
        Vec3::new(32.0, 312.0, 192.0),
        1,
    ));
    s.entities.push(Entity::block(
        "Перегородка право",
        Vec3::new(96.0, -228.0, 96.0),
        Vec3::new(32.0, 312.0, 192.0),
        1,
    ));
    s.entities.push(Entity::block(
        "Перемычка",
        Vec3::new(96.0, 0.0, 168.0),
        Vec3::new(32.0, 144.0, 48.0),
        2,
    ));
    s.entities.push(Entity::block(
        "Ящик А",
        Vec3::new(-80.0, -224.0, 40.0),
        Vec3::new(96.0, 96.0, 80.0),
        2,
    ));
    s.entities.push(Entity::block(
        "Ящик Б",
        Vec3::new(-140.0, 170.0, 48.0),
        Vec3::new(80.0, 80.0, 96.0),
        2,
    ));

    for i in 0..4 {
        let h = 12.0 * (i + 1) as f32;
        s.entities.push(Entity::block(
            format!("Ступень {}", i + 1),
            Vec3::new(320.0, 140.0 + i as f32 * 28.0, h * 0.5),
            Vec3::new(160.0, 28.0, h),
            0,
        ));
    }

    let mut door = Entity::block(
        "gate_A",
        Vec3::new(96.0, 0.0, 72.0),
        Vec3::new(16.0, 144.0, 144.0),
        2,
    );
    door.kind = Kind::Door;
    door.travel = Vec3::Z * 142.0;
    door.power = 116.0;
    door.properties.push(("targetname".into(), "gate_A".into()));
    s.entities.push(door);

    let mut spawn = Entity::new(
        "info_player_start",
        Kind::Spawn,
        Vec3::new(-368.0, 0.0, 1.0),
    );
    spawn.angles = Vec3::ZERO;
    s.entities.push(spawn);

    let mut light = Entity::new("Лампа", Kind::Light, Vec3::new(10.0, 0.0, 148.0));
    light.tint = Vec3::new(1.0, 0.62, 0.28);
    light.power = 320.0;
    s.entities.push(light);

    s.camera.pos = Vec3::new(-368.0, 0.0, 65.0);
    s.camera.yaw = 0.0;
    s.camera.pitch = 0.0;
    s.notes.push("Шаблон «Тестовая камера»".into());
    s
}

impl Project {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version == PROJECT_VERSION,
            "Неподдерживаемая версия проекта: {}",
            self.version
        );
        ensure!(!self.name.trim().is_empty(), "Пустое название проекта");
        ensure!(
            !self.slug.trim().is_empty()
                && self
                    .slug
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-'),
            "Некорректный идентификатор проекта: {}",
            self.slug
        );
        ensure!(!self.levels.is_empty(), "В проекте нет ни одного уровня");
        for lvl in &self.levels {
            ensure!(!lvl.id.trim().is_empty(), "Пустой id уровня");
            let cleaned = import::clean(&lvl.scene_file)
                .with_context(|| format!("Некорректный путь сцены: {}", lvl.scene_file))?;
            ensure!(
                cleaned.ends_with(".xscene"),
                "Уровень должен быть .xscene: {}",
                lvl.scene_file
            );
        }
        ensure!(
            import::clean(&self.start_level).is_some()
                || self.levels.iter().any(|l| l.id == self.start_level),
            "Некорректный start_level: {}",
            self.start_level
        );
        let gs = &self.settings;
        ensure!(
            gs.fov.is_finite()
                && (30.0..=120.0).contains(&gs.fov)
                && gs.gravity.is_finite()
                && gs.gravity > 0.0
                && gs.walk_speed.is_finite()
                && gs.walk_speed > 0.0
                && gs.sprint_speed.is_finite()
                && gs.sprint_speed > 0.0
                && gs.jump_speed.is_finite()
                && gs.jump_speed > 0.0
                && gs.exposure.is_finite()
                && gs.exposure > 0.0,
            "Некорректные параметры игры в xproject.json"
        );
        Ok(())
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        self.validate()?;
        fs::create_dir_all(dir)?;
        let target = dir.join(PROJECT_FILE);
        let tmp = dir.join("xproject.json.tmp");
        let bytes = serde_json::to_vec_pretty(self)?;
        let write = || -> Result<()> {
            let mut file = fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(&tmp)?;
            file.write_all(&bytes)?;
            file.flush()?;
            file.sync_all()?;
            Ok(())
        };
        if let Err(e) = write() {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        fs::rename(&tmp, &target).context("Не удалось сохранить xproject.json")
    }

    pub fn load(path: &Path) -> Result<(Self, PathBuf)> {
        let (manifest_path, dir) = if path.is_dir() {
            (path.join(PROJECT_FILE), path.to_owned())
        } else {
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .to_owned();
            (path.to_owned(), parent)
        };
        let bytes = fs::read(&manifest_path)
            .with_context(|| format!("Не найден файл проекта: {}", manifest_path.display()))?;
        let project: Self = serde_json::from_slice(&bytes)
            .with_context(|| format!("Ошибка чтения {}", manifest_path.display()))?;
        project.validate()?;
        Ok((project, dir))
    }

    pub fn level_path(&self, dir: &Path, scene_file: &str) -> Result<PathBuf> {
        safe_relative_path(dir, scene_file)
    }

    pub fn create_new(dir: &Path, name: &str, template: ProjectTemplate) -> Result<Self> {
        let trimmed = name.trim();
        let display_name = if trimmed.is_empty() {
            "Новый проект"
        } else {
            trimmed
        };
        let slug = slugify(display_name);
        let levels_dir = dir.join("levels");
        fs::create_dir_all(&levels_dir)?;

        let scene = match template {
            ProjectTemplate::Empty => Scene::empty_level(),
            ProjectTemplate::Dock07 => crate::demo(),
            ProjectTemplate::TestChamber => test_chamber_scene(),
        };
        let level_id = "main".to_owned();
        let scene_file = format!("levels/{level_id}.xscene");
        scene.save(&dir.join(&scene_file))?;

        let project = Self {
            version: PROJECT_VERSION,
            name: display_name.to_owned(),
            slug,
            start_level: level_id.clone(),
            source_game: None,
            levels: vec![LevelEntry {
                id: level_id,
                title: scene.name.clone(),
                scene_file,
                source_map: None,
                next_levels: extract_changelevels(&scene),
                entities: scene.entities.len(),
                triangles: scene.triangles(),
            }],
            settings: GameSettings::default(),
        };
        project.save(dir)?;
        Ok(project)
    }

    pub fn inspect_source_dir(
        source_dir: &Path,
        extra_mounts: &[PathBuf],
    ) -> Result<GameInfoSummary> {
        let mut fs = Content::default();
        let canonical = source_dir
            .canonicalize()
            .with_context(|| format!("Каталог не найден: {}", source_dir.display()))?;
        fs.mount(&canonical)?;
        for m in extra_mounts {
            if let Err(e) = fs.mount(m) {
                fs.warnings.push(format!("{}: {e}", m.display()));
            }
        }
        Ok(fs.summary(&canonical))
    }

    pub fn import_source_mod(
        source_dir: &Path,
        extra_mounts: &[PathBuf],
        out_dir: &Path,
        selected_maps: Option<&[String]>,
        max_maps: Option<usize>,
    ) -> Result<Self> {
        let canonical_src = source_dir
            .canonicalize()
            .with_context(|| format!("Каталог не найден: {}", source_dir.display()))?;
        let summary = Self::inspect_source_dir(&canonical_src, extra_mounts)?;
        let mut maps_to_import: Vec<String> = match selected_maps {
            Some(list) => list
                .iter()
                .filter(|m| summary.maps.iter().any(|s| s.eq_ignore_ascii_case(m)))
                .cloned()
                .collect(),
            None => summary.maps.clone(),
        };
        if let Some(limit) = max_maps {
            maps_to_import.truncate(limit);
        }
        ensure!(
            !maps_to_import.is_empty(),
            "В выбранном каталоге нет карт BSP/VMF для импорта"
        );

        fs::create_dir_all(out_dir.join("levels"))?;
        let mut used_ids = BTreeSet::new();
        let mut levels = Vec::new();
        let mut notes: Vec<String> = summary
            .warnings
            .iter()
            .take(20)
            .map(|w| sanitize_note(w, Some(&canonical_src)))
            .collect();

        for map_key in &maps_to_import {
            let mut content = Content::default();
            if let Err(e) = content.mount(&canonical_src) {
                notes.push(format!(
                    "{map_key}: {}",
                    sanitize_note(&e.to_string(), Some(&canonical_src))
                ));
                continue;
            }
            for m in extra_mounts {
                let _ = content.mount(m);
            }
            match import::open(content, map_key) {
                Ok(scene) => {
                    let stem = map_key
                        .rsplit('/')
                        .next()
                        .unwrap_or(map_key)
                        .trim_end_matches(".bsp")
                        .trim_end_matches(".vmf");
                    let id = unique_level_id(stem, &mut used_ids);
                    let scene_file = format!("levels/{id}.xscene");
                    let dst = safe_relative_path(out_dir, &scene_file)?;
                    scene.save(&dst)?;
                    levels.push(LevelEntry {
                        id,
                        title: stem.to_owned(),
                        scene_file,
                        source_map: Some(map_key.clone()),
                        next_levels: extract_changelevels(&scene),
                        entities: scene.entities.len(),
                        triangles: scene.triangles(),
                    });
                }
                Err(e) => {
                    notes.push(format!(
                        "Пропущена карта {map_key}: {}",
                        sanitize_note(&e.to_string(), Some(&canonical_src))
                    ));
                }
            }
        }

        ensure!(
            !levels.is_empty(),
            "Не удалось импортировать ни одну карту:\n{}",
            notes.join("\n")
        );

        let project = Self {
            version: PROJECT_VERSION,
            name: summary.title.clone(),
            slug: slugify(&summary.title),
            start_level: levels[0].id.clone(),
            source_game: Some(SourceImportInfo {
                game_title: summary.title,
                imported_maps: levels.len(),
                imported_models: summary.models,
                imported_materials: summary.materials,
                notes,
            }),
            levels,
            settings: GameSettings::default(),
        };
        project.save(out_dir)?;
        Ok(project)
    }

    pub fn add_level(&mut self, dir: &Path, title: &str, scene: &Scene) -> Result<LevelEntry> {
        let mut used: BTreeSet<String> = self.levels.iter().map(|l| l.id.clone()).collect();
        let id = unique_level_id(title, &mut used);
        let scene_file = format!("levels/{id}.xscene");
        let dst = safe_relative_path(dir, &scene_file)?;
        fs::create_dir_all(dir.join("levels"))?;
        scene.save(&dst)?;
        let entry = LevelEntry {
            id,
            title: title.trim().to_owned(),
            scene_file,
            source_map: None,
            next_levels: extract_changelevels(scene),
            entities: scene.entities.len(),
            triangles: scene.triangles(),
        };
        self.levels.push(entry.clone());
        self.save(dir)?;
        Ok(entry)
    }

    pub fn export_standalone(
        &self,
        project_dir: &Path,
        dist_dir: &Path,
        player_binary: Option<&Path>,
    ) -> Result<ExportReport> {
        self.validate()?;
        fs::create_dir_all(dist_dir.join("levels"))?;
        let mut total_bytes = 0u64;
        for lvl in &self.levels {
            let src = self.level_path(project_dir, &lvl.scene_file)?;
            let scene = Scene::load(&src)
                .with_context(|| format!("Ошибка чтения уровня {}", lvl.scene_file))?;
            let dst = safe_relative_path(dist_dir, &lvl.scene_file)?;
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent)?;
            }
            scene.save(&dst)?;
            total_bytes += fs::metadata(&dst)?.len();
            if let Some(bank) = &scene.surface_bank {
                let mut copied = BTreeSet::new();
                for m in &scene.materials {
                    if let Some(id) = m.surface_id()
                        && copied.insert(id)
                    {
                        total_bytes += fs::metadata(m.surface_file(bank)?)?.len();
                    }
                }
            }
        }

        let mut clean_project = self.clone();
        if let Some(info) = &mut clean_project.source_game {
            info.notes = info.notes.iter().map(|n| sanitize_note(n, None)).collect();
        }
        clean_project.save(dist_dir)?;
        total_bytes += fs::metadata(dist_dir.join(PROJECT_FILE))?.len();

        let mut executable = None;
        if let Some(bin) = player_binary
            && bin.is_file()
        {
            let target_name = format!("{}{}", self.slug, std::env::consts::EXE_SUFFIX);
            let dst_bin = dist_dir.join(target_name);
            fs::copy(bin, &dst_bin)
                .with_context(|| format!("Не удалось скопировать {}", bin.display()))?;
            total_bytes += fs::metadata(&dst_bin)?.len();
            executable = Some(dst_bin);
        }

        Ok(ExportReport {
            output_dir: dist_dir.to_owned(),
            executable,
            levels_packed: self.levels.len(),
            total_bytes,
        })
    }
}

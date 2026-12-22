//! Rich Entity & Brush Creation Palette and categorized Source 1 presets.
use crate::{
    builder_tools::{build_arch_mesh, build_stairs_mesh, build_wedge_mesh, compute_spawn_position},
    editor::StudioApp,
    theme,
};
use eframe::egui::{self, Color32, RichText, ScrollArea, Stroke, Ui};
use std::sync::Arc;
use xsource::{Entity, Kind, Scene, Vec3};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PaletteCategory {
    #[default]
    All,
    Architecture,
    PlayerLight,
    Mechanisms,
    TriggersLogic,
    PropsEffectsAudio,
    CharactersItems,
}

impl PaletteCategory {
    pub const ALL: [(Self, &'static str); 7] = [
        (Self::All, "Все"),
        (Self::Architecture, "Архитектура"),
        (Self::PlayerLight, "Игрок / Свет"),
        (Self::Mechanisms, "Механизмы"),
        (Self::TriggersLogic, "Триггеры / Логика"),
        (Self::PropsEffectsAudio, "Пропы / Звук"),
        (Self::CharactersItems, "Персонажи"),
    ];

    pub const MENU_GROUPS: [(Self, &'static str); 6] = [
        (Self::Architecture, "Архитектура (примитивы)"),
        (Self::PlayerLight, "Игрок и свет"),
        (Self::Mechanisms, "Движение и механизмы"),
        (Self::TriggersLogic, "Триггеры и логика"),
        (Self::PropsEffectsAudio, "Пропы, эффекты и звук"),
        (Self::CharactersItems, "Персонажи и предметы"),
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PresetId {
    // Architecture primitives
    Cube,
    Cylinder,
    Platform,
    Wall,
    Stairs,
    Wedge,
    Arch,
    // Player / Light
    InfoPlayerStart,
    Light,
    LightSpot,
    LightEnvironment,
    PointViewcontrol,
    // Movement / Mechanisms
    FuncDoor,
    FuncDoorRotating,
    FuncButton,
    FuncTracktrain,
    PathTrack,
    FuncRotating,
    FuncBrush,
    FuncBreakable,
    FuncUseableladder,
    // Triggers / Logic
    TriggerOnce,
    TriggerMultiple,
    TriggerChangelevel,
    TriggerTeleport,
    TriggerPush,
    LogicAuto,
    LogicRelay,
    LogicTimer,
    LogicBranch,
    LogicCase,
    MathCounter,
    // Props / Effects / Sound
    PropPhysics,
    PropDynamic,
    AmbientGeneric,
    EnvSoundscape,
    EnvFade,
    EnvShake,
    GameText,
    LogicChoreographedScene,
    ScriptedSequence,
    // Characters / Items
    NpcCitizen,
    NpcMetropolice,
    NpcGman,
    NpcAlyx,
    NpcBarney,
    NpcKleiner,
    InfoNode,
    PathCorner,
    ItemSuit,
    WeaponCrowbar,
}

#[derive(Clone, Copy)]
pub struct PresetSpec {
    pub id: PresetId,
    pub category: PaletteCategory,
    pub title: &'static str,
    pub classname: &'static str,
    pub kind: Kind,
}

pub const ALL_PRESETS: &[PresetSpec] = &[
    // Architecture
    PresetSpec {
        id: PresetId::Cube,
        category: PaletteCategory::Architecture,
        title: "Куб / Браш",
        classname: "func_detail",
        kind: Kind::Brush,
    },
    PresetSpec {
        id: PresetId::Cylinder,
        category: PaletteCategory::Architecture,
        title: "Цилиндр / Колонна",
        classname: "func_detail",
        kind: Kind::Brush,
    },
    PresetSpec {
        id: PresetId::Platform,
        category: PaletteCategory::Architecture,
        title: "Платформа / Пол",
        classname: "func_detail",
        kind: Kind::Brush,
    },
    PresetSpec {
        id: PresetId::Wall,
        category: PaletteCategory::Architecture,
        title: "Стена",
        classname: "func_detail",
        kind: Kind::Brush,
    },
    PresetSpec {
        id: PresetId::Stairs,
        category: PaletteCategory::Architecture,
        title: "Лестница (ступени)",
        classname: "func_detail",
        kind: Kind::Brush,
    },
    PresetSpec {
        id: PresetId::Wedge,
        category: PaletteCategory::Architecture,
        title: "Рампа / Клин",
        classname: "func_detail",
        kind: Kind::Brush,
    },
    PresetSpec {
        id: PresetId::Arch,
        category: PaletteCategory::Architecture,
        title: "Арка / Проём",
        classname: "func_detail",
        kind: Kind::Brush,
    },
    // Player / Light
    PresetSpec {
        id: PresetId::InfoPlayerStart,
        category: PaletteCategory::PlayerLight,
        title: "Старт игрока",
        classname: "info_player_start",
        kind: Kind::Spawn,
    },
    PresetSpec {
        id: PresetId::Light,
        category: PaletteCategory::PlayerLight,
        title: "Точечный свет",
        classname: "light",
        kind: Kind::Light,
    },
    PresetSpec {
        id: PresetId::LightSpot,
        category: PaletteCategory::PlayerLight,
        title: "Прожектор",
        classname: "light_spot",
        kind: Kind::Light,
    },
    PresetSpec {
        id: PresetId::LightEnvironment,
        category: PaletteCategory::PlayerLight,
        title: "Солнечный свет",
        classname: "light_environment",
        kind: Kind::Light,
    },
    PresetSpec {
        id: PresetId::PointViewcontrol,
        category: PaletteCategory::PlayerLight,
        title: "Камера кат-сцены",
        classname: "point_viewcontrol",
        kind: Kind::Point,
    },
    // Movement / Mechanisms
    PresetSpec {
        id: PresetId::FuncDoor,
        category: PaletteCategory::Mechanisms,
        title: "Раздвижная дверь",
        classname: "func_door",
        kind: Kind::Door,
    },
    PresetSpec {
        id: PresetId::FuncDoorRotating,
        category: PaletteCategory::Mechanisms,
        title: "Поворотная дверь",
        classname: "func_door_rotating",
        kind: Kind::Door,
    },
    PresetSpec {
        id: PresetId::FuncButton,
        category: PaletteCategory::Mechanisms,
        title: "Кнопка",
        classname: "func_button",
        kind: Kind::Brush,
    },
    PresetSpec {
        id: PresetId::FuncTracktrain,
        category: PaletteCategory::Mechanisms,
        title: "Поезд / Платформа",
        classname: "func_tracktrain",
        kind: Kind::Brush,
    },
    PresetSpec {
        id: PresetId::PathTrack,
        category: PaletteCategory::Mechanisms,
        title: "Узел пути (track)",
        classname: "path_track",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::FuncRotating,
        category: PaletteCategory::Mechanisms,
        title: "Вращающийся блок",
        classname: "func_rotating",
        kind: Kind::Brush,
    },
    PresetSpec {
        id: PresetId::FuncBrush,
        category: PaletteCategory::Mechanisms,
        title: "Динамический браш",
        classname: "func_brush",
        kind: Kind::Brush,
    },
    PresetSpec {
        id: PresetId::FuncBreakable,
        category: PaletteCategory::Mechanisms,
        title: "Разрушаемый блок",
        classname: "func_breakable",
        kind: Kind::Brush,
    },
    PresetSpec {
        id: PresetId::FuncUseableladder,
        category: PaletteCategory::Mechanisms,
        title: "Приставная лестница",
        classname: "func_useableladder",
        kind: Kind::Trigger,
    },
    // Triggers / Logic
    PresetSpec {
        id: PresetId::TriggerOnce,
        category: PaletteCategory::TriggersLogic,
        title: "Триггер (1 раз)",
        classname: "trigger_once",
        kind: Kind::Trigger,
    },
    PresetSpec {
        id: PresetId::TriggerMultiple,
        category: PaletteCategory::TriggersLogic,
        title: "Триггер (повтор)",
        classname: "trigger_multiple",
        kind: Kind::Trigger,
    },
    PresetSpec {
        id: PresetId::TriggerChangelevel,
        category: PaletteCategory::TriggersLogic,
        title: "Переход на карту",
        classname: "trigger_changelevel",
        kind: Kind::Trigger,
    },
    PresetSpec {
        id: PresetId::TriggerTeleport,
        category: PaletteCategory::TriggersLogic,
        title: "Телепорт",
        classname: "trigger_teleport",
        kind: Kind::Trigger,
    },
    PresetSpec {
        id: PresetId::TriggerPush,
        category: PaletteCategory::TriggersLogic,
        title: "Толкатель (push)",
        classname: "trigger_push",
        kind: Kind::Trigger,
    },
    PresetSpec {
        id: PresetId::LogicAuto,
        category: PaletteCategory::TriggersLogic,
        title: "Автостарт уровня",
        classname: "logic_auto",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::LogicRelay,
        category: PaletteCategory::TriggersLogic,
        title: "Логическое реле",
        classname: "logic_relay",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::LogicTimer,
        category: PaletteCategory::TriggersLogic,
        title: "Таймер",
        classname: "logic_timer",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::LogicBranch,
        category: PaletteCategory::TriggersLogic,
        title: "Условие (branch)",
        classname: "logic_branch",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::LogicCase,
        category: PaletteCategory::TriggersLogic,
        title: "Выбор (case)",
        classname: "logic_case",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::MathCounter,
        category: PaletteCategory::TriggersLogic,
        title: "Счётчик (counter)",
        classname: "math_counter",
        kind: Kind::Point,
    },
    // Props / Effects / Audio
    PresetSpec {
        id: PresetId::PropPhysics,
        category: PaletteCategory::PropsEffectsAudio,
        title: "Физический проп",
        classname: "prop_physics",
        kind: Kind::Prop,
    },
    PresetSpec {
        id: PresetId::PropDynamic,
        category: PaletteCategory::PropsEffectsAudio,
        title: "Динамический проп",
        classname: "prop_dynamic",
        kind: Kind::Prop,
    },
    PresetSpec {
        id: PresetId::AmbientGeneric,
        category: PaletteCategory::PropsEffectsAudio,
        title: "Источник звука",
        classname: "ambient_generic",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::EnvSoundscape,
        category: PaletteCategory::PropsEffectsAudio,
        title: "Звуковая зона",
        classname: "env_soundscape",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::EnvFade,
        category: PaletteCategory::PropsEffectsAudio,
        title: "Затемнение экрана",
        classname: "env_fade",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::EnvShake,
        category: PaletteCategory::PropsEffectsAudio,
        title: "Тряска камеры",
        classname: "env_shake",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::GameText,
        category: PaletteCategory::PropsEffectsAudio,
        title: "Текст на экране",
        classname: "game_text",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::LogicChoreographedScene,
        category: PaletteCategory::PropsEffectsAudio,
        title: "Сцена VCD",
        classname: "logic_choreographed_scene",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::ScriptedSequence,
        category: PaletteCategory::PropsEffectsAudio,
        title: "Скрипт-сцена NPC",
        classname: "scripted_sequence",
        kind: Kind::Point,
    },
    // Characters / Items
    PresetSpec {
        id: PresetId::NpcCitizen,
        category: PaletteCategory::CharactersItems,
        title: "Житель Сити 17",
        classname: "npc_citizen",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::NpcMetropolice,
        category: PaletteCategory::CharactersItems,
        title: "Метрокоп",
        classname: "npc_metropolice",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::NpcGman,
        category: PaletteCategory::CharactersItems,
        title: "G-Man",
        classname: "npc_gman",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::NpcAlyx,
        category: PaletteCategory::CharactersItems,
        title: "Аликс Вэнс",
        classname: "npc_alyx",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::NpcBarney,
        category: PaletteCategory::CharactersItems,
        title: "Барни Калхаун",
        classname: "npc_barney",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::NpcKleiner,
        category: PaletteCategory::CharactersItems,
        title: "Доктор Кляйнер",
        classname: "npc_kleiner",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::InfoNode,
        category: PaletteCategory::CharactersItems,
        title: "Узел навигации",
        classname: "info_node",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::PathCorner,
        category: PaletteCategory::CharactersItems,
        title: "Точка маршрута",
        classname: "path_corner",
        kind: Kind::Point,
    },
    PresetSpec {
        id: PresetId::ItemSuit,
        category: PaletteCategory::CharactersItems,
        title: "Костюм HEV",
        classname: "item_suit",
        kind: Kind::Prop,
    },
    PresetSpec {
        id: PresetId::WeaponCrowbar,
        category: PaletteCategory::CharactersItems,
        title: "Монтировка",
        classname: "weapon_crowbar",
        kind: Kind::Prop,
    },
];

pub struct PaletteState {
    pub category: PaletteCategory,
    pub search: String,
    pub stair_steps: u32,
    pub arch_segments: u32,
}

impl Default for PaletteState {
    fn default() -> Self {
        Self {
            category: PaletteCategory::All,
            search: String::new(),
            stair_steps: 8,
            arch_segments: 10,
        }
    }
}

fn unique_targetname(scene: &Scene, prefix: &str) -> String {
    let mut n = 1usize;
    loop {
        let candidate = format!("{prefix}_{n:02}");
        let used = scene.entities.iter().any(|e| {
            e.property("targetname")
                .is_some_and(|t| t.eq_ignore_ascii_case(&candidate))
                || e.name.eq_ignore_ascii_case(&candidate)
        });
        if !used {
            return candidate;
        }
        n += 1;
    }
}

fn props(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

/// Spawns a preset primitive or Source 1 entity into `scene`, returning `(entity_idx, label, added_mesh)`.
pub fn spawn_preset_into_scene(
    scene: &mut Scene,
    preset: PresetId,
    palette: &PaletteState,
    snap_step: Option<f32>,
) -> (usize, String, bool) {
    let mut added_mesh = false;
    let mut e = match preset {
        // ---- Architecture primitives ----
        PresetId::Cube => {
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::block("Куб", pos, Vec3::splat(64.0), 0);
            b.properties = props(&[("classname", "func_detail")]);
            b
        }
        PresetId::Cylinder => {
            let pos = compute_spawn_position(scene, 48.0, false, snap_step);
            let mut b = Entity::block("Цилиндр", pos, Vec3::new(48.0, 48.0, 96.0), 0);
            b.mesh = Some(1);
            b.properties = props(&[("classname", "func_detail")]);
            b
        }
        PresetId::Platform => {
            let pos = compute_spawn_position(scene, 8.0, false, snap_step);
            let mut b = Entity::block("Платформа", pos, Vec3::new(256.0, 256.0, 16.0), 0);
            b.properties = props(&[("classname", "func_detail")]);
            b
        }
        PresetId::Wall => {
            let pos = compute_spawn_position(scene, 64.0, false, snap_step);
            let mut b = Entity::block("Стена", pos, Vec3::new(16.0, 256.0, 128.0), 0);
            b.properties = props(&[("classname", "func_detail")]);
            b
        }
        PresetId::Stairs => {
            let steps = palette.stair_steps.clamp(3, 24);
            let mesh_id = scene.meshes.len();
            scene.meshes.push(Arc::new(build_stairs_mesh(steps)));
            added_mesh = true;
            let pos = compute_spawn_position(scene, 48.0, false, snap_step);
            let mut b = Entity::block(
                format!("Лестница ({steps} ст.)"),
                pos,
                Vec3::new(128.0, 96.0, 96.0),
                0,
            );
            b.mesh = Some(mesh_id);
            b.properties = props(&[("classname", "func_detail")]);
            b
        }
        PresetId::Wedge => {
            let mesh_id = scene.meshes.len();
            scene.meshes.push(Arc::new(build_wedge_mesh()));
            added_mesh = true;
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::block("Рампа / Клин", pos, Vec3::new(128.0, 96.0, 64.0), 0);
            b.mesh = Some(mesh_id);
            b.properties = props(&[("classname", "func_detail")]);
            b
        }
        PresetId::Arch => {
            let segs = palette.arch_segments.clamp(4, 20);
            let mesh_id = scene.meshes.len();
            scene
                .meshes
                .push(Arc::new(build_arch_mesh(segs, 0.56, 0.78)));
            added_mesh = true;
            let pos = compute_spawn_position(scene, 80.0, false, snap_step);
            let mut b = Entity::block("Арка / Проём", pos, Vec3::new(32.0, 160.0, 160.0), 0);
            b.mesh = Some(mesh_id);
            b.properties = props(&[("classname", "func_detail")]);
            b
        }

        // ---- Player / Light ----
        PresetId::InfoPlayerStart => {
            let pos = compute_spawn_position(scene, 0.0, true, snap_step);
            let mut b = Entity::new("Старт игрока", Kind::Spawn, pos);
            b.properties = props(&[("classname", "info_player_start")]);
            b
        }
        PresetId::Light => {
            let tn = unique_targetname(scene, "light");
            let pos = compute_spawn_position(scene, 64.0, false, snap_step);
            let mut b = Entity::new(format!("Свет ({tn})"), Kind::Light, pos);
            b.power = 360.0;
            b.tint = Vec3::new(1.0, 0.95, 0.85);
            b.properties = props(&[
                ("classname", "light"),
                ("targetname", &tn),
                ("_light", "255 242 217 360"),
            ]);
            b
        }
        PresetId::LightSpot => {
            let tn = unique_targetname(scene, "spot");
            let pos = compute_spawn_position(scene, 96.0, false, snap_step);
            let mut b = Entity::new(format!("Прожектор ({tn})"), Kind::Light, pos);
            b.power = 480.0;
            b.angles = Vec3::new(60.0, 0.0, 0.0);
            b.tint = Vec3::new(1.0, 0.92, 0.78);
            b.properties = props(&[
                ("classname", "light_spot"),
                ("targetname", &tn),
                ("_light", "255 235 200 480"),
                ("_cone", "45"),
                ("_inner_cone", "30"),
                ("pitch", "-60"),
            ]);
            b
        }
        PresetId::LightEnvironment => {
            let pos = compute_spawn_position(scene, 128.0, false, snap_step);
            let mut b = Entity::new("Солнечный свет", Kind::Light, pos);
            b.power = 650.0;
            b.angles = Vec3::new(45.0, -35.0, 0.0);
            b.properties = props(&[
                ("classname", "light_environment"),
                ("_light", "255 248 232 650"),
                ("_ambient", "140 165 195 160"),
                ("pitch", "-45"),
            ]);
            b
        }
        PresetId::PointViewcontrol => {
            let tn = unique_targetname(scene, "cam");
            let pos = compute_spawn_position(scene, 48.0, false, snap_step);
            let mut b = Entity::new(format!("Камера ({tn})"), Kind::Point, pos);
            b.angles = Vec3::new(scene.camera.pitch, scene.camera.yaw, 0.0);
            b.properties = props(&[
                ("classname", "point_viewcontrol"),
                ("targetname", &tn),
                ("wait", "6"),
                ("spawnflags", "8"),
            ]);
            b
        }

        // ---- Movement / Mechanisms ----
        PresetId::FuncDoor => {
            let tn = unique_targetname(scene, "door");
            let pos = compute_spawn_position(scene, 64.0, false, snap_step);
            let mut b = Entity::block(
                format!("Дверь ({tn})"),
                pos,
                Vec3::new(16.0, 96.0, 128.0),
                0,
            );
            b.kind = Kind::Door;
            b.travel = Vec3::Z * 120.0;
            b.power = 120.0;
            b.properties = props(&[
                ("classname", "func_door"),
                ("targetname", &tn),
                ("movedir", "-90 0 0"),
                ("speed", "120"),
                ("wait", "4"),
                ("lip", "8"),
            ]);
            b
        }
        PresetId::FuncDoorRotating => {
            let tn = unique_targetname(scene, "rot_door");
            let pos = compute_spawn_position(scene, 64.0, false, snap_step);
            let mut b = Entity::block(
                format!("Поворотная дверь ({tn})"),
                pos,
                Vec3::new(12.0, 72.0, 112.0),
                0,
            );
            b.kind = Kind::Door;
            b.power = 110.0;
            b.properties = props(&[
                ("classname", "func_door_rotating"),
                ("targetname", &tn),
                ("distance", "90"),
                ("speed", "110"),
                ("wait", "4"),
                ("spawnflags", "256"),
            ]);
            b
        }
        PresetId::FuncButton => {
            let tn = unique_targetname(scene, "btn");
            let pos = compute_spawn_position(scene, 24.0, false, snap_step);
            let mut b = Entity::block(format!("Кнопка ({tn})"), pos, Vec3::new(8.0, 24.0, 24.0), 0);
            b.tint = Vec3::new(0.95, 0.55, 0.25);
            b.properties = props(&[
                ("classname", "func_button"),
                ("targetname", &tn),
                ("wait", "2"),
                ("speed", "40"),
                ("spawnflags", "1025"),
            ]);
            b
        }
        PresetId::FuncTracktrain => {
            let tn = unique_targetname(scene, "train");
            let pos = compute_spawn_position(scene, 16.0, false, snap_step);
            let mut b = Entity::block(
                format!("Поезд ({tn})"),
                pos,
                Vec3::new(192.0, 96.0, 32.0),
                0,
            );
            b.properties = props(&[
                ("classname", "func_tracktrain"),
                ("targetname", &tn),
                ("target", "track_01"),
                ("startspeed", "120"),
                ("speed", "220"),
                ("height", "4"),
            ]);
            b
        }
        PresetId::PathTrack => {
            let tn = unique_targetname(scene, "track");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::new(format!("Путь ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "path_track"),
                ("targetname", &tn),
                ("target", ""),
                ("speed", "0"),
            ]);
            b
        }
        PresetId::FuncRotating => {
            let tn = unique_targetname(scene, "rotator");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::block(
                format!("Вращающийся ({tn})"),
                pos,
                Vec3::new(96.0, 24.0, 24.0),
                0,
            );
            b.properties = props(&[
                ("classname", "func_rotating"),
                ("targetname", &tn),
                ("maxspeed", "90"),
                ("spawnflags", "1"),
            ]);
            b
        }
        PresetId::FuncBrush => {
            let tn = unique_targetname(scene, "brush");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::block(format!("Браш ({tn})"), pos, Vec3::splat(64.0), 0);
            b.properties = props(&[
                ("classname", "func_brush"),
                ("targetname", &tn),
                ("Solidity", "0"),
                ("StartDisabled", "0"),
            ]);
            b
        }
        PresetId::FuncBreakable => {
            let tn = unique_targetname(scene, "breakable");
            let pos = compute_spawn_position(scene, 24.0, false, snap_step);
            let mut b = Entity::block(format!("Разрушаемый ({tn})"), pos, Vec3::splat(48.0), 0);
            b.tint = Vec3::new(0.82, 0.72, 0.56);
            b.properties = props(&[
                ("classname", "func_breakable"),
                ("targetname", &tn),
                ("health", "25"),
                ("material", "1"),
            ]);
            b
        }
        PresetId::FuncUseableladder => {
            let tn = unique_targetname(scene, "ladder");
            let pos = compute_spawn_position(scene, 96.0, false, snap_step);
            let mut b = Entity::block(
                format!("Лестница-подъём ({tn})"),
                pos,
                Vec3::new(16.0, 36.0, 192.0),
                0,
            );
            b.kind = Kind::Trigger;
            b.solid = false;
            b.hidden = true;
            b.properties = props(&[
                ("classname", "func_useableladder"),
                ("targetname", &tn),
                ("StartDisabled", "0"),
            ]);
            b
        }

        // ---- Triggers / Logic ----
        PresetId::TriggerOnce => {
            let tn = unique_targetname(scene, "trig_once");
            let pos = compute_spawn_position(scene, 48.0, false, snap_step);
            let mut b = Entity::block(format!("Триггер 1x ({tn})"), pos, Vec3::splat(96.0), 0);
            b.kind = Kind::Trigger;
            b.solid = false;
            b.hidden = true;
            b.properties = props(&[
                ("classname", "trigger_once"),
                ("targetname", &tn),
                ("StartDisabled", "0"),
                ("spawnflags", "1"),
            ]);
            b
        }
        PresetId::TriggerMultiple => {
            let tn = unique_targetname(scene, "trig_mult");
            let pos = compute_spawn_position(scene, 48.0, false, snap_step);
            let mut b = Entity::block(format!("Триггер ({tn})"), pos, Vec3::splat(96.0), 0);
            b.kind = Kind::Trigger;
            b.solid = false;
            b.hidden = true;
            b.properties = props(&[
                ("classname", "trigger_multiple"),
                ("targetname", &tn),
                ("wait", "1"),
                ("StartDisabled", "0"),
                ("spawnflags", "1"),
            ]);
            b
        }
        PresetId::TriggerChangelevel => {
            let tn = unique_targetname(scene, "changelevel");
            let pos = compute_spawn_position(scene, 64.0, false, snap_step);
            let mut b = Entity::block(
                format!("Переход ({tn})"),
                pos,
                Vec3::new(96.0, 128.0, 128.0),
                0,
            );
            b.kind = Kind::Trigger;
            b.solid = false;
            b.hidden = true;
            b.properties = props(&[
                ("classname", "trigger_changelevel"),
                ("targetname", &tn),
                ("map", "d1_trainstation_02"),
                ("landmark", "lm_transition"),
            ]);
            b
        }
        PresetId::TriggerTeleport => {
            let tn = unique_targetname(scene, "teleport");
            let pos = compute_spawn_position(scene, 48.0, false, snap_step);
            let mut b = Entity::block(format!("Телепорт ({tn})"), pos, Vec3::splat(96.0), 0);
            b.kind = Kind::Trigger;
            b.solid = false;
            b.hidden = true;
            b.properties = props(&[
                ("classname", "trigger_teleport"),
                ("targetname", &tn),
                ("target", "tp_dest_01"),
                ("spawnflags", "1"),
            ]);
            b
        }
        PresetId::TriggerPush => {
            let tn = unique_targetname(scene, "push");
            let pos = compute_spawn_position(scene, 48.0, false, snap_step);
            let mut b = Entity::block(format!("Толкатель ({tn})"), pos, Vec3::splat(96.0), 0);
            b.kind = Kind::Trigger;
            b.solid = false;
            b.hidden = true;
            b.properties = props(&[
                ("classname", "trigger_push"),
                ("targetname", &tn),
                ("pushdir", "0 0 0"),
                ("speed", "260"),
                ("spawnflags", "1"),
            ]);
            b
        }
        PresetId::LogicAuto => {
            let tn = unique_targetname(scene, "auto");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::new(format!("Автостарт ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "logic_auto"),
                ("targetname", &tn),
                ("spawnflags", "1"),
            ]);
            b
        }
        PresetId::LogicRelay => {
            let tn = unique_targetname(scene, "relay");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::new(format!("Реле ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "logic_relay"),
                ("targetname", &tn),
                ("StartDisabled", "0"),
            ]);
            b
        }
        PresetId::LogicTimer => {
            let tn = unique_targetname(scene, "timer");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::new(format!("Таймер ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "logic_timer"),
                ("targetname", &tn),
                ("RefireTime", "2"),
                ("StartDisabled", "0"),
            ]);
            b
        }
        PresetId::LogicBranch => {
            let tn = unique_targetname(scene, "branch");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::new(format!("Условие ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "logic_branch"),
                ("targetname", &tn),
                ("InitialValue", "0"),
            ]);
            b
        }
        PresetId::LogicCase => {
            let tn = unique_targetname(scene, "case");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::new(format!("Выбор ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "logic_case"),
                ("targetname", &tn),
                ("Case01", "1"),
                ("Case02", "2"),
            ]);
            b
        }
        PresetId::MathCounter => {
            let tn = unique_targetname(scene, "counter");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::new(format!("Счётчик ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "math_counter"),
                ("targetname", &tn),
                ("startvalue", "0"),
                ("min", "0"),
                ("max", "10"),
            ]);
            b
        }

        // ---- Props / Effects / Sound ----
        PresetId::PropPhysics => {
            let tn = unique_targetname(scene, "phys_prop");
            let pos = compute_spawn_position(scene, 18.0, false, snap_step);
            let mut b = Entity::block(format!("Физ. проп ({tn})"), pos, Vec3::splat(36.0), 0);
            b.kind = Kind::Prop;
            b.tint = Vec3::new(0.65, 0.85, 0.82);
            b.properties = props(&[
                ("classname", "prop_physics"),
                ("targetname", &tn),
                ("model", "models/props_c17/oildrum001.mdl"),
                ("massScale", "1"),
            ]);
            b
        }
        PresetId::PropDynamic => {
            let tn = unique_targetname(scene, "dyn_prop");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::block(
                format!("Дин. проп ({tn})"),
                pos,
                Vec3::new(32.0, 64.0, 64.0),
                0,
            );
            b.kind = Kind::Prop;
            b.tint = Vec3::new(0.55, 0.78, 0.92);
            b.properties = props(&[
                ("classname", "prop_dynamic"),
                ("targetname", &tn),
                ("model", "models/props_combine/combine_door01.mdl"),
                ("solid", "6"),
            ]);
            b
        }
        PresetId::AmbientGeneric => {
            let tn = unique_targetname(scene, "sound");
            let pos = compute_spawn_position(scene, 48.0, false, snap_step);
            let mut b = Entity::new(format!("Звук ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "ambient_generic"),
                ("targetname", &tn),
                ("message", "ambient/atmosphere/city_rumble_loop1.wav"),
                ("health", "10"),
                ("radius", "1250"),
                ("spawnflags", "16"),
            ]);
            b
        }
        PresetId::EnvSoundscape => {
            let tn = unique_targetname(scene, "soundscape");
            let pos = compute_spawn_position(scene, 48.0, false, snap_step);
            let mut b = Entity::new(format!("Звуковая зона ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "env_soundscape"),
                ("targetname", &tn),
                ("soundscape", "d1_trainstation.Plaza"),
                ("radius", "512"),
            ]);
            b
        }
        PresetId::EnvFade => {
            let tn = unique_targetname(scene, "fade");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::new(format!("Затемнение ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "env_fade"),
                ("targetname", &tn),
                ("rendercolor", "0 0 0"),
                ("renderamt", "255"),
                ("duration", "2"),
                ("holdtime", "1"),
            ]);
            b
        }
        PresetId::EnvShake => {
            let tn = unique_targetname(scene, "shake");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::new(format!("Тряска ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "env_shake"),
                ("targetname", &tn),
                ("amplitude", "6"),
                ("radius", "512"),
                ("duration", "2"),
                ("frequency", "40"),
            ]);
            b
        }
        PresetId::GameText => {
            let tn = unique_targetname(scene, "text");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::new(format!("Текст HUD ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "game_text"),
                ("targetname", &tn),
                ("message", "Добро пожаловать в Сити 17"),
                ("color", "255 210 120"),
                ("holdtime", "4"),
                ("x", "-1"),
                ("y", "0.25"),
            ]);
            b
        }
        PresetId::LogicChoreographedScene => {
            let tn = unique_targetname(scene, "vcd");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::new(format!("Сцена VCD ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "logic_choreographed_scene"),
                ("targetname", &tn),
                ("SceneFile", "scenes/trainstation/gman_intro.vcd"),
            ]);
            b
        }
        PresetId::ScriptedSequence => {
            let tn = unique_targetname(scene, "script_seq");
            let pos = compute_spawn_position(scene, 0.0, true, snap_step);
            let mut b = Entity::new(format!("Скрипт NPC ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "scripted_sequence"),
                ("targetname", &tn),
                ("m_iszEntity", "npc_01"),
                ("m_iszPlay", "idle01"),
                ("m_fMoveTo", "1"),
            ]);
            b
        }

        // ---- Characters / Items ----
        PresetId::NpcCitizen => spawn_npc_entity(scene, "npc_citizen", "Житель", "cit", snap_step),
        PresetId::NpcMetropolice => {
            let mut b = spawn_npc_entity(scene, "npc_metropolice", "Метрокоп", "cop", snap_step);
            b.properties
                .push(("additionalequipment".into(), "weapon_stunstick".into()));
            b
        }
        PresetId::NpcGman => spawn_npc_entity(scene, "npc_gman", "G-Man", "gman", snap_step),
        PresetId::NpcAlyx => spawn_npc_entity(scene, "npc_alyx", "Аликс", "alyx", snap_step),
        PresetId::NpcBarney => spawn_npc_entity(scene, "npc_barney", "Барни", "barney", snap_step),
        PresetId::NpcKleiner => {
            spawn_npc_entity(scene, "npc_kleiner", "Кляйнер", "kleiner", snap_step)
        }
        PresetId::InfoNode => {
            let tn = unique_targetname(scene, "node");
            let pos = compute_spawn_position(scene, 0.0, true, snap_step);
            let node_id = scene
                .entities
                .iter()
                .filter(|x| x.property("classname") == Some("info_node"))
                .count()
                + 1;
            let mut b = Entity::new(format!("Узел AI ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "info_node"),
                ("targetname", &tn),
                ("nodeid", &node_id.to_string()),
            ]);
            b
        }
        PresetId::PathCorner => {
            let tn = unique_targetname(scene, "corner");
            let pos = compute_spawn_position(scene, 0.0, true, snap_step);
            let mut b = Entity::new(format!("Маршрут ({tn})"), Kind::Point, pos);
            b.properties = props(&[
                ("classname", "path_corner"),
                ("targetname", &tn),
                ("target", ""),
            ]);
            b
        }
        PresetId::ItemSuit => {
            let tn = unique_targetname(scene, "hev_suit");
            let pos = compute_spawn_position(scene, 32.0, false, snap_step);
            let mut b = Entity::block(
                format!("Костюм HEV ({tn})"),
                pos,
                Vec3::new(28.0, 32.0, 64.0),
                0,
            );
            b.kind = Kind::Prop;
            b.solid = false;
            b.tint = Vec3::new(0.95, 0.62, 0.16);
            b.properties = props(&[("classname", "item_suit"), ("targetname", &tn)]);
            b
        }
        PresetId::WeaponCrowbar => {
            let tn = unique_targetname(scene, "crowbar");
            let pos = compute_spawn_position(scene, 6.0, false, snap_step);
            let mut b = Entity::block(
                format!("Монтировка ({tn})"),
                pos,
                Vec3::new(36.0, 8.0, 6.0),
                0,
            );
            b.kind = Kind::Prop;
            b.solid = false;
            b.tint = Vec3::new(0.85, 0.25, 0.22);
            b.properties = props(&[("classname", "weapon_crowbar"), ("targetname", &tn)]);
            b
        }
    };

    // Ensure targetname exists for non-detail entities where helpful
    if e.property("classname").is_none() {
        e.properties
            .push(("classname".into(), "info_target".into()));
    }
    let label = format!("Создание «{}»", e.name);
    scene.entities.push(e);
    let idx = scene.entities.len() - 1;
    (idx, label, added_mesh)
}

fn spawn_npc_entity(
    scene: &Scene,
    classname: &str,
    title: &str,
    prefix: &str,
    snap_step: Option<f32>,
) -> Entity {
    let tn = unique_targetname(scene, prefix);
    let pos = compute_spawn_position(scene, 0.0, true, snap_step);
    let mut b = Entity::new(format!("{title} ({tn})"), Kind::Point, pos);
    b.angles.y = (scene.camera.yaw + 180.0).rem_euclid(360.0);
    b.properties = props(&[
        ("classname", classname),
        ("targetname", &tn),
        ("spawnflags", "0"),
    ]);
    b
}

/// Renders categorized menu entries for MenuBar «Объект» and Hierarchy «+ Создать».
pub fn create_menu_items(app: &mut StudioApp, ui: &mut Ui) {
    for (cat, title) in PaletteCategory::MENU_GROUPS {
        ui.menu_button(title, |ui| {
            for spec in ALL_PRESETS.iter().filter(|p| p.category == cat) {
                let text = format!("{}  [{}]", spec.title, spec.classname);
                if ui
                    .add_enabled(!app.playing, egui::Button::new(text))
                    .clicked()
                {
                    app.spawn_preset(spec.id);
                    ui.close();
                }
            }
        });
    }
}

/// Renders the dockable/tabbed «Палитра» panel inside the left dock.
pub fn palette_panel(app: &mut StudioApp, ui: &mut Ui) {
    ui.add(
        egui::TextEdit::singleline(&mut app.palette.search)
            .hint_text("Поиск пресета или classname…")
            .desired_width(f32::INFINITY),
    );

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
        for (cat, label) in PaletteCategory::ALL {
            let active = app.palette.category == cat;
            let btn = egui::Button::new(RichText::new(label).small().color(if active {
                Color32::WHITE
            } else {
                theme::TEXT_PRIMARY
            }))
            .fill(if active {
                theme::ACCENT_BLUE
            } else {
                theme::BG_ELEVATED
            });
            if ui.add(btn).clicked() {
                app.palette.category = cat;
            }
        }
    });

    if matches!(
        app.palette.category,
        PaletteCategory::All | PaletteCategory::Architecture
    ) {
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Ступени:").small().color(theme::TEXT_MUTED));
            ui.add(
                egui::DragValue::new(&mut app.palette.stair_steps)
                    .range(3..=24)
                    .speed(0.2),
            );
            ui.label(RichText::new("Арка:").small().color(theme::TEXT_MUTED));
            ui.add(
                egui::DragValue::new(&mut app.palette.arch_segments)
                    .range(4..=20)
                    .speed(0.2),
            );
        });
    }

    ui.separator();
    let query = app.palette.search.trim().to_ascii_lowercase();
    let cat = app.palette.category;
    let mut spawn_req = None;

    ScrollArea::vertical()
        .id_salt("palette_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut count = 0usize;
            for spec in ALL_PRESETS {
                if cat != PaletteCategory::All && spec.category != cat {
                    continue;
                }
                if !query.is_empty()
                    && !spec.title.to_ascii_lowercase().contains(&query)
                    && !spec.classname.to_ascii_lowercase().contains(&query)
                {
                    continue;
                }
                count += 1;
                let frame = egui::Frame::NONE
                    .fill(theme::BG_ELEVATED)
                    .stroke(Stroke::new(1.0, theme::BORDER))
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::symmetric(7, 4));
                frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(
                            theme::kind_color(spec.kind),
                            RichText::new(format!("[{}]", theme::kind_tag(spec.kind))).monospace(),
                        );
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.label(RichText::new(spec.title).strong());
                            ui.label(
                                RichText::new(spec.classname)
                                    .small()
                                    .monospace()
                                    .color(theme::TEXT_MUTED),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(!app.playing, egui::Button::new("+").small())
                                .on_hover_text("Создать перед камерой")
                                .clicked()
                            {
                                spawn_req = Some(spec.id);
                            }
                        });
                    });
                });
            }
            if count == 0 {
                ui.label(RichText::new("Пресеты не найдены").color(theme::TEXT_MUTED));
            }
        });

    if let Some(id) = spawn_req {
        app.spawn_preset(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_spawn_cleanly_and_validate() {
        let mut scene = Scene::empty_level();
        let pal = PaletteState::default();
        let start_entities = scene.entities.len();
        for spec in ALL_PRESETS {
            let (idx, label, _) = spawn_preset_into_scene(&mut scene, spec.id, &pal, Some(16.0));
            assert!(!label.is_empty());
            assert_eq!(idx, scene.entities.len() - 1);
            assert!(
                scene.entities[idx].property("classname").is_some(),
                "preset {:?} missing classname",
                spec.id
            );
        }
        assert_eq!(scene.entities.len(), start_entities + ALL_PRESETS.len());
        scene
            .validate()
            .expect("scene with all presets must validate");
    }

    #[test]
    fn unique_targetnames_increment_without_collision() {
        let mut scene = Scene::empty_level();
        let pal = PaletteState::default();
        let (i1, _, _) = spawn_preset_into_scene(&mut scene, PresetId::FuncDoor, &pal, Some(16.0));
        let (i2, _, _) = spawn_preset_into_scene(&mut scene, PresetId::FuncDoor, &pal, Some(16.0));
        assert_ne!(
            scene.entities[i1].property("targetname"),
            scene.entities[i2].property("targetname")
        );
    }
}

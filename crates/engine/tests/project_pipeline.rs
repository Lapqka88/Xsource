use std::{
    fs,
    path::{Path, PathBuf},
};
use xsource::{
    Entity, Kind, Scene, Vec3,
    import::Content,
    project::{PROJECT_FILE, Project, ProjectTemplate},
    sim::{PlayerInput, Simulation},
};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xsource-proj-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn minimal_vmf(changelevel: Option<&str>) -> String {
    let trigger = if let Some(next_map) = changelevel {
        format!(
            r#"
entity
{{
    "id" "10"
    "classname" "trigger_changelevel"
    "map" "{next_map}"
    solid
    {{
        "id" "11"
        side {{ "id" "101" "plane" "(-64 -64 0) (64 -64 0) (64 64 0)" "material" "tools/toolstrigger" "uaxis" "[1 0 0 0] 0.25" "vaxis" "[0 -1 0 0] 0.25" }}
        side {{ "id" "102" "plane" "(-64 64 96) (64 64 96) (64 -64 96)" "material" "tools/toolstrigger" "uaxis" "[1 0 0 0] 0.25" "vaxis" "[0 -1 0 0] 0.25" }}
        side {{ "id" "103" "plane" "(-64 -64 0) (-64 64 0) (-64 64 96)" "material" "tools/toolstrigger" "uaxis" "[0 1 0 0] 0.25" "vaxis" "[0 0 -1 0] 0.25" }}
        side {{ "id" "104" "plane" "(64 64 0) (64 -64 0) (64 -64 96)" "material" "tools/toolstrigger" "uaxis" "[0 1 0 0] 0.25" "vaxis" "[0 0 -1 0] 0.25" }}
        side {{ "id" "105" "plane" "(64 -64 0) (-64 -64 0) (-64 -64 96)" "material" "tools/toolstrigger" "uaxis" "[1 0 0 0] 0.25" "vaxis" "[0 0 -1 0] 0.25" }}
        side {{ "id" "106" "plane" "(-64 64 0) (64 64 0) (64 64 96)" "material" "tools/toolstrigger" "uaxis" "[1 0 0 0] 0.25" "vaxis" "[0 0 -1 0] 0.25" }}
    }}
}}"#
        )
    } else {
        String::new()
    };
    format!(
        r#"world
{{
    "id" "1"
    "classname" "worldspawn"
    solid
    {{
        "id" "2"
        side {{ "id" "1" "plane" "(-256 -256 -16) (256 -256 -16) (256 256 -16)" "material" "concrete/floor" "uaxis" "[1 0 0 0] 0.25" "vaxis" "[0 -1 0 0] 0.25" }}
        side {{ "id" "2" "plane" "(-256 256 0) (256 256 0) (256 -256 0)" "material" "concrete/floor" "uaxis" "[1 0 0 0] 0.25" "vaxis" "[0 -1 0 0] 0.25" }}
        side {{ "id" "3" "plane" "(-256 -256 -16) (-256 256 -16) (-256 256 0)" "material" "concrete/floor" "uaxis" "[0 1 0 0] 0.25" "vaxis" "[0 0 -1 0] 0.25" }}
        side {{ "id" "4" "plane" "(256 256 -16) (256 -256 -16) (256 -256 0)" "material" "concrete/floor" "uaxis" "[0 1 0 0] 0.25" "vaxis" "[0 0 -1 0] 0.25" }}
        side {{ "id" "5" "plane" "(256 -256 -16) (-256 -256 -16) (-256 -256 0)" "material" "concrete/floor" "uaxis" "[1 0 0 0] 0.25" "vaxis" "[0 0 -1 0] 0.25" }}
        side {{ "id" "6" "plane" "(-256 256 -16) (256 256 -16) (256 256 0)" "material" "concrete/floor" "uaxis" "[1 0 0 0] 0.25" "vaxis" "[0 0 -1 0] 0.25" }}
    }}
}}
entity
{{
    "id" "3"
    "classname" "info_player_start"
    "origin" "-160 0 1"
    "angles" "0 0 0"
}}{trigger}
"#
    )
}

fn build_synthetic_gma(entry_path: &str, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"GMAD");
    out.push(3); // version
    out.extend_from_slice(&0u64.to_le_bytes()); // steamid
    out.extend_from_slice(&0u64.to_le_bytes()); // timestamp
    out.push(0); // empty required content list
    out.extend_from_slice(b"SyntheticAddon\0");
    out.extend_from_slice(b"desc\0");
    out.extend_from_slice(b"author\0");
    out.extend_from_slice(&1i32.to_le_bytes()); // addon version
    // Entry 1
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(entry_path.as_bytes());
    out.push(0);
    out.extend_from_slice(&(payload.len() as i64).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // crc32 (not checked by parser)
    // End of entry table
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn create_synthetic_mod(root: &Path) -> (PathBuf, PathBuf) {
    let base_game = root.join("base_game");
    let mod_dir = root.join("my_mod");
    fs::create_dir_all(base_game.join("materials/base")).unwrap();
    fs::create_dir_all(mod_dir.join("maps")).unwrap();
    fs::create_dir_all(mod_dir.join("addons")).unwrap();

    fs::write(
        base_game.join("materials/base/shared.vmt"),
        "\"LightmappedGeneric\" { \"$basetexture\" \"base/shared\" }",
    )
    .unwrap();
    fs::write(mod_dir.join("maps/map_01.vmf"), minimal_vmf(Some("map_02"))).unwrap();
    fs::write(mod_dir.join("maps/map_02.vmf"), minimal_vmf(None)).unwrap();

    let gma_bytes = build_synthetic_gma(
        "materials/addon/extra.vmt",
        b"\"UnlitGeneric\" { \"$basetexture\" \"addon/extra\" }",
    );
    fs::write(mod_dir.join("addons/extra.gma"), gma_bytes).unwrap();

    let gameinfo = r#"
"GameInfo"
{
    "game" "Synthetic Source Mod"
    "FileSystem"
    {
        "SearchPaths"
        {
            "game+mod" "|gameinfo_path|."
            "game" "|all_source_engine_paths|base_game"
            "game" "|all_source_engine_paths|missing_optional_ep2"
        }
    }
}
"#;
    fs::write(mod_dir.join("gameinfo.txt"), gameinfo).unwrap();
    (mod_dir, base_game)
}

#[test]
fn gameinfo_search_paths_and_gma_mount() {
    let root = temp_dir("gameinfo");
    let (mod_dir, _base) = create_synthetic_mod(&root);

    let summary = Project::inspect_source_dir(&mod_dir, &[]).unwrap();
    assert_eq!(summary.title, "Synthetic Source Mod");
    assert_eq!(summary.maps, vec!["maps/map_01.vmf", "maps/map_02.vmf"]);
    assert_eq!(summary.archives, 1);
    assert!(summary.materials >= 2);
    assert!(
        summary
            .warnings
            .iter()
            .any(|w| w.contains("missing_optional_ep2"))
    );

    let mut content = Content::default();
    content.mount(&mod_dir).unwrap();
    assert!(content.read("materials/base/shared.vmt").is_ok());
    assert!(content.read("materials/addon/extra.vmt").is_ok());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn source_mod_import_recompile_and_export() {
    let root = temp_dir("export");
    let (mod_dir, _base) = create_synthetic_mod(&root);
    let proj_dir = root.join("xproject_out");
    let dist_dir = root.join("dist_out");
    let fake_player = root.join("dummy_player.bin");
    fs::write(&fake_player, b"dummy").unwrap();

    let project = Project::import_source_mod(&mod_dir, &[], &proj_dir, None, None).unwrap();
    assert_eq!(project.levels.len(), 2);
    let (loaded, loaded_dir) = Project::load(&proj_dir).unwrap();
    assert_eq!(loaded_dir, proj_dir);
    let lvl1 = loaded.levels.iter().find(|l| l.id == "map_01").unwrap();
    assert_eq!(lvl1.next_levels, vec!["map_02"]);

    let report = loaded
        .export_standalone(&proj_dir, &dist_dir, Some(&fake_player))
        .unwrap();
    assert_eq!(report.levels_packed, 2);
    assert!(report.executable.is_some_and(|p| p.is_file()));
    for lvl in &loaded.levels {
        let p = loaded.level_path(&dist_dir, &lvl.scene_file).unwrap();
        Scene::load(&p).unwrap();
    }
    let manifest_text = fs::read_to_string(dist_dir.join(PROJECT_FILE)).unwrap();
    assert!(
        !manifest_text.contains(&mod_dir.to_string_lossy().to_string()),
        "absolute source path leaked into dist manifest"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn surface_bank_is_local_and_survives_export() {
    let dir = temp_dir("xhd");
    let project = Project::create_new(&dir, "Полигон", ProjectTemplate::ALL[0].0).unwrap();
    let file = dir.join(&project.levels[0].scene_file);
    let mut scene = Scene::load(&file).unwrap();
    scene.materials[0] = xsource::Material::new("@hd/asphalt_02", 0xffffff);
    scene.save(&file).unwrap();
    assert!(Scene::load(&file).unwrap().surface_bank.is_none());
    scene.materials[0].style = 41;
    scene.save(&file).unwrap();
    assert!(Scene::load(&file).is_err());
    let bank = file.with_extension("xhd");
    fs::create_dir(&bank).unwrap();
    let data = b"XHD1___synthetic_payload";
    fs::write(bank.join("asphalt_02.xhd"), data).unwrap();
    fs::write(bank.join("ignored.xhd"), data).unwrap();
    let dist = dir.join("standalone");
    let report = project.export_standalone(&dir, &dist, None).unwrap();
    let exported = dist.join(&project.levels[0].scene_file);
    let copied = Scene::load(&exported).unwrap().surface_bank.unwrap();
    assert_eq!(
        copied,
        exported.with_extension("xhd").canonicalize().unwrap()
    );
    assert_eq!(fs::read(copied.join("asphalt_02.xhd")).unwrap(), data);
    assert!(!copied.join("ignored.xhd").exists());
    assert_eq!(
        report.total_bytes,
        fs::metadata(exported).unwrap().len()
            + fs::metadata(dist.join(PROJECT_FILE)).unwrap().len()
            + data.len() as u64
    );
    for bad in ["", "../wall", "C:foo", r"a\b", "a/b", "a.txt"] {
        scene.materials[0].name = format!("@hd/{bad}");
        assert!(scene.materials[0].surface_file(&copied).is_err());
    }
}

#[test]
fn new_project_templates_and_changelevel_sim() {
    let root = temp_dir("templates");
    for (idx, (tpl, _)) in ProjectTemplate::ALL.into_iter().enumerate() {
        let dir = root.join(format!("tpl_{idx}"));
        let project = Project::create_new(&dir, "Тест Игры", tpl).unwrap();
        let scene_path = project
            .level_path(&dir, &project.levels[0].scene_file)
            .unwrap();
        let scene = Scene::load(&scene_path).unwrap();
        scene.validate().unwrap();
    }

    let mut scene = Scene::empty_level();
    let mut trigger = Entity::block("exit_lvl", Vec3::new(0.0, 0.0, 48.0), Vec3::splat(96.0), 0);
    trigger.kind = Kind::Trigger;
    trigger.solid = false;
    trigger.hidden = true;
    trigger.properties = vec![
        ("classname".into(), "trigger_changelevel".into()),
        ("map".into(), "map_02".into()),
    ];
    scene.entities.push(trigger);

    let mut sim = Simulation::start(&scene);
    let input = PlayerInput {
        forward: 1.0,
        sprint: true,
        yaw: 0.0,
        pitch: 0.0,
        ..Default::default()
    };
    for _ in 0..90 {
        sim.step(&mut scene, input, 1.0 / 60.0);
        if sim.next_level.is_some() {
            break;
        }
    }
    assert_eq!(sim.next_level.as_deref(), Some("map_02"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn actor_catalog_combines_a_local_gma_with_game_data_and_excludes_lua() {
    let root = temp_dir("actors");
    let game = root.join("game");
    fs::create_dir_all(game.join("models")).unwrap();
    fs::write(game.join("models/example.vvd"), b"synthetic vertices").unwrap();
    let addon = root.join("model.gma");
    fs::write(
        &addon,
        build_synthetic_gma("models/example.mdl", b"synthetic model"),
    )
    .unwrap();
    let script = root.join("script.gma");
    fs::write(
        &script,
        build_synthetic_gma("lua/autorun/example.lua", b"placeholder"),
    )
    .unwrap();
    let mut fs = Content::default();
    fs.mount(&addon).unwrap();
    fs.mount(&script).unwrap();
    fs.mount(&game).unwrap();
    assert_eq!(
        xsource::import::actors::catalog(&fs),
        ["models/example.mdl"]
    );
    assert!(!fs.keys().any(|k| k.ends_with(".lua")));
    assert_eq!(fs.read("models/example.mdl").unwrap(), b"synthetic model");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn streamed_gma_rejects_bad_extents_and_rechecks_after_mount() {
    let root = temp_dir("gma_bounds");
    fs::create_dir_all(&root).unwrap();
    let file = root.join("bounds.gma");
    let mut corrupt = build_synthetic_gma("models/a.mdl", b"data");
    corrupt.pop();
    fs::write(&file, &corrupt).unwrap();
    let mut content = Content::default();
    assert!(content.mount(&file).is_err());
    assert!(!content.exists("models/a.mdl"));
    fs::write(&file, build_synthetic_gma("models/a.mdl", b"data")).unwrap();
    content.mount(&file).unwrap();
    assert_eq!(content.read("models/a.mdl").unwrap(), b"data");
    fs::write(&file, &corrupt).unwrap();
    assert!(content.read("models/a.mdl").is_err());
    fs::remove_dir_all(root).unwrap();
}

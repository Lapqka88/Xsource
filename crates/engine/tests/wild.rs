use std::collections::BTreeSet;
use xsource::{
    Scene, Vec2,
    wild::{Config, Landmark, Landscape, VISITS, hash},
};

#[test]
fn config_and_terrain_survive_scene_roundtrip() {
    let config = Config {
        span: 1024,
        seed: 66,
        ..Default::default()
    };
    let mut scene = config.scene(Landmark::River).unwrap();
    use xsource::sim::Weather;
    assert_eq!(Weather::from_scene(&scene), Weather::Clear);
    Weather::Rain.apply(&mut scene);
    Weather::Mist.apply(&mut scene);
    let path =
        std::env::temp_dir().join(format!("xsource-forest-test-{}.xscene", std::process::id()));
    scene.save(&path).unwrap();
    let mut copy = Scene::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(Config::from_scene(&copy), Some(config));
    assert_eq!(copy.camera.pos, scene.camera.pos);
    assert_eq!(Weather::from_scene(&copy), Weather::Mist);
    Weather::Clear.apply(&mut copy);
    assert_eq!(Weather::from_scene(&copy), Weather::Clear);
    copy.entities[0]
        .properties
        .iter_mut()
        .find(|p| p.0 == "span")
        .unwrap()
        .1 = "4294967295".into();
    assert_eq!(Config::from_scene(&copy), None);
    assert!(
        Config {
            relief: f32::NAN,
            ..config
        }
        .checked()
        .is_err()
    );
    let a = Landscape::generate(config).unwrap();
    let b = Landscape::generate(config).unwrap();
    assert_eq!(a.grid, b.grid);
    assert_eq!(a.trees, b.trees);
    let mut ids = BTreeSet::new();
    for (i, tile) in a.tiles.iter().enumerate() {
        assert_eq!(a.address(tile.center), i);
        for t in a.trees_in(i) {
            assert!(ids.insert(t.id));
            assert_eq!(a.address(t.pos.truncate()), i);
            assert!(t.mass_kg() > 0. && t.mass_kg().is_finite());
        }
        let mut scatter = vec![];
        a.scatter(i, |o| {
            assert!(ids.insert(o.id));
            scatter.push(o)
        });
        let mut repeat = vec![];
        b.scatter(i, |o| repeat.push(o));
        assert_eq!(scatter, repeat);
    }
}
#[test]
fn sweep_spawn_and_continuous_downhill_channel() {
    let mut distinct = BTreeSet::new();
    for seed in 0..200 {
        let c = Config {
            seed,
            span: [1024, 2048, 4096, 8192][seed as usize % 4],
            ..Default::default()
        };
        let mut key = 0;
        for m in VISITS {
            let view = c.view(m);
            assert_eq!(view, c.view(m));
            let (p, _, _) = view;
            assert!(p.is_finite() && p.truncate().abs().max_element() < c.span as f32 * 0.5 - 2.);
            assert!(
                p.z > c.channel(p.x).level || matches!(m, Landmark::Beach | Landmark::Surf),
                "{c:?} {m:?} {p:?}"
            );
            if m == Landmark::Surf {
                assert!(
                    p.z > 0.14 && p.z < 0.49 && c.at(p.truncate() - Vec2::X * 8.).h < 0.13,
                    "{c:?} {p:?}"
                );
            }
            key = hash(key, p.x.to_bits() as i32, p.z.to_bits() as i32);
        }
        assert!(distinct.insert(key));
        let mut prior = -1.;
        for j in 0..=512 {
            let x = (j as f32 / 512. - 0.5) * c.span as f32;
            let r = c.channel(x);
            assert!(r.level >= prior);
            assert!(c.at(Vec2::new(x, r.y)).depth() > 0.05);
            prior = r.level;
        }
    }
    let digest = distinct.iter().fold(0_u32, |d, &v| hash(d, v as i32, 0));
    println!("seeds=200 distinct={} digest={digest:#x}", distinct.len());
}
#[test]
#[ignore = "full 200-map scatter and clearance audit"]
fn sweep_whole_landscapes() {
    let mut low = usize::MAX;
    let mut high = 0;
    let mut keys = BTreeSet::new();
    for seed in 0..200 {
        let c = Config {
            seed,
            span: 1024,
            ..Default::default()
        };
        let w = Landscape::generate(c).unwrap();
        low = low.min(w.trees.len());
        high = high.max(w.trees.len());
        let digest = w.trees.iter().fold(0, |acc, t| {
            hash(acc, t.id as i32, t.height.to_bits() as i32)
        });
        assert!(keys.insert(digest));
        for m in VISITS {
            let p = c.view(m).0.truncate();
            let a = w.at(p);
            assert!(
                a.h - a.water > 0.065 && w.normal(p).z > 0.68,
                "{seed} {m:?} {p:?} {a:?} {:?}",
                w.normal(p)
            );
            for i in w.tile_ids(p, 8.) {
                for t in w.trees_in(i) {
                    assert!(p.distance(t.pos.truncate()) > t.radius + 0.65);
                }
                w.scatter(i, |o| {
                    assert!(p.distance(o.pos.truncate()) > o.radius + 0.65)
                });
            }
        }
        for i in 0..=1024 {
            let x = i as f32 - 512.;
            assert!(
                w.at(Vec2::new(x, c.channel(x).y)).depth() > 0.01,
                "{seed} {x}"
            );
        }
    }
    let digest = keys.iter().fold(0_u32, |d, &v| hash(d, v as i32, 0));
    println!(
        "seeds=200 distinct={} trees={low}..{high} digest={digest:#x}",
        keys.len()
    );
}

//! Versioned seed compatibility, independent of external model packages.
use xsource::{
    Vec2,
    wild::{Config, Landmark, Landscape, Layout, Species, VISITS, hash},
};

#[test]
fn old_world_markers_still_select_the_original_layout() {
    let config = Config {
        layout: Layout::Original,
        span: 1024,
        ..Config::default()
    };
    let scene = config.scene(Landmark::Forest).unwrap();
    assert_eq!(Config::from_scene(&scene), Some(config));
    assert_eq!(scene.entities[0].property("xsource_world"), Some("valley1"));
    let old = Landscape::generate(config).unwrap();
    let creek = old.config.channel(0.);
    assert!(old.at(Vec2::new(0., creek.y)).depth() > 0.05);
    let surf = config.view(Landmark::Surf).0;
    assert!((surf.x + 362.496).abs() < 0.01 && (surf.y + 135.526).abs() < 0.01);
    let tree = old
        .trees
        .iter()
        .fold(0u32, |d, t| hash(d, t.id as i32, t.height.to_bits() as i32));
    assert_eq!((old.trees.len(), tree), (21268, 0xbd168808));
    let current = Config {
        layout: Layout::Lowlands,
        ..config
    };
    let world = Landscape::generate(current).unwrap();
    assert_ne!(world.trees, old.trees);
    assert_eq!(
        current.scene(Landmark::Forest).unwrap().entities[0].property("xsource_world"),
        Some("valley2")
    );
    let upland = Config {
        layout: Layout::Highlands,
        ..current
    };
    let scene = upland.scene(Landmark::Trail).unwrap();
    assert_eq!(Config::from_scene(&scene), Some(upland));
    assert_eq!(scene.entities[0].property("xsource_world"), Some("valley3"));
    let former = current.scene(Landmark::Trail).unwrap();
    assert_eq!(Config::from_scene(&former), Some(current));
    assert_ne!(former.camera.pos, scene.camera.pos);
    let point = Vec2::new(73., 184.);
    assert!((current.at(point).h - upland.at(point).h).abs() > 0.1);
    // The change to the divide must not move the river itself or its bed.
    for x in -430..442 {
        let q = Vec2::new(x as f32, current.channel(x as f32).y);
        let a = current.at(q);
        let b = upland.at(q);
        assert_eq!((a.h, a.water), (b.h, b.water));
    }
}

#[test]
fn the_footpath_remains_walkable_through_the_groves() {
    for seed in [115, 731, 1204] {
        let c = Config {
            span: 1024,
            seed,
            density: 1.6,
            ..Config::default()
        };
        let w = Landscape::generate(c).unwrap();
        let start = c.view(Landmark::Trail).0.truncate();
        assert!(c.path_offset(start) < 0.001);
        assert!(w.at(start).depth() < 0.01);
        let mut count = 0;
        for i in 0..w.tiles.len() {
            for t in w.trees_in(i) {
                assert!(c.path_offset(t.pos.truncate()) >= 2.13);
                for j in w.tile_ids(t.pos.truncate(), 1.1) {
                    for b in w.trees_in(j) {
                        assert!(
                            b.id == t.id
                                || b.pos.truncate().distance_squared(t.pos.truncate()) > 1.
                        );
                    }
                }
            }
            w.scatter(i, |o| {
                if o.kind != Species::Pebble {
                    assert!(c.path_offset(o.pos.truncate()) >= o.radius + 0.76);
                    count += 1;
                }
            });
        }
        assert!(count > 500);
        for m in VISITS {
            assert_eq!(m.key().parse(), Ok(m));
        }
    }
}
#[test]
fn glades_preserve_relief_and_attach_repeatable_litter_to_woodland() {
    let c = Config {
        layout: Layout::Glades,
        span: 1024,
        ..Config::default()
    };
    assert_eq!(c.layout.marker(), "valley5");
    let old = Config {
        layout: Layout::Woodland,
        ..c
    };
    let w = Landscape::generate(c).unwrap();
    let former = Landscape::generate(old).unwrap();
    assert_eq!(former.grid, w.grid);
    assert_ne!(former.trees, w.trees);
    let at = (c.view(Landmark::Forest).0.truncate() / 4.)
        .floor()
        .as_ivec2();
    let mut total = 0;
    for x in at.x - 3..=at.x + 3 {
        for y in at.y - 3..=at.y + 3 {
            let leaves = || {
                let mut out = vec![];
                w.litter(x, y, |t| {
                    let p = t.root.truncate();
                    let a = w.at(p);
                    assert!(t.height > 0. && a.canopy >= 0.11 && a.h > a.water);
                    assert_eq!(a.h, t.root.z);
                    assert_eq!((p / 4.).floor(), Vec2::new(x as f32, y as f32));
                    out.push((t.root, t.height, t.color, t.seed));
                });
                out
            };
            let first = leaves();
            assert_eq!(first, leaves());
            total += first.len();
        }
    }
    assert!(total > 20);
}

#[test]
fn woodland_preserves_the_upland_relief_and_assigns_each_thicket_to_one_tile() {
    use std::collections::BTreeSet;
    let c = Config {
        layout: Layout::Woodland,
        span: 1024,
        ..Config::default()
    };
    let prior = Config {
        layout: Layout::Highlands,
        ..c
    };
    let scene = c.scene(Landmark::Trail).unwrap();
    assert_eq!(Config::from_scene(&scene), Some(c));
    assert_eq!(scene.entities[0].property("xsource_world"), Some("valley4"));
    let w = Landscape::generate(c).unwrap();
    let old = Landscape::generate(prior).unwrap();
    assert_eq!(w.grid, old.grid);
    let mut ids = BTreeSet::new();
    let mut sizes = [0; 3];
    for (i, tile) in w.tiles.iter().enumerate() {
        w.scatter(i, |o| {
            if o.id >> 28 != 9 {
                return;
            }
            assert!(ids.insert(o.id));
            let p = o.pos.truncate();
            let offset = p - tile.center;
            assert!(offset.min_element() >= -16. && offset.max_element() < 16.);
            let ground = w.at(p);
            assert_eq!(ground.h, o.pos.z);
            assert!(ground.depth() <= 0. && c.path_offset(p) >= o.width + 0.88);
            assert_eq!(o.kind, Species::Shrub);
            sizes[usize::from(o.height > 1.) + usize::from(o.height > 2.)] += 1;
        });
        old.scatter(i, |o| assert_ne!(o.id >> 28, 9));
    }
    assert!(sizes.iter().all(|n| *n > 30), "{sizes:?}");
}

#[test]
fn thickets_preserve_bookmarks_and_keep_the_tide_line_clear() {
    let c = Config {
        seed: 731,
        span: 1024,
        ..Config::default()
    };
    let old = Config {
        layout: Layout::Glades,
        ..c
    };
    assert_eq!(c.layout.marker(), "valley6");
    for config in [c, old] {
        assert_eq!(
            Config::from_scene(&config.scene(Landmark::Beach).unwrap()),
            Some(config)
        );
    }
    for &m in &VISITS {
        assert_eq!(c.view(m), old.view(m));
    }
    let w = Landscape::generate(c).unwrap();
    let prior = Landscape::generate(old).unwrap();
    assert_eq!(w.grid, prior.grid);
    assert_ne!(w.trees, prior.trees);
    for species in [Species::Alder, Species::Aspen] {
        assert!(w.trees.iter().any(|t| t.kind == species));
        assert!(!prior.trees.iter().any(|t| t.kind == species));
    }
    for t in &w.trees {
        assert!(t.pos.z > 1.7);
        assert_eq!(
            xsource::wild::growth::stock()[t.architecture().unwrap()].species,
            t.kind
        );
    }
    let mut count = [0; 3];
    for i in 0..w.tiles.len() {
        w.scatter(i, |o| {
            if o.id >> 28 == 10 {
                assert!(o.mass_kg() > 0.);
                count[if o.kind == Species::Stump {
                    0
                } else if o.height > 2.7 {
                    1
                } else {
                    2
                }] += 1;
            }
        });
    }
    assert!(count.iter().all(|&n| n > 20));
    let mut mushrooms = 0;
    for x in -16..16 {
        for y in -16..16 {
            w.fungi(x, y, |p, h, _| {
                assert!((0.04..0.24).contains(&h));
                assert!(p.z > w.at(p.truncate()).water);
                mushrooms += 1;
            });
            prior.fungi(x, y, |_, _, _| panic!("mushroom in legacy scene"));
        }
    }
    assert!(mushrooms > 10);
    eprintln!(
        "trees {} -> {}, windfall {count:?}, fungi {mushrooms}",
        prior.trees.len(),
        w.trees.len()
    );
}

use super::*;
use crate::wild::Config;

fn flat(host: Soil, wet: f32) -> Ground {
    SoilMemory::default().load(Vec2::ZERO, |_| (0., wet, 0., host))
}

#[test]
fn scour_releases_pore_water_and_dry_deposition_does_not_create_it() {
    let mut g = flat(Soil::RiverSand, 1.);
    let j = (HEIGHT / 2) * WIDTH + WIDTH / 2;
    let area = f64::from(4. * AREA);
    for i in [j, j + 1, j + WIDTH, j + WIDTH + 1] {
        g.init_core(i);
    }
    // Cut through the saturated sandy layer into gravel. The liquid
    // released must equal the integral over both removed layers.
    let (cut, released) = g.exchange_layer(j, -0.56, 0.22);
    assert!(cut < -0.55 && released < -0.19);
    assert!((g.pore_delta_m3() - f64::from(released) * area).abs() < 1e-9);
    let (_, dry) = g.exchange_layer(j, 0.04, 0.);
    assert!(dry.abs() < 1e-7);
    let (_, damp) = g.exchange_layer(j, 0.10, 0.001);
    assert!((damp - 0.001).abs() < 1e-7);
    assert!((g.pore_delta_m3() - f64::from(released + damp) * area).abs() < 1e-9);
}

#[test]
fn compaction_and_soil_control_mobility_of_fresh_fill() {
    let mut g = flat(Soil::RiverSand, 1.);
    let j = (HEIGHT / 2) * WIDTH + WIDTH / 2;
    assert_eq!(g.mobile_fill(j), 0.);
    g.z[j] = 0.18;
    g.init_core(j);
    let sand = g.mobile_fill(j);
    assert!(sand > 0.5);
    g.skin[j].packed = 0.04;
    assert!(g.mobile_fill(j) < 0.05 * sand);
    g.skin[j].packed = 0.;
    let top = g.strata.cores.get_mut(j).unwrap().0.last_mut().unwrap();
    top.kind = Soil::Clay;
    assert!(g.mobile_fill(j) < 0.2 * sand);
}

#[test]
fn tamp_follows_pit_floor_without_losing_water_or_bulk_material() {
    let mut g = flat(Soil::Topsoil, 0.32);
    let mut stock = EarthLoad::default();
    g.excavate(Vec3::NEG_Z * 0.13, 0.21, &mut stock);
    let p = Vec2::ZERO;
    let z = g.layers(p).last().unwrap().top;
    let water = g.pore_delta_m3();
    for _ in 0..360 {
        g.tamp(p, 0.175, 1. / 60.);
    }
    let drop = z - g.layers(p).last().unwrap().top;
    assert!((0.040..=0.04501).contains(&drop), "{drop}");
    assert!((g.compaction(p) - drop).abs() < 1e-6);
    assert!((water - g.pore_delta_m3()).abs() < 1e-7);
    assert!(g.volume_error().abs() < 1e-6);
    let mut full = flat(Soil::BeachSand, 1.);
    full.tamp(p, 0.175, 0.1);
    assert_eq!(full.compaction(p), 0.);
    assert_eq!(full.layers(p)[0].kind, Soil::Parent);
}

#[test]
fn tunnel_keeps_roof_when_bonded_and_falls_when_dry() {
    for (wet, stable) in [(0., false), (0.35, true), (1., false)] {
        let mut g = flat(Soil::BeachSand, wet);
        let mut stock = EarthLoad::default();
        let v = g.excavate(Vec3::new(0., 0., -0.18), 0.095, &mut stock);
        assert!(v > 0.003 && v < 0.004);
        assert!(g.solid_at(Vec3::NEG_Z * 0.04));
        assert!(!g.solid_at(Vec3::NEG_Z * 0.18));
        assert!(g.solid_at(Vec3::NEG_Z * 0.32));
        assert!((stock.dry_kg() - v * f64::from(Soil::BeachSand.bulk_density())).abs() < 1e-5);
        for _ in 0..45 {
            g.settle()
        }
        assert_eq!(g.solid_at(Vec3::NEG_Z * 0.04), stable, "wet {wet}");
        assert_eq!(g.ledges().count() > 0, stable);
        assert!(g.volume_error().abs() < 1e-6, "{}", g.volume_error());
    }
}

#[test]
fn distinct_voids_survive_streaming_and_validated_disk_snapshot() {
    let mut g = flat(Soil::Loam, 0.2);
    let mut stock = EarthLoad::default();
    for z in [-0.19, -0.47] {
        g.excavate(Vec3::Z * z, 0.082, &mut stock);
    }
    let mut memory = SoilMemory::default();
    memory.store(Vec2::ZERO, &g);
    let cfg = Config::default();
    let mut data = memory.snapshot(&stock, cfg).unwrap();
    let (m, s) = SoilMemory::restore(&data, cfg).unwrap();
    assert_eq!(s.mass_kg(), stock.mass_kg());
    let offset = SoilMemory::snap(Vec2::X * 4.);
    let mut h = m.load(offset, |_| (8., 0.2, 0., Soil::Loam));
    for _ in 0..24 {
        h.settle()
    }
    for (depth, solid) in [
        (0.01, true),
        (0.19, false),
        (0.34, true),
        (0.47, false),
        (0.62, true),
    ] {
        assert_eq!(
            h.solid_at((-offset).extend(8. - depth)),
            solid,
            "depth {depth}"
        );
    }
    assert!(h.volume_error().abs() < 0.00001, "{}", h.volume_error());
    assert!(SoilMemory::restore(&data, Config { seed: 12, ..cfg }).is_err());
    data[8] ^= 0x40;
    assert!(SoilMemory::restore(&data, cfg).is_err());
    assert!(SoilMemory::restore(&data[..4], cfg).is_err());
}

#[test]
fn seepage_moves_real_water_across_a_raised_bank() {
    let trial = |kind| {
        let mut g = flat(kind, 0.);
        let mut sea = crate::coast::Sea::new(&g, -1., false);
        // A 12 cm wide, dry berm between a reservoir and a dry outlet.
        // Freeze the free-surface operator to isolate transport through soil.
        for x in 0..3 {
            let i = (HEIGHT / 2) * WIDTH + WIDTH / 2 + x;
            g.z[i] = 0.18;
            g.init_core(i);
            for b in &mut g.strata.cores.get_mut(i).unwrap().0 {
                b.wet = 0.;
            }
        }
        g.strata.initial_pores = g.deep_water_m3();
        sea.add_water(Vec2::NEG_X * 0.08, 0.001);
        let target = Vec2::X * 0.08;
        let mut peak = 0_f32;
        for _ in 0..1800 {
            g.seepage(&mut sea, 1. / 60.);
            peak = peak.max(sea.sample(target).depth);
        }
        let leak = sea.coupled_error_m3(&g, 0.);
        eprintln!("soil {kind:?} • out {peak} • balance {leak}");
        assert!(leak.abs() < 1e-7);
        assert!(sea.mass_error_m3().abs() < 1e-7);
        peak
    };
    let gravel = trial(Soil::Gravel);
    let clay = trial(Soil::Clay);
    assert!(gravel > 0.0001 && gravel > clay * 4.);
}

#[test]
fn capillary_exchange_and_stratified_shovel_balance() {
    let mut g = flat(Soil::Topsoil, 0.6);
    let mut load = EarthLoad::default();
    let target = Vec2::X;
    let v = g.excavate(Vec3::NEG_Z * 0.13, 0.22, &mut load);
    assert!(g.layers(Vec2::ZERO).last().unwrap().kind == Soil::Loam);
    let carried = load.dry_kg();
    assert!(carried > v * f64::from(Soil::Topsoil.bulk_density()));
    let water = load.water_m3();
    let mut returned = 0.;
    for _ in 0..20 {
        returned += g.pour_earth(target, 0.26, &mut load, 0.004);
    }
    assert!(load.mass_kg() < 1e-5);
    assert!((returned - v).abs() < 1e-7);
    assert!(g.volume_error().abs() < 1e-6);
    let mut amount = 0.;
    let mut pore = 0.;
    for (i, c) in g.strata.cores.iter() {
        if Ground::point(i).x < 0.5 {
            continue;
        }
        for b in &c.0 {
            let d = b.hi.max(0.) - b.lo.max(0.);
            amount += f64::from(AREA * d * b.kind.bulk_density());
            pore += f64::from(AREA * d * b.kind.law().porosity * b.wet);
        }
    }
    assert!((amount - carried).abs() < 1e-4, "{amount} {carried}");
    assert!((pore - water).abs() < 1e-7);
    let reservoirs = |g: &Ground| -> f64 {
        let water = g
            .strata
            .cores
            .values()
            .flat_map(|c| &c.0)
            .map(|b| f64::from((b.hi - b.lo) * b.kind.law().porosity * b.wet * AREA))
            .sum::<f64>();
        water + g.stored_water_m3()
    };
    let before = reservoirs(&g);
    let wet = g.wetness(target);
    for _ in 0..240 {
        g.permeate(1. / 60.)
    }
    assert!((wet - g.wetness(target)).abs() > 0.00001);
    assert!((before - reservoirs(&g)).abs() < 1e-6);
}

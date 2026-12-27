//! Headless beach stress test and export of the initial editable scene.
use std::{path::Path, time::Instant};
use xsource::{
    coast,
    sim::{FIXED_STEP, PlayerInput, Simulation},
};

fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let option = |key| args.windows(2).find(|a| a[0] == key).map(|p| p[1].as_str());
    let ticks = option("--ticks")
        .unwrap_or("360")
        .parse::<u32>()?
        .clamp(1, 1_000_000);
    let warmup = option("--warmup")
        .unwrap_or("120")
        .parse::<u32>()?
        .min(100_000);
    let start = Instant::now();
    let mut scene = if args.iter().any(|a| a == "--camp") {
        coast::camp()
    } else {
        coast::beach()
    };
    scene.validate()?;
    println!(
        "build_ms={:.1} meshes={} entities={} triangles={}",
        start.elapsed().as_secs_f64() * 1e3,
        scene.meshes.len(),
        scene.entities.len(),
        scene.triangles()
    );
    if let Some(path) = option("--save") {
        let path = Path::new(path);
        anyhow::ensure!(
            !path.exists() && path.extension().is_some_and(|s| s == "xscene"),
            "Укажите новое имя файла .xscene"
        );
        scene.save(path)?;
        let read = xsource::Scene::load(path)?;
        anyhow::ensure!(coast::is_beach(&read) && read.triangles() == scene.triangles());
    }
    let start = Instant::now();
    let mut sim = Simulation::start(&scene);
    let take = option("--take")
        .map(str::parse::<coast::Take>)
        .transpose()
        .map_err(anyhow::Error::msg)?;
    if let Some(t) = take {
        t.check_scene(&scene).map_err(anyhow::Error::msg)?;
    }
    sim.coast.as_mut().unwrap().take = take;
    let input = PlayerInput {
        yaw: sim.yaw,
        pitch: sim.pitch,
        ..Default::default()
    };
    println!(
        "start_ms={:.1} bodies={} warmup={warmup} sample={ticks}",
        start.elapsed().as_secs_f64() * 1e3,
        sim.body_states().count()
    );
    let mut measurements = vec![];
    let mut totals = [0_f64; 8];
    let mut wettest = 0_f32;
    let surge = args.iter().any(|a| a == "--surge");
    for i in 0..ticks + warmup {
        if i == warmup && surge {
            sim.coast.as_mut().unwrap().water.trigger_surge();
        }
        sim.step(&mut scene, input, FIXED_STEP);
        let s = sim.frame_stats();
        if let Some(lab) = sim.coast.as_ref().and_then(|c| c.camp.as_ref())
            && (i % 30 == 0 || i + 1 == ticks + warmup)
        {
            let hit = lab
                .focus
                .map(|h| scene.entities[h.entity].name.as_str())
                .unwrap_or("—");
            let logs = lab.logs.iter().flat_map(|l| &l.skin);
            let heat = logs.clone().map(|p| p.temp_c).fold(0., f32::max);
            let wood: f32 = logs.map(|p| p.output.flame_w).sum();
            let cloth = lab.panels.iter().flat_map(|p| &p.cloth.nodes);
            let fire: f32 = cloth.clone().map(|n| n.patch.output.flame_w).sum();
            let wet: f32 = cloth.map(|n| n.patch.water_kg).sum();
            let faces: usize = lab.panels.iter().map(|p| p.cloth.triangles().count()).sum();
            println!(
                "camp t={i} aim={hit} wood={wood:.0}W {heat:.1}C textile={fire:.0}W {wet:.5}kg triangles={faces} vapor={} sparks={} liquid_err={:.5}g cost={:.3}ms",
                lab.air.gas.len(),
                lab.air.sparks.len(),
                lab.water_error_kg() * 1e3,
                s.materials_ms
            );
            let salt: f32 = lab
                .panels
                .iter()
                .flat_map(|p| &p.cloth.nodes)
                .map(|p| p.patch.salt_kg)
                .sum();
            let residue = sim.coast.as_ref().unwrap().water.residue_error_kg() * 1000.;
            let wet_logs: f64 = lab.logs.iter().map(|l| l.water_kg()).sum();
            println!(
                "circuit t={i} {} {:.3}l bound_salt={:.3}g log_water={wet_logs:.5}kg oil_to_tank={:.5}kg surge_in={:.5}kg spill={:.5}kg err={:.5}g tracer_err={:.5}g",
                lab.nozzle_name(),
                lab.nozzle_litres(),
                salt * 1000.,
                lab.budget.to_tanks_kg.z,
                lab.flood_kg,
                lab.overflow_kg,
                lab.liquid_error_kg().abs().max_element() * 1e3,
                residue.abs().max_element()
            );
        }
        if take.is_some() && (i % 15 == 0 || i + 1 == ticks + warmup) {
            let h = &sim.coast.as_ref().unwrap().hand;
            let g = &sim.coast.as_ref().unwrap().grains;
            if g.dug_m3 > 0. {
                println!(
                    "balance {} hand={:.3} l packets={} coat_count={} stuck={:.4} l washed={:.4} l deposited={:.3} l into_water={:.3} l residual={:.3} ml",
                    i,
                    g.hand_m3 * 1000.,
                    g.falling.len(),
                    g.coats.len(),
                    g.stuck_m3 * 1e3,
                    g.washed_m3 * 1e3,
                    g.returned_m3 * 1e3,
                    g.suspended_m3 * 1e3,
                    g.residual_m3() * 1e6
                );
            }
            let c = sim.body_state(2).unwrap();
            let center = xsource::Vec2::new(-0.74, -3.22);
            let dent =
                coast::beach_height(center) - sim.coast.as_ref().unwrap().ground.elevation(center);
            println!(
                "t={} focus={:?} hold={:?} kg={:.2} rock={:.3?} v={:.1} dent={:.3} camera={:.1?} yaw={:.1} pitch={:.1}",
                i,
                h.focus.map(|p| p.entity),
                h.grip,
                h.weight_kg,
                c.center_m.to_array(),
                c.velocity_mps.length(),
                dent,
                sim.camera(63.).pos.to_array(),
                sim.yaw,
                sim.pitch
            );
        }
        let water = &sim.coast.as_ref().unwrap().water;
        wettest = wettest.max(water.sample(xsource::Vec2::new(-4.3, -4.05)).depth);
        if args.iter().any(|a| a == "--trace") && (i < 2 || (i + 1) % 15 == 0) {
            let coast = sim.coast.as_ref().unwrap();
            let mut rows: Vec<_> = sim.body_states().collect();
            rows.sort_by(|a, b| {
                b.velocity_mps
                    .length_squared()
                    .total_cmp(&a.velocity_mps.length_squared())
            });
            for b in rows.iter().take(4) {
                let e = &scene.entities[b.entity];
                let bed = coast.ground.elevation(b.center_m.truncate());
                println!(
                    "{} {} {:?} {:+.2}kg pos={:.2?} above={:+.3} vel={:.3?} spin={:.1}m",
                    i + 1,
                    e.name,
                    b.collider,
                    b.mass_kg,
                    b.center_m.to_array(),
                    b.center_m.z - bed,
                    b.velocity_mps.to_array(),
                    b.angular_velocity_rad_s.length()
                );
            }
        }
        let top = sim
            .body_states()
            .map(|b| b.velocity_mps.length())
            .fold(0., f32::max);
        if i < 4 || (i + 1) % 60 == 0 {
            let b = sim.coast.as_ref().unwrap();
            println!(
                "tick={} full={:.3} bodies={:.3} narrow={:.3} bed={:.3} active={} contacts={} top_mps={top:.3} volume_error_l={:.6}",
                i + 1,
                s.simulation_ms,
                s.bodies_ms,
                s.narrow_phase_ms,
                s.ground_ms,
                s.active_bodies,
                s.contacts,
                b.ground.volume_error() * 1e3
            );
        }
        anyhow::ensure!(
            sim.body_states().all(|b| b.center_m.is_finite()
                && b.center_m.z.abs() < 15.
                && b.velocity_mps.is_finite()
                && b.angular_velocity_rad_s.is_finite()),
            "Неустойчивое тело на шаге {i}"
        );
        if i >= warmup {
            measurements.push(s.simulation_ms);
            for (dst, sample) in totals.iter_mut().zip([
                s.simulation_ms,
                s.bodies_ms,
                s.narrow_phase_ms,
                s.solver_ms,
                s.ccd_ms,
                s.ground_ms,
                s.broad_phase_ms,
                s.water_ms,
            ]) {
                *dst += sample / ticks as f64;
            }
        }
    }
    measurements.sort_by(f64::total_cmp);
    let [full, body, narrow, solver, ccd, bed, broad, water_ms] = totals;
    let sea = &sim.coast.as_ref().unwrap().water;
    println!(
        "water_ms={water_ms:.4} wettest_start_m={wettest:.3} water_m3={:.3} infiltration_m3={:.4} exchange_m3={:.4} residual_l={:.5} sediment_l={:.3}",
        sea.water_m3(),
        sea.infiltration_m3(),
        sea.ocean_exchange_m3(),
        sea.mass_error_m3() * 1000.,
        sea.suspended_m3() * 1000.
    );
    let centile = |p: usize| measurements[(measurements.len() - 1) * p / 100];
    println!(
        "CPU ms/tick mean={full:.4} p50={:.4} p95={:.4} p99={:.4} max={:.4} rigid={body:.4} broad={broad:.4} narrow={narrow:.4} solver={solver:.4} ccd={ccd:.4} sand={bed:.4}",
        centile(50),
        centile(95),
        centile(99),
        centile(100)
    );
    Ok(())
}

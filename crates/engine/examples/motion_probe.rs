//! Replay the laboratory shot without a window or graphics adapter.
use anyhow::{Context, Result, ensure};
use xsource::{
    Vec3,
    sim::{
        FIXED_STEP, PlayerInput, Simulation, TICK_HZ,
        motion::{self, CHEST, HEAD, Phase},
    },
};

fn main() -> Result<()> {
    let mut impulses = std::env::args()
        .skip(1)
        .map(|s| s.parse::<f32>().context("Ожидается импульс в Н·с"))
        .collect::<Result<Vec<_>>>()?;
    if impulses.is_empty() {
        impulses = vec![0., 42., 185.];
    }
    for strength in impulses {
        ensure!(
            strength.is_finite() && strength >= 0.,
            "Задайте конечный неотрицательный импульс"
        );
        let mut scene = motion::test_scene();
        let mut sim = Simulation::start(&scene);
        let ids = sim.motion_states().next().context("Нет манекена")?.entities;
        let mut prior = None;
        let mut hand = None;
        let mut head = None;
        println!("\nТолчок в грудь {strength} Н·с, после 24 тактов при {TICK_HZ} Гц");
        println!("  такт    время   фаза             центр масс, м       скорость      опора Л/П");
        for i in 0..6 * TICK_HZ {
            if i == 24 {
                let j = Vec3::new(-1., 0.18, 0.).normalize() * strength;
                ensure!(
                    sim.apply_impulse(ids[CHEST], j),
                    "Физика отклонила импульс {strength} Н·с"
                );
            }
            let input = PlayerInput {
                yaw: sim.yaw,
                pitch: sim.pitch,
                ..Default::default()
            };
            sim.step(&mut scene, input, FIXED_STEP);
            let st = sim.motion_states().next().context("Потерян манекен")?;
            for e in sim.contacts() {
                if e.normal.z < 0.6 || e.impulse_ns.z < 0.1 {
                    continue;
                }
                if [ids[5], ids[11]].contains(&e.entity) {
                    hand.get_or_insert(sim.tick_count());
                }
                if e.entity == ids[HEAD] {
                    head.get_or_insert(sim.tick_count());
                }
            }
            if prior != Some(st.phase) || i == 23 || i + 1 == 6 * TICK_HZ {
                let phase = match st.phase {
                    Phase::Walking => "Ходьба",
                    Phase::Balancing => "Равновесие",
                    Phase::Staggering => "Шаг",
                    Phase::Bracing => "Защита",
                    Phase::Fallen => "На полу",
                    Phase::Recovering => "Подъём",
                };
                let [x, y, z] = st.center_m.to_array();
                let [left, right] = st.supported_feet.map(|b| if b { "да" } else { "нет" });
                println!(
                    "{:6}  {:>5.2} с   {phase:12}  {x:>6.2} {y:>6.2} {z:>6.2}    {:>5.2} м/с     {left}/{right}",
                    i + 1,
                    (i + 1) as f32 * FIXED_STEP,
                    st.velocity_mps.length()
                );
                prior = Some(st.phase);
            }
        }
        let label = |tick: Option<u64>| tick.map_or_else(|| "нет".into(), |x| x.to_string());
        println!(
            "Первый контакт с полом в тактах, кисть {}, голова {}",
            label(hand),
            label(head)
        );
    }
    Ok(())
}

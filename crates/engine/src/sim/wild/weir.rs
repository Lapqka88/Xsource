//! Reproducible river experiment. Move local sediment through the normal
//! excavation and dumping paths, then leave the earthwork to the solver.
use super::*;
use crate::coast::EarthLoad;
use anyhow::{Result, ensure};

impl Simulation {
    pub fn river_bank(&mut self) -> Result<Vec2> {
        let w = self
            .wilderness
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("Для опыта нужна долина"))?;
        let x = 0.;
        let channel = w.world.config.channel(x);
        let middle = Vec2::new(x, channel.y);
        let eye = (middle + Vec2::new(-2.9, -3.1)).extend(channel.level + 3.05);
        let feet = eye - Vec3::Z * to_meters(self.eye_height);
        self.player_pos = to_hammer(feet);
        self.player_vel = Vec3::ZERO;
        self.noclip = true;
        self.grounded = false;
        self.clock.previous_eye = None;
        let aim = middle.extend(channel.level + 0.06) - eye;
        self.yaw = aim.y.atan2(aim.x).to_degrees();
        self.pitch = (-aim.z).atan2(aim.truncate().length()).to_degrees();
        w.stream(&mut self.rigids, feet);
        // Centre the simulation, so both river banks participate.
        w.shift_shore(middle.extend(channel.level), true);
        w.sync_shore(&mut self.rigids);
        Ok(middle)
    }

    pub fn build_weir(&mut self) -> Result<f64> {
        let middle = self.river_bank()?;
        let w = self.wilderness.as_mut().unwrap();
        let s = w
            .shore
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("Нет активного русла"))?;
        let origin = s.local(middle);
        let level = w.world.config.channel(middle.x).level - s.origin.z;
        ensure!(
            s.water.sample(origin).depth > 0.06,
            "Для насыпи нужен участок с течением"
        );
        let mut stock = EarthLoad::default();
        let mut moved = 0.;
        let mut pit = 0;
        // Dredge just upstream and leave a low spillway in the ridge.
        for pass in 0..9 {
            for j in -30..=30 {
                let offset = j as f32 * 0.19;
                let p = origin + Vec2::new(0.14 * (offset * 1.6).sin(), offset);
                let crest = level + 0.32 - 0.19 * (-(offset / 0.51).powi(2)).exp();
                let missing = crest - s.ground.elevation(p);
                if missing < 0.01 {
                    continue;
                }
                if stock.volume_m3() < 0.022 && pit < 72 {
                    let q = origin
                        + Vec2::new(
                            2.8 + (pit / 12) as f32 * 0.83,
                            (pit % 12) as f32 * 0.78 - 4.2,
                        );
                    let z = s.ground.elevation(q);
                    s.ground.excavate(q.extend(z + 0.04), 0.415, &mut stock);
                    pit += 1;
                }
                let width = 0.84 - pass as f32 * 0.051;
                moved += s.ground.pour_earth(
                    p,
                    width,
                    &mut stock,
                    0.023f64.min(f64::from(missing) * 0.086),
                );
            }
        }
        // Return any surplus to the excavation without discarding mass.
        for k in 0..24 {
            let left = stock.volume_m3();
            if left < 1e-9 {
                break;
            }
            let p = origin + Vec2::new(2.8, (k % 12) as f32 * 0.78 - 4.2);
            s.ground.pour_earth(p, 0.49, &mut stock, left);
        }
        ensure!(
            stock.volume_m3() < 1e-7 && moved > 0.,
            "Не удалось распределить грунт"
        );
        s.tracked = true;
        w.sync_shore(&mut self.rigids);
        Ok(moved)
    }
}

//! Shared argument selection and replay for the two physical character scenes.
use anyhow::{Context, Result, ensure};
use xsource::{
    Scene, Vec3,
    sim::{FIXED_STEP, PlayerInput, Simulation, TICK_HZ, motion},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lab {
    Mannequin,
    Walk,
}

impl Lab {
    pub fn scene(self) -> Scene {
        match self {
            Self::Mannequin => motion::test_scene(),
            Self::Walk => motion::walk_scene(),
        }
    }

    fn impulse(self, strength: f32) -> (u64, Vec3) {
        let hz = u64::from(TICK_HZ);
        match self {
            Self::Mannequin => (hz * 2 / 5, Vec3::new(-1., 0.18, 0.).normalize() * strength),
            Self::Walk => (hz * 3 / 2, Vec3::Y * strength),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct MotionArgs {
    pub lab: Option<Lab>,
    pub shove: Option<f32>,
}

impl MotionArgs {
    pub fn parse(&mut self, arg: &str, value: &mut impl FnMut() -> Result<String>) -> Result<bool> {
        let lab = match arg {
            "--motion" => Lab::Mannequin,
            "--walk" => Lab::Walk,
            "--shove" => {
                let v: f32 = value()?.parse().context("Ожидается импульс в Н·с")?;
                ensure!(
                    v.is_finite() && v >= 0.,
                    "Импульс --shove должен быть конечным и неотрицательным"
                );
                self.shove = Some(v);
                return Ok(true);
            }
            _ => return Ok(false),
        };
        ensure!(
            self.lab.is_none_or(|current| current == lab),
            "Выберите один стенд — --walk или --motion"
        );
        self.lab = Some(lab);
        Ok(true)
    }

    // One absolute timeline shared by images, movies and paused UI captures.
    // Seeking past the shove must never schedule a second one during recording.
    pub fn advance(self, scene: &mut Scene, sim: &mut Simulation) -> Result<()> {
        if let (Some(lab), Some(strength)) = (self.lab, self.shove) {
            let (tick, impulse) = lab.impulse(strength);
            if sim.tick_count() == tick {
                let state = sim
                    .motion_states()
                    .next()
                    .context("На стенде нет физического персонажа")?;
                ensure!(
                    sim.apply_impulse(state.entities[motion::CHEST], impulse),
                    "Не удалось приложить импульс {strength} Н·с к груди персонажа"
                );
            }
        }
        let input = PlayerInput {
            yaw: sim.yaw,
            pitch: sim.pitch,
            ..Default::default()
        };
        sim.step(scene, input, FIXED_STEP);
        Ok(())
    }

    pub fn seek(self, scene: &mut Scene, sim: &mut Simulation, seconds: f32) -> Result<()> {
        let target = (seconds / FIXED_STEP).round() as u64;
        for _ in sim.tick_count()..target {
            self.advance(scene, sim)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_scenes_and_finite_impulse() {
        let mut args = MotionArgs::default();
        assert!(args.parse("--walk", &mut || unreachable!()).unwrap());
        assert!(args.parse("--motion", &mut || unreachable!()).is_err());
        assert!(args.parse("--shove", &mut || Ok("NaN".into())).is_err());
        assert!(args.parse("--shove", &mut || Ok("-4".into())).is_err());
        assert_eq!(Lab::Walk.impulse(50.), (90, Vec3::Y * 50.));
    }
}

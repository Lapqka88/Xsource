//! Fronts move on the fixed clock. A change of wind affects the next
//! displacement of the air, never the displacement already accumulated.
use super::FIXED_STEP;
use crate::{
    Kind, Scene, Vec2, Vec3, Vec4,
    wild::{Landscape, hash, unit},
};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weather {
    #[default]
    Clear,
    Mist,
    Rain,
    Thunder,
}
impl Weather {
    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "Ясно",
            Self::Mist => "Туман",
            Self::Rain => "Дождь",
            Self::Thunder => "Гроза",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Clear => Self::Mist,
            Self::Mist => Self::Rain,
            Self::Rain => Self::Thunder,
            Self::Thunder => Self::Clear,
        }
    }
    pub fn rain(self) -> f32 {
        match self {
            Self::Rain => 0.62,
            Self::Thunder => 1.,
            _ => 0.,
        }
    }
    pub fn wind(self) -> Vec2 {
        Vec2::new(0.86, 0.51)
            * match self {
                Self::Clear => 2.1,
                Self::Mist => 0.73,
                Self::Rain => 4.8,
                Self::Thunder => 10.5,
            }
    }
}

impl std::str::FromStr for Weather {
    type Err = &'static str;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|mode| s.eq_ignore_ascii_case(mode.key()))
            .ok_or("Укажите погоду clear, mist, rain или thunder")
    }
}
const KEY: &str = "xsource_weather";
impl Weather {
    pub const ALL: [Self; 4] = [Self::Clear, Self::Mist, Self::Rain, Self::Thunder];
    pub fn key(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Mist => "mist",
            Self::Rain => "rain",
            Self::Thunder => "thunder",
        }
    }
    pub fn from_scene(scene: &Scene) -> Self {
        scene
            .entities
            .iter()
            .find(|e| e.kind == Kind::World && e.property("xsource_world").is_some())
            .and_then(|e| e.property(KEY)?.parse().ok())
            .unwrap_or_default()
    }
    /// Only the start conditions belong to the map. A play checkpoint
    /// includes the actual air column, its motion and the current flash.
    pub fn apply(self, scene: &mut Scene) {
        if let Some(e) = scene
            .entities
            .iter_mut()
            .find(|e| e.kind == Kind::World && e.property("xsource_world").is_some())
        {
            e.properties
                .retain(|(key, _)| !key.eq_ignore_ascii_case(KEY));
            if self != Self::Clear {
                e.properties.push((KEY.into(), self.key().into()));
            }
        }
    }
    // Ground fog, precipitation, charge and extra cloud cover.
    fn column(self) -> Vec4 {
        match self {
            Self::Clear => Vec4::ZERO,
            Self::Mist => Vec4::new(1., 0., 0., 0.38),
            Self::Rain => Vec4::new(0.19, self.rain(), 0., 0.81),
            Self::Thunder => Vec4::new(0.24, self.rain(), 1., 1.),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lightning {
    pub foot: Vec3,
    pub seed: u32,
    pub age: f32,
}
impl Lightning {
    /// One pulse with a slow decay, including the diffuse afterglow.
    pub fn strength(&self) -> f32 {
        let t = self.age;
        (t * 16.).min(1.) * (-(t - 0.0625).max(0.) * 7.8).exp()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Atmosphere {
    pub lightning: Option<Lightning>,
    origin: Vec4,
    column: Vec4,
    target: Weather,
    progress: f32,
    start_wind: Vec2,
    breeze: Vec2,
    distance: glam::DVec2,
    countdown: f32,
    serial: u32,
}
impl Atmosphere {
    pub fn new(mode: Weather, seed: u32) -> Self {
        Self {
            lightning: None,
            origin: mode.column(),
            column: mode.column(),
            target: mode,
            progress: 1.,
            start_wind: mode.wind(),
            breeze: mode.wind(),
            distance: glam::DVec2::ZERO,
            countdown: 2. + unit(hash(seed, 0, 9)) * 1.5,
            serial: 0,
        }
    }
    pub fn mist(&self) -> f32 {
        self.column.x
    }
    pub fn rain(&self) -> f32 {
        self.column.y
    }
    pub fn storm(&self) -> f32 {
        self.column.z
    }
    pub fn cloud_cover(&self) -> f32 {
        self.column.w
    }
    pub fn progress(&self) -> f32 {
        self.progress
    }
    /// Integrated ground wind in metres, shared by rain and cloud layers.
    pub fn drift(&self) -> Vec2 {
        self.distance.as_vec2()
    }
    pub fn rainfall_m_per_s(&self) -> f32 {
        self.rain() * 0.000024
    }
    fn advance(&mut self, mode: Weather, wind: &mut Vec2, gust: f32) {
        if mode != self.target {
            self.origin = self.column;
            self.start_wind = self.breeze;
            self.target = mode;
            self.progress = 0.;
        }
        let dt = FIXED_STEP;
        self.progress = (self.progress + dt / 7.).min(1.);
        let u = self.progress;
        let mix = u * u * (3. - 2. * u);
        self.column = self.origin.lerp(mode.column(), mix);
        self.breeze = self.start_wind.lerp(mode.wind(), mix);
        let before = *wind;
        *wind = wind.lerp(self.breeze * gust, 0.03);
        self.distance += (before + *wind).as_dvec2() * (0.5 * dt as f64);
        if let Some(strike) = &mut self.lightning {
            strike.age += dt;
            if strike.age > 10. {
                self.lightning = None;
            }
        }
    }
    pub(super) fn step(
        &mut self,
        mode: Weather,
        wind: &mut Vec2,
        gust: f32,
        world: &Landscape,
        feet: Vec3,
    ) {
        self.advance(mode, wind, gust);
        if self.storm() < 0.75 {
            return;
        }
        self.countdown -= FIXED_STEP * self.storm();
        if self.countdown > 0. {
            return;
        }
        self.serial = self.serial.wrapping_add(1);
        let seed = hash(world.config.seed, self.serial as i32, 481);
        let sample = |i| unit(hash(seed, i, 73));
        let angle = (sample(0) - 0.25) * std::f32::consts::TAU;
        let bound = Vec2::splat(world.extent() - 1.);
        let offset = Vec2::from_angle(angle) * (410. + sample(1) * 1140.).min(world.extent() * 0.9);
        let center = feet.truncate().clamp(-bound, bound);
        let mut p = (center + offset).clamp(-bound, bound);
        if p.distance(center) < 280. {
            p = (center - offset).clamp(-bound, bound);
        }
        let ground = world.at(p);
        self.lightning = Some(Lightning {
            foot: p.extend(ground.h.max(ground.water)),
            seed,
            age: 0.,
        });
        self.countdown = 8. + sample(2) * 9.;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_front_midway_does_not_move_clouds_or_skip_precipitation() {
        let mut air = Atmosphere::new(Weather::Clear, 731);
        let mut wind = Weather::Clear.wind();
        for _ in 0..3600 {
            air.advance(Weather::Clear, &mut wind, 1.);
        }
        let p = air.drift();
        for _ in 0..210 {
            air.advance(Weather::Thunder, &mut wind, 1.);
        }
        assert!((air.rain() - 0.5).abs() < 0.001);
        assert!(p.distance(air.drift()) < 23.);
        let last = air.clone();
        let before = wind;
        air.advance(Weather::Clear, &mut wind, 2.8);
        assert!(air.rain() <= last.rain());
        assert!((air.rain() - last.rain()).abs() < 0.0001);
        assert!(
            (air.drift() - last.drift() - (wind + before) * (FIXED_STEP * 0.5)).length() < 0.0001
        );
        for _ in 0..422 {
            air.advance(Weather::Clear, &mut wind, 1.);
        }
        assert_eq!(air.rainfall_m_per_s(), 0.);
        assert_eq!(air.column, Vec4::ZERO);
    }

    #[test]
    fn storm_replays_the_same_pulse_at_the_ground_after_restore() {
        let map = Landscape::generate(crate::wild::Config {
            span: 1024,
            ..Default::default()
        })
        .unwrap();
        let mut air = Atmosphere::new(Weather::Thunder, 731);
        let mut wind = Weather::Thunder.wind();
        let mut trace = Vec::new();
        for i in 0..240 {
            air.step(Weather::Thunder, &mut wind, 1., &map, Vec3::ZERO);
            if let Some(b) = air.lightning.as_ref() {
                let ground = map.at(b.foot.truncate());
                assert_eq!(b.foot.z, ground.h.max(ground.water));
                trace.push((i, b.strength()));
            }
        }
        assert!(!trace.is_empty());
        assert!(trace.iter().filter(|(_, s)| *s > 0.81).count() <= 4);
        assert!(trace.iter().any(|(_, s)| *s > 0.9));
        let saved = (air.clone(), wind);
        let pulse = |mut a: Atmosphere, mut wind: Vec2| {
            for _ in 0..1080 {
                a.step(Weather::Thunder, &mut wind, 1., &map, Vec3::ZERO);
            }
            a
        };
        let second = pulse(air, wind);
        assert!(second.serial >= 2);
        assert_eq!(second, pulse(saved.0, saved.1));
    }
}

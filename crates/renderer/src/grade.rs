//! Output-referred camera controls shared by every resolve path, including
//! temporal super resolution. UI and CLI use the same bounds and defaults.
use super::Options;

#[repr(usize)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dial {
    Sharpness,
    Contrast,
    Saturation,
    Temperature,
    Gamma,
    Vignette,
    Grain,
    Occlusion,
    Shadows,
    Highlights,
    Tint,
    BloomThreshold,
    Exposure,
    Bloom,
    VolumeSteps,
    Refraction,
    ContactRadius,
    AirDensity,
}
use Dial::*;

#[derive(Clone, Copy)]
pub struct Control {
    pub id: Dial,
    pub key: &'static str,
    pub label: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}
impl Control {
    pub const fn new(
        id: Dial,
        key: &'static str,
        label: &'static str,
        min: f32,
        max: f32,
        default: f32,
    ) -> Self {
        Self {
            id,
            key,
            label,
            min,
            max,
            default,
        }
    }
    pub fn bound(&self, x: f32) -> f32 {
        if x.is_finite() {
            let value = x.clamp(self.min, self.max);
            if self.id == VolumeSteps {
                value.round()
            } else {
                value
            }
        } else {
            self.default
        }
    }
}
pub const CONTROLS: [Control; 18] = [
    Control::new(Sharpness, "sharpness", "Резкость", 0., 1.5, 0.22),
    Control::new(Contrast, "contrast", "Контраст", 0.5, 1.6, 1.),
    Control::new(Saturation, "saturation", "Насыщенность", 0., 1.8, 1.),
    Control::new(Temperature, "temperature", "Температура", -1., 1., 0.),
    Control::new(Gamma, "gamma", "Гамма", 0.65, 1.6, 1.),
    Control::new(Vignette, "vignette", "Виньетка", 0., 1., 0.19),
    Control::new(Grain, "grain", "Зерно", 0., 1., 0.),
    Control::new(Occlusion, "occlusion", "Сила SSAO", 0., 1.6, 1.),
    Control::new(Shadows, "lift", "Тени", -1., 1., 0.),
    Control::new(Highlights, "highlights", "Света", -1., 1., 0.),
    Control::new(Tint, "tint", "Оттенок", -1., 1., 0.),
    Control::new(
        BloomThreshold,
        "bloom-threshold",
        "Порог свечения",
        0.08,
        3.,
        0.55,
    ),
    Control::new(Exposure, "exposure", "Экспозиция", 0.05, 10., 1.),
    Control::new(Bloom, "bloom", "Свечение", 0., 0.5, 0.12),
    Control::new(VolumeSteps, "volume-steps", "Шаги в дыме", 4., 24., 10.),
    Control::new(Refraction, "refraction", "Марево", 0., 2., 1.),
    Control::new(ContactRadius, "contact-radius", "Радиус SSAO", 0.4, 2., 1.),
    Control::new(AirDensity, "air-density", "Дымка в долине", 0.3, 2., 1.),
];
impl Dial {
    pub fn info(self) -> &'static Control {
        &CONTROLS[self as usize]
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorGrade([f32; 18]);
impl Default for ColorGrade {
    fn default() -> Self {
        Self(std::array::from_fn(|i| CONTROLS[i].default))
    }
}
impl Options {
    pub fn dial(&self, id: Dial) -> f32 {
        id.info().bound(match id {
            Exposure => self.exposure,
            Bloom => self.bloom,
            _ => self.grade.0[id as usize],
        })
    }
    pub fn adjust(&mut self, id: Dial, value: f32) {
        let v = id.info().bound(value);
        match id {
            Exposure => self.exposure = v,
            Bloom => self.bloom = v,
            _ => self.grade.0[id as usize] = v,
        }
    }
    pub(super) fn grading(self) -> [[f32; 4]; 3] {
        std::array::from_fn(|i| std::array::from_fn(|j| self.dial(CONTROLS[i * 4 + j].id)))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changes_before_reconstruction_cut_history_but_post_grade_does_not() {
        use xsource::sim::Weather;
        let mut o = Options::default();
        o.adjust(VolumeSteps, 11.7);
        assert_eq!(o.dial(VolumeSteps), 12.);
        let first = o.history_settings(Some(Weather::Clear));
        o.adjust(Dial::Gamma, 1.07);
        assert!(first == o.history_settings(Some(Weather::Clear)));
        assert!(first != o.history_settings(Some(Weather::Rain)));
        o.adjust(Dial::ContactRadius, 1.7);
        assert!(first != o.history_settings(Some(Weather::Clear)));
        o.adjust(Dial::ContactRadius, 1.);
        o.path_tracing = true;
        assert!(first != o.history_settings(Some(Weather::Clear)));
    }
    #[test]
    fn color_defaults_and_bounds_are_shared_by_the_ui_and_uniform() {
        let mut o = Options::default();
        for (i, c) in CONTROLS.iter().enumerate() {
            assert_eq!(i, c.id as usize);
            assert_eq!(o.dial(c.id), c.default);
            o.adjust(c.id, c.max + 10.);
            assert_eq!(o.dial(c.id), c.max);
            if i < 12 {
                assert_eq!(o.grading()[i / 4][i % 4], c.max);
            }
            o.adjust(c.id, f32::NAN);
            assert_eq!(o.dial(c.id), c.default);
        }
    }
}

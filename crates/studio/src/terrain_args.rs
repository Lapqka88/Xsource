//! Shared Studio and Player arguments for a procedural outdoor scene.
use anyhow::{Result, ensure};
use xsource::{
    Scene,
    wild::{Config, Landmark},
};
#[derive(Clone, Default)]
pub(crate) struct TerrainArgs {
    pub enabled: bool,
    params: Config,
    weather: xsource::sim::Weather,
    start: Landmark,
    point: Option<xsource::Vec2>,
}
impl TerrainArgs {
    pub fn parse(&mut self, flag: &str, mut value: impl FnMut() -> Result<String>) -> Result<bool> {
        match flag {
            "--forest" | "--world" => {}
            "--seed" => self.params.seed = value()?.parse()?,
            "--valley5" => self.params.layout = xsource::wild::Layout::Glades,
            "--span" => self.params.span = value()?.parse()?,
            "--density" => self.params.density = value()?.parse()?,
            "--relief" => self.params.relief = value()?.parse()?,
            "--point" => {
                self.point = Some(xsource::Vec2::new(value()?.parse()?, value()?.parse()?))
            }
            "--weather" => self.weather = value()?.parse().map_err(anyhow::Error::msg)?,
            "--start" => self.start = value()?.parse().map_err(anyhow::Error::msg)?,
            _ => return Ok(false),
        }
        self.enabled = true;
        Ok(true)
    }
    pub fn generate(&self, incompatible: bool) -> Result<Scene> {
        ensure!(
            !incompatible,
            "Параметры генератора --forest несовместимы с --camp, --coast и файлом уровня"
        );
        let mut scene = match self.point {
            Some(p) => self.params.survey(p),
            None => self.params.scene(self.start),
        }
        .map_err(anyhow::Error::msg)?;
        self.weather.apply(&mut scene);
        Ok(scene)
    }
}

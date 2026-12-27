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
    start: Landmark,
}
impl TerrainArgs {
    pub fn parse(&mut self, flag: &str, mut value: impl FnMut() -> Result<String>) -> Result<bool> {
        match flag {
            "--forest" | "--world" => {}
            "--seed" => self.params.seed = value()?.parse()?,
            "--span" => self.params.span = value()?.parse()?,
            "--density" => self.params.density = value()?.parse()?,
            "--relief" => self.params.relief = value()?.parse()?,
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
        self.params.scene(self.start).map_err(anyhow::Error::msg)
    }
}

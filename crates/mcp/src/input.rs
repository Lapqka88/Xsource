//! The wire format uses metres, not the editor's native Hammer units.
//! Never accept filenames, program names or raw engine commands in tool input.
use rmcp::schemars;
use serde::Deserialize;

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Empty {}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Demo,
    Chamber,
    Beach,
    Camp,
    Forest,
    Motion,
    Walk,
    Local,
    Copy,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    Valley1,
    Valley2,
    Valley3,
    Valley4,
    Valley5,
    Valley6,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Open {
    /// Встроенная сцена (включая стенды motion и walk), локальный файл из --scene или сохранённая копия.
    pub source: Source,
    /// Номер из scene_save, только для copy.
    pub copy_id: Option<u32>,
    /// Вариант расстановки, по умолчанию valley6. Параметры карты доступны только для forest.
    pub layout: Option<Layout>,
    /// Зерно генератора. По умолчанию 731.
    pub seed: Option<u32>,
    /// Сторона в метрах. Допустимы 1024, 2048, 4096 или 8192.
    pub span_m: Option<u32>,
    /// Густота леса от 0 до 1,6.
    #[schemars(range(min = 0, max = 1.6))]
    pub density: Option<f32>,
    /// Высота рельефа относительно обычной, от 0,5 до 1,8.
    #[schemars(range(min = 0.5, max = 1.8))]
    pub relief: Option<f32>,
    /// Начальная точка и камера. Варианты forest, river, meadow, beach, ridge, snow, vista, surf, trail, field.
    pub landmark: Option<String>,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Objects {
    /// Только сущность с данным индексом.
    pub id: Option<usize>,
    /// Часть имени или типа без учёта регистра.
    pub filter: Option<String>,
    /// Пропустить указанное число совпадений.
    pub offset: Option<usize>,
    /// От 1 до 100 совпадений.
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    /// Индекс сущности из object_list. Деревья генератора учитываются отдельно.
    pub id: usize,
    /// Абсолютные координаты X, Y, Z в метрах.
    pub position_m: Option<[f32; 3]>,
    /// Наклон, азимут и крен в градусах.
    pub angles_deg: Option<[f32; 3]>,
    /// Масштаб локального меша по трём осям. Для единичного куба это размеры в единицах Hammer.
    pub scale: Option<[f32; 3]>,
    pub hidden: Option<bool>,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct View {
    /// Закладка долины. Меняет камеру, точка старта игрока остаётся на месте.
    pub landmark: Option<String>,
    /// Координаты камеры в метрах. Вместо landmark.
    pub position_m: Option<[f32; 3]>,
    /// Направить камеру на точку. Вместо углов.
    pub target_m: Option<[f32; 3]>,
    pub yaw_deg: Option<f32>,
    /// Положительный наклон направляет камеру вниз.
    #[schemars(range(min = -89.9, max = 89.9))]
    pub pitch_deg: Option<f32>,
    #[schemars(range(min = 15, max = 110))]
    pub fov_deg: Option<f32>,
    /// Угол солнца над горизонтом.
    #[schemars(range(min = -8, max = 85))]
    pub sun_deg: Option<f32>,
    /// Начальная погода в долине. Варианты clear, mist, rain, thunder.
    pub weather: Option<String>,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    /// Координаты X и Y. По умолчанию под камерой.
    pub xy_m: Option<[f32; 2]>,
    /// Радиус поиска деревьев, кустов и камней. По умолчанию 8 м.
    #[schemars(range(min = 0, max = 64))]
    pub radius_m: Option<f32>,
    /// Сколько ближайших объектов вернуть, по умолчанию 12.
    #[schemars(range(min = 0, max = 64))]
    pub limit: Option<usize>,
    /// Оставить только объект с этим идентификатором в заданном радиусе.
    pub object_id: Option<u32>,
    /// Ограничить выборку деревьями.
    #[serde(default)]
    pub trees_only: bool,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    #[default]
    None,
    Jump,
    Interact,
    StrongShove,
    ToggleWalk,
    ToggleRun,
    Grab,
    Scoop,
    Release,
    Throw,
    Surge,
    Push,
    Press,
    Scrape,
    Strike,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// Число фиксированных шагов. Первый вызов запускает отдельную копию для игры.
    #[schemars(range(min = 1, max = 300))]
    pub ticks: u32,
    /// Движение вперёд. От −1 до 1.
    #[schemars(range(min = -1, max = 1))]
    #[serde(default)]
    pub forward: f32,
    /// Движение вправо. От −1 до 1.
    #[schemars(range(min = -1, max = 1))]
    #[serde(default)]
    pub right: f32,
    pub yaw_deg: Option<f32>,
    #[schemars(range(min = -89.9, max = 89.9))]
    pub pitch_deg: Option<f32>,
    /// На стендах motion и walk наведитесь на персонажа и выберите interact для толчка или strong_shove для сильного толчка. На walk доступны toggle_walk и toggle_run.
    /// Волна surge доступна на пляже и в активной области воды.
    #[serde(default)]
    pub action: Action,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Render {
    /// Ширина PNG в пикселях. По умолчанию 960.
    #[schemars(range(min = 320, max = 1440))]
    pub width: Option<u32>,
    /// Высота PNG в пикселях. По умолчанию 540.
    #[schemars(range(min = 180, max = 900))]
    pub height: Option<u32>,
    /// Реконструкция off, native, quality, balanced, performance, fsr, dlss или dlaa.
    pub upscale: Option<String>,
    /// В игре использовать сохранённую камеру вместо глаз игрока.
    #[serde(default)]
    pub editor_camera: bool,
}

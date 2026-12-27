//! Select a real mesh per habitat from a stable id. Both the rigid body and
//! the viewport use the same local axes, root position, mesh and dimensions.
use super::{Collection, Landscape, Object, Species};
use crate::{Quat, Vec3};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Model {
    RockMossSet01 = 0,
    DeadTreeTrunk = 1,
    DeadTreeTrunk02 = 2,
    TreeStump02 = 3,
    Boulder01 = 4,
    RockMossSet02 = 5,
    Dandelion01 = 6,
    DryBranchesMedium01 = 7,
    Rock07 = 8,
    Rock09 = 9,
    BarkDebris01 = 10,
    Celandine01 = 11,
    CheiridopsisSucculent = 12,
    CoastLandRocks02 = 13,
    CoastLandRocks03 = 14,
    CoastLandRocks04 = 15,
    CoastRocks01 = 16,
    CoastRocks02 = 17,
    CoastRocks03 = 18,
    CoastRocks05 = 19,
    CoastalCliff01 = 20,
    CoastalCliff02 = 21,
    CoastalCliff04 = 22,
    CrystallineIceplant = 23,
    DeadQuiverBranch01 = 24,
    DeadQuiverBranch02 = 25,
    DeadQuiverTrunk = 26,
    DideltaSpinosa = 27,
    DryQuiverLeaf = 28,
    FlowerEmpodium = 29,
    FlowerGazania = 30,
    FlowerHeliophila = 31,
    FlowerStinkkruid = 32,
    FlowerUrsinia = 33,
    GrassBermuda01 = 34,
    LambisShell = 35,
    LeipoldtiaSchultzei = 36,
    Moss01 = 37,
    NamaqualandBoulder02 = 38,
    NamaqualandBoulder03 = 39,
    NamaqualandBoulder04 = 40,
    NamaqualandBoulder05 = 41,
    NamaqualandBoulder06 = 42,
    NamaqualandBoulders01 = 43,
    NamaqualandCliff01 = 44,
    NamaqualandCliff02 = 45,
    NamaqualandRocks01 = 46,
    NamaqualandStones01 = 47,
    NettlePlant = 48,
    OthonnaCerarioides = 49,
    PeriwinklePlant = 50,
    QuiverTree02 = 51,
    RockFace01 = 52,
    RockFace02 = 53,
    RootCluster01 = 54,
    RootCluster02 = 55,
    SandRocksSmall01 = 56,
    SearsiaBurchellii = 57,
    SearsiaLucida = 58,
    Shrub02 = 59,
    Shrub03 = 60,
    Shrub04 = 61,
    ShrubSorrel01 = 62,
    SingleRoot = 63,
    Stone01 = 64,
    WeedPlant02 = 65,
    WildRooibosBush = 66,
    TreeSmall02 = 67,
    FirSapling = 68,
    FirSaplingMedium = 69,
    PineSaplingSmall = 70,
    IslandTree01 = 71,
    IslandTree02 = 72,
    IslandTree03 = 73,
    JacarandaTree = 74,
    QuiverTree01 = 75,
    PineRoots = 76,
    Fern02 = 77,
    GrassMedium01 = 78,
    GrassMedium02 = 79,
    Shrub01 = 80,
    TreeStump01 = 81,
}
impl Collection {
    pub fn variant(&self, source: Model, random: f32) -> usize {
        let r = &self.variants[source as usize];
        r.start + ((random * r.len() as f32) as usize).min(r.len() - 1)
    }
}
impl Object {
    pub fn model(self, world: &Landscape) -> Model {
        use Model::*;
        let s = world.at(self.pos.truncate());
        let r = self.random(350);
        let pick = |list: &[Model]| list[((list.len() as f32 * r) as usize).min(list.len() - 1)];
        let coast = s.h < 2.7;
        let arid = s.h < 6.2 && s.wet < 0.44;
        match self.kind {
            Species::Birch => TreeSmall02,
            Species::Oak if s.h < 5.7 => pick(&[IslandTree01, IslandTree02, IslandTree03]),
            Species::Oak if self.height > 13. && r > 0.34 => JacarandaTree,
            Species::Oak if self.random(434) < 0.34 => {
                pick(&[IslandTree01, IslandTree02, IslandTree03])
            }
            Species::Oak => TreeSmall02,
            Species::Fir => FirSaplingMedium,
            Species::Pine if self.height > 15.5 => FirSaplingMedium,
            Species::Pine => PineSaplingSmall,
            Species::Rock if coast && self.radius > 0.88 => pick(&[
                CoastalCliff01,
                CoastalCliff02,
                CoastalCliff04,
                CoastLandRocks02,
                CoastLandRocks03,
                CoastLandRocks04,
            ]),
            Species::Rock if coast => pick(&[
                CoastRocks01,
                CoastRocks02,
                CoastRocks03,
                CoastRocks05,
                SandRocksSmall01,
            ]),
            Species::Rock if s.rock > 0.55 && self.radius > 1.3 => pick(&[
                NamaqualandCliff01,
                NamaqualandCliff02,
                RockFace01,
                RockFace02,
            ]),
            Species::Rock if s.snow > 0.31 || s.rock > 0.39 || arid => pick(&[
                NamaqualandBoulder02,
                NamaqualandBoulder03,
                NamaqualandBoulder04,
                NamaqualandBoulder05,
                NamaqualandBoulder06,
                NamaqualandBoulders01,
                NamaqualandRocks01,
            ]),
            Species::Rock => pick(&[
                RockMossSet01,
                RockMossSet02,
                Boulder01,
                RockMossSet02,
                RockMossSet01,
            ]),
            Species::Pebble if coast && self.random(76) < 0.081 => LambisShell,
            Species::Pebble => pick(&[Stone01, Rock07, Rock09, NamaqualandStones01]),
            Species::Stump => pick(&[TreeStump01, TreeStump02]),
            Species::Driftwood if self.radius < 0.046 => pick(&[
                DryBranchesMedium01,
                SingleRoot,
                DeadQuiverBranch01,
                DeadQuiverBranch02,
            ]),
            Species::Driftwood if coast => pick(&[DeadTreeTrunk, DeadQuiverTrunk, DeadTreeTrunk02]),
            Species::Driftwood => pick(&[DeadTreeTrunk, DeadTreeTrunk02, DryBranchesMedium01]),
            Species::Shrub if arid => pick(&[
                QuiverTree01,
                QuiverTree02,
                OthonnaCerarioides,
                WildRooibosBush,
                DideltaSpinosa,
            ]),
            Species::Shrub if s.h > (if world.config.legacy() { 86. } else { 197. }) => pick(&[
                FirSapling,
                PineSaplingSmall,
                SearsiaBurchellii,
                Shrub02,
                FirSapling,
            ]),
            Species::Shrub if !world.config.legacy() && self.height > 1.73 => {
                pick(&[TreeSmall02, Shrub02, TreeSmall02, Shrub04])
            }
            Species::Shrub if !world.config.legacy() && self.height > 0.74 => {
                pick(&[Shrub01, Shrub02, Shrub03, TreeSmall02])
            }
            Species::Shrub if !world.config.legacy() => {
                pick(&[Fern02, NettlePlant, WeedPlant02, Shrub03, Fern02])
            }
            Species::Shrub if self.height > 0.95 => pick(&[
                SearsiaLucida,
                SearsiaBurchellii,
                WildRooibosBush,
                TreeSmall02,
            ]),
            Species::Shrub => pick(&[
                Shrub02,
                Shrub03,
                WeedPlant02,
                WildRooibosBush,
                Fern02,
                NettlePlant,
            ]),
        }
    }
    pub fn rest_pose(self, world: &Landscape) -> (Vec3, Quat) {
        let dir = Quat::from_rotation_z(self.yaw);
        let n = world.normal(self.pos.truncate());
        let turn = if self.kind.tree() {
            Quat::IDENTITY
        } else {
            Quat::from_rotation_arc(Vec3::Z, n)
        };
        let sink = match self.kind {
            Species::Rock if self.radius > 0.32 => self.height * 0.16,
            Species::Stump => 0.041,
            Species::Shrub => 0.015,
            _ => 0.,
        };
        (self.pos - Vec3::Z * sink, turn * dir)
    }
    pub fn model_scale(self, model: Model) -> Vec3 {
        let w = self.width;
        let h = self.height;
        let r = self.radius;
        match self.kind {
            Species::Rock | Species::Pebble => Vec3::new(r, w, h),
            Species::Driftwood => Vec3::new(h * 0.5, r, r * 2.),
            Species::Stump => Vec3::new(r * 2.1, r * 2.1, h),
            Species::Shrub => Vec3::splat(h),
            _ => {
                let radius_factor = match model {
                    Model::JacarandaTree => 0.61,
                    Model::TreeSmall02 => 0.44,
                    Model::FirSaplingMedium => 0.295,
                    Model::PineSaplingSmall => 0.37,
                    _ => 0.50,
                };
                let xy = w / radius_factor;
                Vec3::new(xy, xy, h)
            }
        }
    }
}

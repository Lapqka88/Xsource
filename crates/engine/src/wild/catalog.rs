//! Offline library layout. One source can have many independent meshes and
//! several PBR materials. Keep this table in sync with the habitat pack magic.
pub const LARGE_SCANS: usize = 24;
pub const SCANS: [(&str, u32); 91] = [
    ("rock_moss_set_01", 4096),
    ("rock_moss_set_02", 4096),
    ("boulder_01", 4096),
    ("dead_tree_trunk", 4096),
    ("dead_tree_trunk_02", 4096),
    ("tree_stump_02", 4096),
    ("dry_branches_medium_01", 4096),
    ("bark_debris_01", 4096),
    ("pine_roots_a", 4096),
    ("pine_roots_b", 4096),
    ("root_cluster_01", 4096),
    ("shrub_02", 4096),
    ("shrub_03", 4096),
    ("shrub_04", 4096),
    ("searsia_lucida", 4096),
    ("searsia_burchellii", 4096),
    ("tree_small_02", 4096),
    ("tree_small_02_branch", 4096),
    ("fir_sapling_medium_twigs", 4096),
    ("pine_sapling_small_twig", 4096),
    ("coast_rocks_02", 4096),
    ("coastal_cliff_01", 4096),
    ("rock_face_01", 4096),
    ("namaqualand_boulder_04", 4096),
    ("dandelion_01", 2048),
    ("rock_07", 2048),
    ("rock_09", 2048),
    ("celandine_01", 2048),
    ("cheiridopsis_succulent", 2048),
    ("coast_land_rocks_02", 2048),
    ("coast_land_rocks_03", 2048),
    ("coast_land_rocks_04", 2048),
    ("coast_rocks_01", 2048),
    ("coast_rocks_03", 2048),
    ("coast_rocks_05", 2048),
    ("coastal_cliff_02", 2048),
    ("coastal_cliff_04", 2048),
    ("crystalline_iceplant", 2048),
    ("dead_quiver_branch_01", 2048),
    ("dead_quiver_branch_02", 2048),
    ("dead_quiver_trunk", 2048),
    ("didelta_spinosa", 2048),
    ("dry_quiver_leaf", 2048),
    ("flower_empodium", 2048),
    ("flower_gazania", 2048),
    ("flower_heliophila", 2048),
    ("flower_stinkkruid", 2048),
    ("flower_ursinia", 2048),
    ("grass_bermuda_01", 2048),
    ("lambis_shell", 2048),
    ("leipoldtia_schultzei", 2048),
    ("moss_01", 2048),
    ("namaqualand_boulder_02", 2048),
    ("namaqualand_boulder_03", 2048),
    ("namaqualand_boulder_05", 2048),
    ("namaqualand_boulder_06", 2048),
    ("namaqualand_boulders_01", 2048),
    ("namaqualand_cliff_01", 2048),
    ("namaqualand_cliff_02", 2048),
    ("namaqualand_rocks_01", 2048),
    ("namaqualand_stones_01", 2048),
    ("nettle_plant", 2048),
    ("othonna_cerarioides", 2048),
    ("periwinkle_plant", 2048),
    ("quiver_tree_02", 2048),
    ("rock_face_02", 2048),
    ("root_cluster_02", 2048),
    ("sand_rocks_small_01", 2048),
    ("shrub_sorrel_01", 2048),
    ("single_root", 2048),
    ("stone_01", 2048),
    ("weed_plant_02", 2048),
    ("wild_rooibos_bush", 2048),
    ("fir_sapling_branches", 2048),
    ("fir_sapling_twigs", 2048),
    ("fir_sapling_medium_branches", 2048),
    ("pine_sapling_small_bark", 2048),
    ("island_tree_01", 2048),
    ("island_tree_01_branches", 2048),
    ("island_tree_01_leaves", 2048),
    ("island_tree_02", 2048),
    ("island_tree_02_branches", 2048),
    ("island_tree_02_leaves", 2048),
    ("island_tree_03", 2048),
    ("island_tree_03_branches", 2048),
    ("island_tree_03_leaves", 2048),
    ("jacaranda_tree_branches", 2048),
    ("jacaranda_tree_leaves", 2048),
    ("jacaranda_tree_trunk", 2048),
    ("quiver_tree_01_leaf", 2048),
    ("quiver_tree_01_trunk", 2048),
];
pub fn masked(name: &str) -> bool {
    matches!(
        name,
        "shrub_02"
            | "shrub_03"
            | "shrub_04"
            | "searsia_lucida"
            | "searsia_burchellii"
            | "fir_sapling_medium_twigs"
            | "pine_sapling_small_twig"
            | "dandelion_01"
            | "celandine_01"
            | "cheiridopsis_succulent"
            | "crystalline_iceplant"
            | "didelta_spinosa"
            | "flower_empodium"
            | "flower_gazania"
            | "flower_heliophila"
            | "flower_stinkkruid"
            | "flower_ursinia"
            | "grass_bermuda_01"
            | "moss_01"
            | "nettle_plant"
            | "othonna_cerarioides"
            | "shrub_sorrel_01"
            | "weed_plant_02"
            | "wild_rooibos_bush"
            | "fir_sapling_twigs"
            | "island_tree_02_leaves"
            | "island_tree_01_leaves"
            | "island_tree_03_leaves"
            | "jacaranda_tree_leaves"
    )
}

// glTF source indices are stable and never inferred from filesystem order.
pub const MODELS: [&str; 82] = [
    "rock_moss_set_01",
    "dead_tree_trunk",
    "dead_tree_trunk_02",
    "tree_stump_02",
    "boulder_01",
    "rock_moss_set_02",
    "dandelion_01",
    "dry_branches_medium_01",
    "rock_07",
    "rock_09",
    "bark_debris_01",
    "celandine_01",
    "cheiridopsis_succulent",
    "coast_land_rocks_02",
    "coast_land_rocks_03",
    "coast_land_rocks_04",
    "coast_rocks_01",
    "coast_rocks_02",
    "coast_rocks_03",
    "coast_rocks_05",
    "coastal_cliff_01",
    "coastal_cliff_02",
    "coastal_cliff_04",
    "crystalline_iceplant",
    "dead_quiver_branch_01",
    "dead_quiver_branch_02",
    "dead_quiver_trunk",
    "didelta_spinosa",
    "dry_quiver_leaf",
    "flower_empodium",
    "flower_gazania",
    "flower_heliophila",
    "flower_stinkkruid",
    "flower_ursinia",
    "grass_bermuda_01",
    "lambis_shell",
    "leipoldtia_schultzei",
    "moss_01",
    "namaqualand_boulder_02",
    "namaqualand_boulder_03",
    "namaqualand_boulder_04",
    "namaqualand_boulder_05",
    "namaqualand_boulder_06",
    "namaqualand_boulders_01",
    "namaqualand_cliff_01",
    "namaqualand_cliff_02",
    "namaqualand_rocks_01",
    "namaqualand_stones_01",
    "nettle_plant",
    "othonna_cerarioides",
    "periwinkle_plant",
    "quiver_tree_02",
    "rock_face_01",
    "rock_face_02",
    "root_cluster_01",
    "root_cluster_02",
    "sand_rocks_small_01",
    "searsia_burchellii",
    "searsia_lucida",
    "shrub_02",
    "shrub_03",
    "shrub_04",
    "shrub_sorrel_01",
    "single_root",
    "stone_01",
    "weed_plant_02",
    "wild_rooibos_bush",
    "tree_small_02",
    "fir_sapling",
    "fir_sapling_medium",
    "pine_sapling_small",
    "island_tree_01",
    "island_tree_02",
    "island_tree_03",
    "jacaranda_tree",
    "quiver_tree_01",
    "pine_roots",
    "fern_02",
    "grass_medium_01",
    "grass_medium_02",
    "shrub_01",
    "tree_stump_01",
];
pub const FIRST_SCAN: u32 = 19;
pub const FIRST_SMALL: u32 = FIRST_SCAN + LARGE_SCANS as u32;
pub const CUTOUT_BIT: u32 = 1 << 12;
pub const MATERIALS: u32 = FIRST_SCAN + SCANS.len() as u32;
pub fn image_layer(name: &str) -> Option<u32> {
    Some(match name {
        "tree_small_02_leaves" => 10,
        "fern_02" => 11,
        "grass_medium_01" => 12,
        "grass_medium_02" => 13,
        "shrub_01" => 14,
        "tree_stump_01" => 15,
        other => SCANS.iter().position(|&(item, _)| item == other)? as u32 + FIRST_SCAN,
    })
}

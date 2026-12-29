//! Beach texture pack. Fixed dimensions bound allocation even on invalid input.
//! One file, material-major, biggest mip first. Each mip has BC3 sRGB
//! (colour, height), BC5 (OpenGL normal XY), BC5 (AO, roughness) in order.
//! All three use a 16-byte block, including the last 2×2 and 1×1 mips.
use anyhow::{Result, ensure};
use std::io::{Read, Seek, SeekFrom, Write};

pub const MAGIC: &[u8; 8] = b"XBCH\x01\0\0\0";
pub const SURFACES: [(&str, u32); 4] = [
    ("sand_03", 8192),
    ("rock_surface", 4096),
    ("pine_bark", 4096),
    ("cotton_jersey", 4096),
];
pub const MAPS: usize = 3;

pub const HABITAT_MAGIC: &[u8; 8] = b"XHAB\x01\0\0\0";
pub const WORLD_MAGIC: &[u8; 8] = b"XWLD\x01\0\0\0";
/// Layer indices are shared with the wild terrain and vegetation shaders.
pub const WORLD: [(&str, u32); 19] = [
    ("forest_ground_04", 4096),
    ("leaves_forest_ground", 4096),
    ("mud_forest", 4096),
    ("leafy_grass", 4096),
    ("mossy_rock", 4096),
    ("cliff_side", 4096),
    ("jolcham_oak_bark_01", 4096),
    ("snow_02", 4096),
    ("fir_tree_01_twig", 4096),
    ("pine_tree_01_twig", 4096),
    ("tree_small_02_leaves", 4096),
    ("fern_02", 4096),
    ("grass_medium_01", 4096),
    ("grass_medium_02", 4096),
    ("shrub_01", 4096),
    ("tree_stump_01", 4096),
    ("sand_03", 4096),
    ("rock_surface", 4096),
    ("pine_bark", 4096),
];
/// Optional temperate ground, streambed and bark. The shader appends these
/// to WORLD without changing the layout of older packs.
pub const UPLAND_MAGIC: &[u8; 8] = b"XUPL\x01\0\0\0";
pub const UPLAND: [(&str, u32); 16] = [
    ("grass_path_3", 4096),
    ("rock_path", 4096),
    ("aerial_grass_rock", 4096),
    ("grass_ground", 4096),
    ("forest_leaves_03", 4096),
    ("forest_ground_05", 4096),
    ("dry_river_pebbles", 4096),
    ("river_small_rocks", 4096),
    ("ganges_river_pebbles", 4096),
    ("trident_maple_bark", 4096),
    ("bark_willow_02", 4096),
    ("bark_brown_02", 4096),
    ("japanese_hackberry_bark", 4096),
    ("marble_cliff_03", 4096),
    ("mossy_sandstone", 4096),
    ("rocky_trail_02", 4096),
];

pub const CANOPY_MAGIC: &[u8; 8] = b"XCNP\x01\0\0\0";
/// Eight 2×2 sheets of single leaves followed by eight open lateral shoots.
pub const CANOPY: [(&str, u32); 16] = [("canopy", 1024); 16];

/// Four banks of sixteen 1K cutouts. Offsets in leaves.wgsl and the mesh
/// builder are part of this layout. A change of ordering bumps the magic.
pub const FLORA_MAGIC: &[u8; 8] = b"XFLR\x01\0\0\0";
pub const FLORA: [(&str, u32); 64] = [("foliage", 1024); 64];

pub const CUTOUTS: std::ops::Range<usize> = 8..15;

pub fn levels(side: u32) -> impl Iterator<Item = u32> {
    (0..=side.ilog2()).map(move |i| side >> i)
}

pub fn bytes(side: u32) -> usize {
    (side.div_ceil(4) as usize).pow(2) * 16
}

pub fn length() -> u64 {
    catalog_len(&SURFACES)
}
pub fn catalog_len(sets: &[(&str, u32)]) -> u64 {
    MAGIC.len() as u64
        + sets
            .iter()
            .flat_map(|&(_, side)| levels(side))
            .map(|w| (4 + bytes(w)) as u64 * MAPS as u64)
            .sum::<u64>()
}

pub fn write_map(out: &mut impl Write, side: u32, data: &[u8]) -> Result<()> {
    ensure!(
        bytes(side) == data.len(),
        "Размер карты не совпадает с форматом BC"
    );
    out.write_all(&crc32fast::hash(data).to_le_bytes())?;
    out.write_all(data)?;
    Ok(())
}

fn read_map<'a>(input: &mut impl Read, side: u32, buf: &'a mut Vec<u8>) -> Result<&'a [u8]> {
    let mut crc = [0; 4];
    input.read_exact(&mut crc)?;
    // Keep the largest plane initialised between materials. Shrinking to
    // a 4x4 mip used to zero another 16 MiB at the start of each 4K layer.
    let len = bytes(side);
    if buf.len() < len {
        buf.resize(len, 0);
    }
    let buf = &mut buf[..len];
    input.read_exact(buf)?;
    ensure!(
        crc32fast::hash(buf) == u32::from_le_bytes(crc),
        "Ошибка контрольной суммы материала"
    );
    Ok(buf)
}

/// Load at most one plane at a time. Lower quality tiers never read the
/// discarded high-resolution levels. Dimensions come from the schema.
pub fn stream(
    input: &mut (impl Read + Seek),
    max_side: u32,
    upload: impl FnMut(usize, usize, u32, u32, &[u8]),
) -> Result<()> {
    stream_catalog(input, max_side, false, upload)
}

pub fn stream_catalog(
    input: &mut (impl Read + Seek),
    max_side: u32,
    world: bool,
    upload: impl FnMut(usize, usize, u32, u32, &[u8]),
) -> Result<()> {
    let (magic, sets) = if world {
        (WORLD_MAGIC, WORLD.as_slice())
    } else {
        (MAGIC, SURFACES.as_slice())
    };
    stream_named(input, max_side, magic, sets, upload)
}

pub fn stream_habitats(
    input: &mut (impl Read + Seek),
    max_side: u32,
    upload: impl FnMut(usize, usize, u32, u32, &[u8]),
) -> Result<()> {
    stream_named(
        input,
        max_side,
        HABITAT_MAGIC,
        &xsource::wild::catalog::SCANS,
        upload,
    )
}

/// Optional four-map ground scans. Indices follow WORLD and UPLAND.
pub const FIELD_MAGIC: &[u8; 8] = b"XFLD\x01\0\0\0";
pub const FIELD: [(&str, u32); 12] = [
    ("coast_sand_01", 4096),
    ("coast_sand_04", 4096),
    ("coast_sand_05", 4096),
    ("coast_sand_rocks_02", 4096),
    ("gravelly_sand", 4096),
    ("forest_floor", 4096),
    ("forrest_ground_01", 4096),
    ("forest_leaves_02", 4096),
    ("brown_mud_03", 4096),
    ("brown_mud_leaves_01", 4096),
    ("dry_ground_01", 4096),
    ("rocky_terrain_02", 4096),
];

pub fn stream_upland(
    input: &mut (impl Read + Seek),
    max_side: u32,
    upload: impl FnMut(usize, usize, u32, u32, &[u8]),
) -> Result<()> {
    stream_named(input, max_side, UPLAND_MAGIC, &UPLAND, upload)
}

pub fn stream_field(
    input: &mut (impl Read + Seek),
    max_side: u32,
    upload: impl FnMut(usize, usize, u32, u32, &[u8]),
) -> Result<()> {
    stream_named(input, max_side, FIELD_MAGIC, &FIELD, upload)
}

pub fn stream_canopy(
    input: &mut (impl Read + Seek),
    max_side: u32,
    upload: impl FnMut(usize, usize, u32, u32, &[u8]),
) -> Result<()> {
    stream_named(input, max_side, CANOPY_MAGIC, &CANOPY, upload)
}

pub fn stream_flora(
    input: &mut (impl Read + Seek),
    max_side: u32,
    upload: impl FnMut(usize, usize, u32, u32, &[u8]),
) -> Result<()> {
    stream_named(input, max_side, FLORA_MAGIC, &FLORA, upload)
}

fn stream_named(
    input: &mut (impl Read + Seek),
    max_side: u32,
    magic: &[u8; 8],
    sets: &[(&str, u32)],
    mut upload: impl FnMut(usize, usize, u32, u32, &[u8]),
) -> Result<()> {
    ensure!(
        input.seek(SeekFrom::End(0))? == catalog_len(sets),
        "Неверная длина файла материалов"
    );
    input.rewind()?;
    let mut header = [0; 8];
    input.read_exact(&mut header)?;
    ensure!(&header == magic, "Неизвестный формат материалов");
    ensure!(max_side.is_power_of_two(), "Неверный размер карты");
    let mut buf = vec![];
    for (id, &(name, side)) in sets.iter().enumerate() {
        for size in levels(side) {
            if size > max_side {
                input.seek(SeekFrom::Current(((bytes(size) + 4) * MAPS) as i64))?;
                continue;
            }
            let mip = side.min(max_side).ilog2() - size.ilog2();
            for map in 0..MAPS {
                let plane = read_map(input, size, &mut buf)
                    .map_err(|e| anyhow::anyhow!("{name}, {size}×{size}, карта {map}: {e}"))?;
                upload(id, map, mip, size, plane);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn small_mips_have_complete_blocks_and_correct_crc() {
        let mut data = vec![];
        for side in levels(8) {
            write_map(&mut data, side, &vec![side as u8; bytes(side)]).unwrap();
        }
        assert_eq!(data.len(), 64 + 3 * 16 + 4 * 4);
        let mut c = Cursor::new(&data);
        let mut buf = vec![];
        for side in levels(8) {
            let plane = read_map(&mut c, side, &mut buf).unwrap();
            assert_eq!(plane, vec![side as u8; bytes(side)]);
        }
        data[8] ^= 128;
        assert!(read_map(&mut Cursor::new(&data), 8, &mut buf).is_err());
        assert!(stream(&mut Cursor::new(&data), 4096, |_, _, _, _, _| panic!()).is_err());
    }
}

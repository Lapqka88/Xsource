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

pub fn levels(side: u32) -> impl Iterator<Item = u32> {
    (0..=side.ilog2()).map(move |i| side >> i)
}

pub fn bytes(side: u32) -> usize {
    (side.div_ceil(4) as usize).pow(2) * 16
}

pub fn length() -> u64 {
    MAGIC.len() as u64
        + SURFACES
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

fn read_map(input: &mut impl Read, side: u32, buf: &mut Vec<u8>) -> Result<()> {
    let mut crc = [0; 4];
    input.read_exact(&mut crc)?;
    buf.resize(bytes(side), 0);
    input.read_exact(buf)?;
    ensure!(
        crc32fast::hash(buf) == u32::from_le_bytes(crc),
        "Ошибка контрольной суммы материала"
    );
    Ok(())
}

/// Load at most one plane at a time. Lower quality tiers never read the
/// discarded high-resolution levels. Dimensions come from the schema.
pub fn stream(
    input: &mut (impl Read + Seek),
    max_side: u32,
    mut upload: impl FnMut(usize, usize, u32, u32, &[u8]),
) -> Result<()> {
    ensure!(
        input.seek(SeekFrom::End(0))? == length(),
        "Неверная длина файла материалов берега"
    );
    input.rewind()?;
    let mut header = [0; 8];
    input.read_exact(&mut header)?;
    ensure!(&header == MAGIC, "Неизвестный формат материалов берега");
    ensure!(max_side.is_power_of_two(), "Неверный размер карты");
    let mut buf = vec![];
    for (id, (name, side)) in SURFACES.into_iter().enumerate() {
        for size in levels(side) {
            if size > max_side {
                input.seek(SeekFrom::Current(((bytes(size) + 4) * MAPS) as i64))?;
                continue;
            }
            let mip = side.min(max_side).ilog2() - size.ilog2();
            for map in 0..MAPS {
                read_map(input, size, &mut buf)
                    .map_err(|e| anyhow::anyhow!("{name}, {size}×{size}, карта {map}: {e}"))?;
                upload(id, map, mip, size, &buf);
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
            read_map(&mut c, side, &mut buf).unwrap();
            assert_eq!(buf, vec![side as u8; bytes(side)]);
        }
        data[8] ^= 128;
        assert!(read_map(&mut Cursor::new(&data), 8, &mut buf).is_err());
        assert!(stream(&mut Cursor::new(&data), 4096, |_, _, _, _, _| panic!()).is_err());
    }
}

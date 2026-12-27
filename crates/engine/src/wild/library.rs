//! Compact, checked, read-only geometry library shared by rendering and physics.
//! Local Xscene files store the seed and generation parameters, never a path.
use super::catalog::{CUTOUT_BIT, MATERIALS, MODELS};
use crate::{Vec2, Vec3};
use anyhow::{Context, Result, ensure};
use half::f16;
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
};
pub const SCULPT: &[u8; 8] = b"XVEG\x01\0\0\0";
pub const LEVELS: usize = 3;
const MAX_VERTICES: usize = 3_800_000;
const MAX_INDICES: usize = 15_500_000;
const MAX_PARTS: usize = 768;

pub fn habitat_path() -> Option<PathBuf> {
    let file = std::env::var_os("XSOURCE_WORLD_PACK")
        .map(PathBuf::from)
        .or_else(|| {
            Some(
                std::env::current_exe()
                    .ok()?
                    .parent()?
                    .join("materials/world.xmat"),
            )
        })?;
    Some(file.parent()?.join("habitats.xveg"))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Point {
    pub pos: Vec3,
    pub normal: Vec3,
    pub uv: Vec2,
    pub material: u32,
}
#[derive(Clone, Debug, Default)]
pub struct Detail {
    pub vertices: Vec<Point>,
    pub indices: Vec<u32>,
}
#[derive(Clone, Debug)]
pub struct Form {
    pub source: usize,
    pub original_size: Vec3,
    pub levels: [Detail; LEVELS],
    pub support: Vec<Vec3>,
}
#[derive(Clone, Debug, Default)]
pub struct Collection {
    pub forms: Vec<Form>,
    pub variants: Vec<std::ops::Range<usize>>,
}
fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}
fn number(input: &mut impl Read) -> Result<usize> {
    let mut b = [0; 4];
    input.read_exact(&mut b)?;
    Ok(word(&b) as usize)
}
fn vec3(bytes: &[u8]) -> Vec3 {
    Vec3::new(
        f32::from_bits(word(bytes)),
        f32::from_bits(word(&bytes[4..])),
        f32::from_bits(word(&bytes[8..])),
    )
}
fn put3(dst: &mut Vec<u8>, p: Vec3) {
    for x in p.to_array() {
        dst.extend(x.to_le_bytes());
    }
}
impl Point {
    fn encode(self, dst: &mut Vec<u8>) {
        put3(dst, self.pos);
        dst.extend(self.material.to_le_bytes());
        dst.extend(
            self.normal
                .to_array()
                .map(|n| (n * 127.).round() as i8 as u8),
        );
        dst.push(0);
        for x in self.uv.to_array() {
            dst.extend(f16::from_f32(x).to_le_bytes());
        }
    }
    fn decode(raw: &[u8]) -> Result<Self> {
        let pos = vec3(raw);
        let material = word(&raw[12..]);
        let normal = Vec3::new(
            raw[16] as i8 as f32,
            raw[17] as i8 as f32,
            raw[18] as i8 as f32,
        );
        let uv = Vec2::new(
            f16::from_le_bytes([raw[20], raw[21]]).to_f32(),
            f16::from_le_bytes([raw[22], raw[23]]).to_f32(),
        );
        ensure!(
            pos.is_finite()
                && pos.abs().max_element() <= 16.
                && uv.is_finite()
                && uv.abs().max_element() <= 1024.
                && (material & !CUTOUT_BIT) < MATERIALS,
            "Неверная вершина модели"
        );
        Ok(Self {
            pos,
            normal: normal.try_normalize().unwrap_or(Vec3::Z),
            uv,
            material,
        })
    }
}
impl Detail {
    fn write(&self, out: &mut impl Write) -> Result<()> {
        let mut data = Vec::with_capacity(self.vertices.len() * 24 + self.indices.len() * 4);
        for &v in &self.vertices {
            v.encode(&mut data);
        }
        for &i in &self.indices {
            data.extend(i.to_le_bytes());
        }
        out.write_all(&(self.vertices.len() as u32).to_le_bytes())?;
        out.write_all(&(self.indices.len() as u32).to_le_bytes())?;
        out.write_all(&crc32fast::hash(&data).to_le_bytes())?;
        out.write_all(&data)?;
        Ok(())
    }
    fn read(input: &mut impl Read, budget: &mut [usize; 2]) -> Result<Self> {
        let n = number(input)?;
        let m = number(input)?;
        let crc = number(input)? as u32;
        ensure!(
            (3..=250000).contains(&n)
                && (3..=600000).contains(&m)
                && m.is_multiple_of(3)
                && n <= budget[0]
                && m <= budget[1],
            "Превышен размер модели"
        );
        budget[0] -= n;
        budget[1] -= m;
        let mut data = vec![0; n * 24 + m * 4];
        input.read_exact(&mut data)?;
        ensure!(
            crc32fast::hash(&data) == crc,
            "Ошибка контрольной суммы геометрии"
        );
        let (a, b) = data.split_at(n * 24);
        let vertices = a
            .as_chunks::<24>()
            .0
            .iter()
            .map(|x| Point::decode(x))
            .collect::<Result<Vec<_>>>()?;
        let indices = b
            .as_chunks::<4>()
            .0
            .iter()
            .map(|x| word(x))
            .collect::<Vec<_>>();
        ensure!(
            indices.iter().all(|&i| (i as usize) < n),
            "Неверный индекс меша"
        );
        Ok(Self { vertices, indices })
    }
}
impl Form {
    pub fn write(&self, out: &mut impl Write) -> Result<()> {
        let mut data = Vec::new();
        data.extend((self.source as u32).to_le_bytes());
        put3(&mut data, self.original_size);
        data.extend((self.support.len() as u32).to_le_bytes());
        for &p in &self.support {
            put3(&mut data, p);
        }
        out.write_all(&data)?;
        out.write_all(&crc32fast::hash(&data).to_le_bytes())?;
        for layer in &self.levels {
            layer.write(out)?;
        }
        Ok(())
    }
    fn read(input: &mut impl Read, budget: &mut [usize; 2]) -> Result<Self> {
        let mut info = vec![0; 20];
        input.read_exact(&mut info)?;
        let source = word(&info) as usize;
        let original_size = vec3(&info[4..]);
        let m = word(&info[16..]) as usize;
        ensure!(
            m <= 64
                && source < MODELS.len()
                && original_size.is_finite()
                && original_size.min_element() >= 0.
                && original_size.max_element() < 1024.,
            "Повреждён заголовок модели"
        );
        info.resize(20 + m * 12, 0);
        input.read_exact(&mut info[20..])?;
        ensure!(
            crc32fast::hash(&info) == number(input)? as u32,
            "Ошибка контрольной суммы формы"
        );
        let support = info[20..]
            .as_chunks::<12>()
            .0
            .iter()
            .map(|v| vec3(v))
            .collect::<Vec<_>>();
        ensure!(
            support
                .iter()
                .all(|p| p.is_finite() && p.abs().max_element() <= 4.),
            "Неверный контур"
        );
        let mut levels: [Detail; LEVELS] = Default::default();
        for level in &mut levels {
            *level = Detail::read(input, budget)?;
        }
        Ok(Self {
            source,
            original_size,
            levels,
            support,
        })
    }
}
impl Collection {
    pub fn read(mut input: impl Read) -> Result<Self> {
        let mut head = [0; 8];
        input.read_exact(&mut head)?;
        ensure!(&head == SCULPT, "Неизвестная версия библиотеки биомов");
        let n = number(&mut input)?;
        ensure!(
            (MODELS.len()..=MAX_PARTS).contains(&n),
            "Неверное число моделей"
        );
        let mut forms = Vec::with_capacity(n);
        let mut variants = vec![0..0; MODELS.len()];
        let mut budget = [MAX_VERTICES, MAX_INDICES];
        for i in 0..n {
            let form =
                Form::read(&mut input, &mut budget).with_context(|| format!("Вариант {i}"))?;
            let range = &mut variants[form.source];
            if range.start == range.end {
                range.start = i;
            } else {
                ensure!(range.end == i, "Нарушена группировка по моделям");
            }
            range.end = i + 1;
            forms.push(form);
        }
        ensure!(
            variants.iter().all(|r| !r.is_empty() && r.len() <= 64) && input.read(&mut [0])? == 0,
            "Неполная библиотека"
        );
        Ok(Self { forms, variants })
    }
    pub fn local() -> Option<Arc<Self>> {
        type Cached = Mutex<Option<(PathBuf, Weak<Collection>)>>;
        static CURRENT: Cached = Mutex::new(None);
        let p = habitat_path()?;
        let mut cache = CURRENT.lock().ok()?;
        if let Some((path, weak)) = &*cache
            && *path == p
            && let Some(lib) = weak.upgrade()
        {
            return Some(lib);
        }
        let input = std::fs::File::open(&p).ok()?;
        let result = match Self::read(std::io::BufReader::new(input)) {
            Ok(data) => Arc::new(data),
            Err(error) => {
                eprintln!("Встроенные формы окружения. {error:#}");
                return None;
            }
        };
        *cache = Some((p, Arc::downgrade(&result)));
        Some(result)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decoder_caps_lengths_and_checks_checksum_indices_and_finiteness() {
        let mut d = Detail {
            vertices: vec![
                Point {
                    normal: Vec3::Z,
                    ..Default::default()
                };
                3
            ],
            indices: vec![0, 1, 2],
        };
        let read = |b: &[u8]| Detail::read(&mut &*b, &mut [8, 8]);
        let encode = |d: &Detail| {
            let mut b = Vec::new();
            d.write(&mut b).unwrap();
            b
        };
        let mut data = encode(&d);
        assert!(read(&data).is_ok());
        data[22] ^= 1;
        assert!(read(&data).is_err());
        assert!(read(&[255; 12]).is_err());
        d.indices[0] = 3;
        assert!(read(&encode(&d)).is_err());
        d.indices[0] = 0;
        d.vertices[1].pos.z = f32::NAN;
        assert!(read(&encode(&d)).is_err());
    }
}

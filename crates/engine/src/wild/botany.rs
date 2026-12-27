//! Narrow, bounded importer for the fixed plant library. Buffers and images
//! are never opened from glTF URIs. The packer supplies both local files.
use crate::{Mesh, Vec2, Vec3, Vertex};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{io::Read, path::Path};

#[derive(Clone, Copy, Debug)]
pub enum Plant {
    Fern,
    Grass,
    Blade,
    Thicket,
    Stump,
}

#[derive(Deserialize)]
struct Source {
    #[serde(rename = "bufferViews")]
    views: Vec<View>,
    accessors: Vec<Accessor>,
    meshes: Vec<Model>,
    #[serde(default)]
    materials: Vec<Material>,
    #[serde(default)]
    textures: Vec<Texture>,
    #[serde(default)]
    images: Vec<Image>,
}
#[derive(Deserialize)]
struct Material {
    #[serde(rename = "pbrMetallicRoughness")]
    pbr: Pbr,
    #[serde(rename = "alphaMode")]
    mode: Option<String>,
}
#[derive(Deserialize)]
struct Pbr {
    #[serde(rename = "baseColorTexture")]
    color: Map,
}
#[derive(Deserialize)]
struct Map {
    index: usize,
}
#[derive(Deserialize)]
struct Texture {
    source: usize,
}
#[derive(Deserialize)]
struct Image {
    uri: String,
}
#[derive(Deserialize)]
struct Model {
    primitives: Vec<Part>,
}
#[derive(Deserialize)]
struct Part {
    attributes: Attributes,
    indices: usize,
    mode: Option<u32>,
    #[serde(default)]
    material: usize,
}
#[derive(Deserialize)]
struct Attributes {
    #[serde(rename = "POSITION")]
    position: usize,
    #[serde(rename = "NORMAL")]
    normal: usize,
    #[serde(rename = "TEXCOORD_0")]
    uv: usize,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accessor {
    buffer_view: usize,
    #[serde(default)]
    byte_offset: usize,
    component_type: u32,
    count: usize,
    #[serde(rename = "type")]
    shape: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    buffer: usize,
    #[serde(default)]
    byte_offset: usize,
    byte_length: usize,
    byte_stride: Option<usize>,
}
fn inside(src: &[u8], start: usize, len: usize) -> Result<&[u8]> {
    src.get(start..)
        .and_then(|b| b.get(..len))
        .context("Данные растения обрезаны")
}
impl Source {
    fn item(&self, i: usize) -> Result<&Accessor> {
        self.accessors
            .get(i)
            .context("Неверный индекс данных растения")
    }
    fn bytes<'a>(
        &self,
        data: &'a [u8],
        i: usize,
        component: u32,
        n: usize,
        shape: &str,
    ) -> Result<&'a [u8]> {
        let a = self.item(i)?;
        ensure!(
            a.component_type == component && a.shape == shape && a.count <= 9000000,
            "Неизвестный формат вершин"
        );
        let v = self
            .views
            .get(a.buffer_view)
            .context("Нет нужного буфера")?;
        ensure!(
            v.buffer == 0 && v.byte_stride.unwrap_or(n) == n,
            "Неподдерживаемый шаг вершины"
        );
        inside(
            inside(data, v.byte_offset, v.byte_length)?,
            a.byte_offset,
            a.count * n,
        )
    }
    fn mesh(&self, data: &[u8], idx: usize, layer: u32) -> Result<Mesh> {
        let part = self
            .meshes
            .get(idx)
            .and_then(|m| m.primitives.first())
            .context("Нет нужной модели")?;
        self.part(data, part, layer)
    }
    fn part(&self, data: &[u8], part: &Part, layer: u32) -> Result<Mesh> {
        ensure!(part.mode.unwrap_or(4) == 4, "Ожидались треугольники");
        let a = &part.attributes;
        let points = self.bytes(data, a.position, 5126, 12, "VEC3")?;
        let normals = self.bytes(data, a.normal, 5126, 12, "VEC3")?;
        let uv = self.bytes(data, a.uv, 5126, 8, "VEC2")?;
        ensure!(
            !points.is_empty()
                && points.len() == normals.len()
                && points.len() / 12 == uv.len() / 8
                && points.len() <= 12 * 3100000,
            "Число вершин и нормалей различается"
        );
        let indices = self.item(part.indices)?;
        let n = if indices.component_type == 5123 { 2 } else { 4 };
        let raw = self.bytes(
            data,
            part.indices,
            if n == 2 { 5123 } else { 5125 },
            n,
            "SCALAR",
        )?;
        ensure!(
            indices.count > 0 && indices.count.is_multiple_of(3),
            "Неверное число индексов"
        );
        let f = |v: &[u8]| f32::from_le_bytes(v[..4].try_into().unwrap());
        let xyz = |v: &[u8]| Vec3::new(f(v), -f(&v[8..]), f(&v[4..]));
        let mut mesh = Mesh::default();
        for ((p, n), t) in points
            .as_chunks::<12>()
            .0
            .iter()
            .zip(normals.as_chunks::<12>().0)
            .zip(uv.as_chunks::<8>().0)
        {
            let pos = xyz(p);
            let normal = xyz(n);
            let tex = Vec2::new(f(t), f(&t[4..]));
            ensure!(
                pos.is_finite()
                    && pos.abs().max_element() <= 512.
                    && normal.is_finite()
                    && normal.length_squared() <= 4.
                    && tex.is_finite()
                    && tex.abs().max_element() <= 1024.,
                "Вершина вне допустимых границ"
            );
            mesh.vertex(Vertex::new(
                pos,
                normal.try_normalize().unwrap_or(Vec3::Z),
                tex,
                layer,
            ));
        }
        for i in raw.chunks_exact(n) {
            let j = if n == 2 {
                u32::from(u16::from_le_bytes(i.try_into().unwrap()))
            } else {
                u32::from_le_bytes(i.try_into().unwrap())
            };
            ensure!(
                (j as usize) < mesh.vertices.len(),
                "Индекс за пределами модели"
            );
            mesh.indices.push(j);
        }
        Ok(mesh)
    }
}
fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut raw = Vec::new();
    std::fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut raw)?;
    ensure!(raw.len() as u64 <= limit, "Слишком большой файл растения");
    Ok(raw)
}
impl Plant {
    pub fn load(self, dir: &Path, i: usize) -> Result<Mesh> {
        let (name, layer) = match self {
            Self::Fern => ("fern_02", 11),
            Self::Grass => ("grass_medium_01", 12),
            Self::Blade => ("grass_medium_02", 13),
            Self::Thicket => ("shrub_01", 14),
            Self::Stump => ("tree_stump_01", 15),
        };
        let json = read(&dir.join(format!("{name}_4k.gltf")), 512 * 1024)?;
        let model: Source = serde_json::from_slice(&json)?;
        let data = read(&dir.join(format!("{name}.bin")), 8 * 1024 * 1024)?;
        model.mesh(&data, i, layer)
    }
}

/// Rebuild meshes only from named files in the local offline library. A glTF
/// image identifier is used purely as a lookup key and never as an IO path.
pub fn read_collection(
    dir: &Path,
    source: usize,
    mut emit: impl FnMut(usize, Vec<Mesh>) -> Result<()>,
) -> Result<()> {
    use super::catalog::{CUTOUT_BIT, MODELS, image_layer, masked};
    let name = MODELS.get(source).context("Номер набора вне каталога")?;
    let json = read(&dir.join(format!("{name}_4k.gltf")), 512 * 1024)?;
    let model: Source = serde_json::from_slice(&json)?;
    let data = read(&dir.join(format!("{name}.bin")), 216 * 1024 * 1024)?;
    ensure!(
        (1..=64).contains(&model.meshes.len()),
        "Неверное число вариантов"
    );
    let mut budget = 30_000_000usize;
    for (i, m) in model.meshes.iter().enumerate() {
        ensure!(
            (1..=8).contains(&m.primitives.len()),
            "Неверное число частей"
        );
        let mut parts = Vec::new();
        for p in &m.primitives {
            let cost = model
                .item(p.attributes.position)?
                .count
                .saturating_mul(2)
                .saturating_add(model.item(p.indices)?.count);
            budget = budget.checked_sub(cost).context("Превышен размер модели")?;
            let material = model
                .materials
                .get(p.material)
                .context("Неизвестный материал")?;
            let uri = &model
                .textures
                .get(material.pbr.color.index)
                .and_then(|t| model.images.get(t.source))
                .context("Нет цвета")?
                .uri;
            let key = uri
                .strip_prefix("textures/")
                .and_then(|v| v.strip_suffix("_diff_4k.jpg"))
                .context("Неверное название карты")?;
            let layer = image_layer(key).context("Карта за пределами библиотеки")?;
            let alpha = matches!(material.mode.as_deref(), Some("BLEND" | "MASK"))
                || key.ends_with("_twigs")
                || key.ends_with("_twig")
                || key.ends_with("_leaves")
                || key == "grass_bermuda_01";
            let cut = alpha && (layer < 15 || masked(key));
            parts.push(model.part(&data, p, layer | if cut { CUTOUT_BIT } else { 0 })?);
        }
        emit(i, parts)?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plant_data_cannot_reference_unrelated_memory_or_a_second_buffer() {
        let mut src = Source {
            views: vec![View {
                buffer: 0,
                byte_offset: 0,
                byte_length: 12,
                byte_stride: None,
            }],
            accessors: vec![Accessor {
                buffer_view: 0,
                byte_offset: 0,
                component_type: 5126,
                count: 1,
                shape: "VEC3".into(),
            }],
            meshes: vec![],
            materials: vec![],
            images: vec![],
            textures: vec![],
        };
        let data = [0; 12];
        assert!(src.bytes(&data, 0, 5126, 12, "VEC3").is_ok());
        src.views[0].byte_offset = usize::MAX;
        assert!(src.bytes(&data, 0, 5126, 12, "VEC3").is_err());
        src.views[0].byte_offset = 0;
        src.views[0].buffer = 1;
        assert!(src.bytes(&data, 0, 5126, 12, "VEC3").is_err());
        src.views[0].buffer = 0;
        src.accessors[0].count = usize::MAX;
        assert!(src.bytes(&data, 0, 5126, 12, "VEC3").is_err());
    }
}

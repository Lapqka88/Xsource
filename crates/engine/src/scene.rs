use anyhow::{Context, Result, ensure};
use bincode::Options;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use glam::{Mat4, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufReader, BufWriter, Read, Write},
    path::Path,
    sync::Arc,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    #[serde(with = "serde_bytes")]
    pub pixels: Vec<u8>,
}

/// Optional VMT parameters. The serialized XSC1/2 material stays byte-compatible.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MaterialDetail {
    pub normal: Option<Arc<Texture>>,
    pub translucent: bool,
    pub alpha_reference: Option<f32>,
    pub opacity: Option<f32>,
    pub unlit: bool,
    pub env_mask_alpha: bool,
}
impl MaterialDetail {
    fn is_empty(&self) -> bool {
        self.normal.is_none()
            && !self.translucent
            && self.alpha_reference.is_none()
            && self.opacity.is_none()
            && !self.unlit
            && !self.env_mask_alpha
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Fog {
    pub color: Vec3,
    pub start: f32,
    pub end: f32,
    pub density: f32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Environment {
    /// Face order: front, right, back, left, up, down.
    pub skybox: Option<[Arc<Texture>; 6]>,
    pub fog: Option<Fog>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Material {
    pub name: String,
    pub color: Vec3,
    pub roughness: f32,
    pub metal: f32,
    pub emission: f32,
    pub style: u32,
    pub alpha_test: bool,
    pub texture: Option<Arc<Texture>>,
    #[serde(skip)]
    pub detail: MaterialDetail,
}
impl Material {
    pub const ADDITIVE: u32 = 11;
    pub const EYE: u32 = 12;
    /// Opaque VertexLitGeneric. Albedo alpha stores perceptual roughness,
    /// normal alpha stores the local specular mask.
    pub const PHONG_MASK: u32 = 13;

    pub fn surface_id(&self) -> Option<&str> {
        if !(40..=49).contains(&self.style) {
            return None;
        }
        self.name.strip_prefix("@hd/")
    }

    pub fn surface_file(&self, bank: &Path) -> Result<std::path::PathBuf> {
        let id = self.surface_id().context("Нет идентификатора XHD")?;
        ensure!(
            !id.is_empty()
                && id.len() <= 64
                && id
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_'),
            "Недопустимый идентификатор XHD"
        );
        let path = bank
            .join(format!("{id}.xhd"))
            .canonicalize()
            .with_context(|| format!("Нет материала {id}"))?;
        ensure!(
            path.parent() == Some(bank) && path.is_file(),
            "Файл XHD вышел за пределы каталога"
        );
        Ok(path)
    }

    pub fn new(name: &str, rgb: u32) -> Self {
        Self {
            name: name.into(),
            color: rgb8(rgb),
            roughness: 0.67,
            metal: 0.,
            emission: 0.,
            style: 0,
            alpha_test: false,
            texture: None,
            detail: MaterialDetail::default(),
        }
    }
}
pub fn rgb8(c: u32) -> Vec3 {
    Vec3::new(
        ((c >> 16) & 255) as f32,
        ((c >> 8) & 255) as f32,
        (c & 255) as f32,
    ) / 255.
}

#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Vertex {
    pub pos: Vec3,
    pub normal: Vec3,
    pub uv: Vec2,
    pub lm: Vec2,
    pub material: u32,
}
impl Vertex {
    pub fn new(pos: Vec3, normal: Vec3, uv: Vec2, material: u32) -> Self {
        Self {
            pos,
            normal,
            uv,
            lm: Vec2::splat(-1.),
            material,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}
impl Default for Bounds {
    fn default() -> Self {
        Self {
            min: Vec3::splat(f32::MAX),
            max: Vec3::splat(f32::MIN),
        }
    }
}
impl Bounds {
    pub fn include(&mut self, p: Vec3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }
    pub fn transformed(&self, m: Mat4) -> Self {
        let c = m.transform_point3(self.center());
        let s = self.size() * 0.5;
        let e = m.x_axis.truncate().abs() * s.x
            + m.y_axis.truncate().abs() * s.y
            + m.z_axis.truncate().abs() * s.z;
        Self {
            min: c - e,
            max: c + e,
        }
    }
    pub fn ray(&self, from: Vec3, dir: Vec3) -> Option<f32> {
        let mut lo = 0.0_f32;
        let mut hi = f32::MAX;
        for i in 0..3 {
            if dir[i].abs() < 1e-9 {
                if from[i] < self.min[i] || from[i] > self.max[i] {
                    return None;
                }
            } else {
                let a = (self.min[i] - from[i]) / dir[i];
                let b = (self.max[i] - from[i]) / dir[i];
                lo = lo.max(a.min(b));
                hi = hi.min(a.max(b));
                if hi < lo {
                    return None;
                }
            }
        }
        Some(lo)
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub bounds: Bounds,
    pub skeleton: Option<Arc<crate::anim::SkeletonData>>,
    #[serde(skip)]
    pub version: u64,
}
impl Mesh {
    pub fn vertex(&mut self, v: Vertex) {
        self.bounds.include(v.pos);
        self.vertices.push(v);
    }
    pub fn polygon(&mut self, vs: &[Vertex]) {
        let first = self.vertices.len() as u32;
        for &v in vs {
            self.vertex(v);
        }
        for i in 2..vs.len() as u32 {
            self.indices.extend([first, first + i - 1, first + i]);
        }
    }
    pub fn recenter(&mut self) -> Vec3 {
        let c = self.bounds.center();
        for v in &mut self.vertices {
            v.pos -= c;
        }
        self.bounds.min -= c;
        self.bounds.max -= c;
        c
    }
    pub fn cube() -> Self {
        let mut m = Self::default();
        for n in [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ] {
            let u = if n.z.abs() > 0.5 {
                Vec3::X
            } else {
                Vec3::Z.cross(n)
            };
            let v = n.cross(u);
            m.polygon(&[(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)].map(|(x, y)| {
                Vertex::new(
                    (n + u * x + v * y) * 0.5,
                    n,
                    Vec2::new(x, -y) * 0.5 + 0.5,
                    0,
                )
            }));
        }
        m
    }
    pub fn cylinder(sides: u32) -> Self {
        let mut m = Self::default();
        let mut caps = [Vec::new(), Vec::new()];
        for i in 0..sides {
            let mut quad = Vec::new();
            for (j, z) in [(i, -1.), (i + 1, -1.), (i + 1, 1.), (i, 1.)] {
                let u = j as f32 / sides as f32;
                let d = Vec2::from_angle(u * std::f32::consts::TAU);
                quad.push(Vertex::new(
                    d.extend(z) * 0.5,
                    d.extend(0.),
                    Vec2::new(u, 0.5 - z * 0.5),
                    0,
                ));
                if j == i {
                    caps[usize::from(z > 0.)].push(Vertex::new(
                        d.extend(z) * 0.5,
                        Vec3::Z * z,
                        d * 0.5 + 0.5,
                        0,
                    ));
                }
            }
            m.polygon(&quad);
        }
        caps[0].reverse();
        for cap in caps {
            m.polygon(&cap);
        }
        m
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    World,
    Brush,
    Prop,
    Door,
    Light,
    Spawn,
    Trigger,
    Point,
}
impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Self::World => "Геометрия карты",
            Self::Brush => "Браш",
            Self::Prop => "Модель",
            Self::Door => "Дверь",
            Self::Light => "Свет",
            Self::Spawn => "Старт игрока",
            Self::Trigger => "Триггер",
            Self::Point => "Сущность",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entity {
    pub name: String,
    pub kind: Kind,
    pub pos: Vec3,
    pub angles: Vec3,
    pub scale: Vec3,
    pub tint: Vec3,
    pub hidden: bool,
    pub solid: bool,
    pub mesh: Option<usize>,
    pub material: Option<u32>,
    pub power: f32,
    pub travel: Vec3,
    pub properties: Vec<(String, String)>,
}
pub fn rotation(angles: Vec3) -> Quat {
    Quat::from_rotation_z(angles.y.to_radians())
        * Quat::from_rotation_y(angles.x.to_radians())
        * Quat::from_rotation_x(angles.z.to_radians())
}
impl Entity {
    pub fn new(name: impl Into<String>, kind: Kind, pos: Vec3) -> Self {
        Self {
            name: name.into(),
            kind,
            pos,
            angles: Vec3::ZERO,
            scale: Vec3::ONE,
            tint: Vec3::ONE,
            hidden: false,
            solid: matches!(kind, Kind::World | Kind::Brush | Kind::Prop | Kind::Door),
            mesh: None,
            material: None,
            power: 320.,
            travel: Vec3::Z * 120.,
            properties: vec![],
        }
    }
    pub fn block(name: impl Into<String>, pos: Vec3, size: Vec3, mat: u32) -> Self {
        Self {
            mesh: Some(0),
            material: Some(mat),
            scale: size,
            ..Self::new(name, Kind::Brush, pos)
        }
    }
    pub fn transform(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, rotation(self.angles), self.pos)
    }
    /// Scaled decorations belong to a separate, non-interactive depth layer.
    pub fn is_background(&self) -> bool {
        !self.solid && self.property("xsource_skybox") == Some("1")
    }
    pub fn property(&self, key: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Camera {
    pub pos: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            pos: Vec3::new(-360., 0., 128.),
            yaw: 0.,
            pitch: 10.,
            fov: 65.,
        }
    }
}
impl Camera {
    pub fn look_at(&mut self, target: Vec3) {
        let d = (target - self.pos).normalize_or_zero();
        self.pitch = (-d.z.asin().to_degrees()).clamp(-89.9, 89.9);
        self.yaw = d.y.atan2(d.x).to_degrees();
    }
    pub fn forward(&self) -> Vec3 {
        rotation(Vec3::new(self.pitch, self.yaw, 0.)) * Vec3::X
    }
    pub fn right(&self) -> Vec3 {
        self.forward().cross(Vec3::Z).normalize_or_zero()
    }
    pub fn matrix(&self, aspect: f32) -> Mat4 {
        let forward = self.forward();
        glam::camera::rh::proj::directx::perspective(self.fov.to_radians(), aspect, 0.8, 65000.)
            * glam::camera::rh::view::look_to_mat4(self.pos, forward, Vec3::Z)
    }
    pub fn ray(&self, ndc: Vec2, aspect: f32) -> Vec3 {
        let f = self.forward();
        let r = self.right();
        (f + (r * ndc.x * aspect + r.cross(f) * ndc.y) * (self.fov.to_radians() * 0.5).tan())
            .normalize()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    pub camera: Camera,
    pub sun: Vec3,
    pub sunlight: f32,
    pub haze: f32,
    pub materials: Vec<Material>,
    pub meshes: Vec<Arc<Mesh>>,
    pub entities: Vec<Entity>,
    pub lightmap: Option<Arc<Texture>>,
    pub notes: Vec<String>,
    pub vcd_scenes: BTreeMap<String, String>,
    pub sound_scripts: BTreeMap<String, crate::audio::SoundScriptEntry>,
    pub audio_clips: BTreeMap<String, Arc<crate::audio::AudioClip>>,
    pub captions: BTreeMap<String, String>,
    #[serde(skip)]
    pub environment: Environment,
    #[serde(skip)]
    pub space: Arc<crate::MapSpace>,
    /// Optional sibling directory of native compressed surfaces. Never
    /// deserialize a filesystem path from a scene.
    #[serde(skip)]
    pub surface_bank: Option<std::path::PathBuf>,
}
#[derive(Debug, Clone, Copy)]
pub struct RayHit {
    pub entity: usize,
    pub distance: f32,
    pub material: Option<u32>,
    pub normal: Vec3,
}
impl Scene {
    /// script_intro uses multiple composited views that do not correspond
    /// to navigable world space. Use gameplay starts for this runtime.
    pub fn has_staged_intro(&self) -> bool {
        self.entities.iter().any(|e| {
            e.property("classname")
                .is_some_and(|s| s.eq_ignore_ascii_case("script_intro"))
        })
    }
    /// In maps with separate cinematic staging, prefer a regular start for
    /// exploration when the referenced choreography is unavailable.
    pub fn spawn(&self) -> Option<&Entity> {
        let mut starts = self
            .entities
            .iter()
            .filter(|e| e.kind == Kind::Spawn && !e.hidden);
        let first = starts.next()?;
        if self.has_staged_intro() {
            return self
                .entities
                .iter()
                .find(|e| e.kind == Kind::Spawn && !e.hidden && crate::io::prop_flags(e) & 1 == 0)
                .or(Some(first));
        }
        self.entities
            .iter()
            .find(|e| e.kind == Kind::Spawn && !e.hidden && crate::io::prop_flags(e) & 1 != 0)
            .or(Some(first))
    }
    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            camera: Camera::default(),
            sun: Vec3::new(-0.48, 0.55, 0.68).normalize(),
            sunlight: 2.4,
            haze: 0.000085,
            materials: vec![Material::new("Бетон", 0xb4b6b4)],
            meshes: vec![Arc::new(Mesh::cube()), Arc::new(Mesh::cylinder(24))],
            entities: vec![],
            lightmap: None,
            notes: vec![],
            vcd_scenes: BTreeMap::new(),
            sound_scripts: BTreeMap::new(),
            audio_clips: BTreeMap::new(),
            captions: BTreeMap::new(),
            environment: Environment::default(),
            space: Arc::default(),
            surface_bank: None,
        }
    }
    pub fn empty_level() -> Self {
        let mut s = Self::new("Новый уровень");
        s.materials[0].style = 1;
        s.entities.push(Entity::block(
            "Основание",
            Vec3::NEG_Z * 8.,
            Vec3::new(1024., 1024., 16.),
            0,
        ));
        s.entities
            .push(Entity::new("Игрок", Kind::Spawn, Vec3::new(-200., 0., 1.)));
        s
    }
    pub fn bounds(&self, e: &Entity) -> Bounds {
        if let Some(id) = e.mesh {
            self.meshes[id].bounds.transformed(e.transform())
        } else {
            Bounds {
                min: e.pos - Vec3::splat(8.),
                max: e.pos + Vec3::splat(8.),
            }
        }
    }
    pub fn focus(&self, c: &mut Camera, e: &Entity) {
        let b = self.bounds(e);
        c.pos = b.center() - c.forward() * b.size().length().max(85.) * 1.25;
    }
    pub fn triangles(&self) -> usize {
        self.entities
            .iter()
            .filter(|e| !e.hidden)
            .filter_map(|e| e.mesh)
            .map(|m| self.meshes[m].indices.len() / 3)
            .sum()
    }
    pub fn pick(&self, origin: Vec3, dir: Vec3) -> Option<(usize, f32)> {
        self.trace(origin, dir, f32::MAX, |_, e| !e.hidden)
            .map(|h| (h.entity, h.distance))
    }
    pub fn trace(
        &self,
        origin: Vec3,
        dir: Vec3,
        max_distance: f32,
        include: impl Fn(usize, &Entity) -> bool,
    ) -> Option<RayHit> {
        let dir = dir.try_normalize()?;
        let mut best = max_distance;
        let mut hit = None;
        for (id, e) in self.entities.iter().enumerate() {
            if e.is_background() || !include(id, e) {
                continue;
            }
            if let Some(h) = self.trace_one(id, origin, dir, best) {
                best = h.distance;
                hit = Some(h);
            }
        }
        hit
    }
    pub(crate) fn trace_one(
        &self,
        id: usize,
        origin: Vec3,
        dir: Vec3,
        mut best: f32,
    ) -> Option<RayHit> {
        let e = self.entities.get(id)?;
        let t = self.bounds(e).ray(origin, dir)?;
        if t >= best {
            return None;
        }
        let mut hit = None;
        if let Some(mesh) = e.mesh {
            let inv = e.transform().inverse();
            let p = inv.transform_point3(origin);
            let d = inv.transform_vector3(dir);
            let m = &self.meshes[mesh];
            for tri in m.indices.as_chunks::<3>().0 {
                let a = m.vertices[tri[0] as usize].pos;
                let b = m.vertices[tri[1] as usize].pos - a;
                let c = m.vertices[tri[2] as usize].pos - a;
                let v = d.cross(c);
                let det = b.dot(v);
                if det.abs() < 1e-10 {
                    continue;
                }
                let u = (p - a).dot(v) / det;
                if !(0.0..=1.0).contains(&u) {
                    continue;
                }
                let q = (p - a).cross(b);
                let w = d.dot(q) / det;
                let r = c.dot(q) / det;
                if w >= 0. && w + u <= 1. && r > 0. && r < best {
                    best = r;
                    let normal = inv
                        .transpose()
                        .transform_vector3(b.cross(c))
                        .normalize_or_zero();
                    let normal = if normal.dot(dir) > 0. {
                        -normal
                    } else {
                        normal
                    };
                    hit = Some(RayHit {
                        entity: id,
                        distance: r,
                        material: Some(e.material.unwrap_or(m.vertices[tri[0] as usize].material)),
                        normal,
                    });
                }
            }
        } else {
            hit = Some(RayHit {
                entity: id,
                distance: t,
                material: None,
                normal: -dir,
            });
        }
        hit
    }
    pub fn validate(&self) -> Result<()> {
        self.space.validate()?;
        ensure!(
            !self.materials.is_empty() && self.meshes.len() >= 2,
            "Missing base geometry"
        );
        ensure!(
            self.camera.pos.is_finite()
                && self.camera.yaw.is_finite()
                && self.camera.pitch.abs() < 90.
                && (10.0..=140.0).contains(&self.camera.fov),
            "Invalid camera"
        );
        ensure!(
            self.sun.is_finite()
                && self.sun.length() > 0.01
                && self.haze.is_finite()
                && self.sunlight.is_finite(),
            "Invalid sky"
        );
        if let Some(f) = self.environment.fog {
            ensure!(
                f.color.is_finite()
                    && f.start.is_finite()
                    && f.end.is_finite()
                    && f.end > f.start
                    && (0.0..=1.0).contains(&f.density),
                "Invalid fog"
            );
        }
        for m in &self.materials {
            ensure!(
                m.color.is_finite()
                    && m.metal.is_finite()
                    && m.roughness.is_finite()
                    && m.emission.is_finite()
                    && [m.detail.alpha_reference, m.detail.opacity]
                        .into_iter()
                        .flatten()
                        .all(|v| (0.0..=1.0).contains(&v)),
                "Invalid material"
            );
        }
        for t in self
            .materials
            .iter()
            .filter_map(|m| m.texture.as_ref())
            .chain(
                self.materials
                    .iter()
                    .filter_map(|m| m.detail.normal.as_ref()),
            )
            .chain(self.environment.skybox.iter().flatten())
            .chain(self.lightmap.iter())
        {
            ensure!(
                (1..=8192).contains(&t.width)
                    && (1..=8192).contains(&t.height)
                    && t.pixels.len() == (t.width * t.height * 4) as usize,
                "Invalid image"
            );
        }
        for m in &self.meshes {
            ensure!(
                m.bounds.min.is_finite()
                    && m.bounds.max.is_finite()
                    && m.bounds.min.cmple(m.bounds.max).all(),
                "Invalid bounds"
            );
            ensure!(
                m.vertices.iter().all(|v| v.pos.is_finite()
                    && v.normal.is_finite()
                    && v.uv.is_finite()
                    && v.lm.is_finite()
                    && (v.material as usize) < self.materials.len()),
                "Invalid vertex"
            );
            ensure!(
                m.indices.len() % 3 == 0
                    && m.indices.iter().all(|&i| (i as usize) < m.vertices.len()),
                "Invalid mesh indices"
            );
            if let Some(skel) = &m.skeleton {
                skel.validate_layers()?;
                if let Some(face) = &skel.face {
                    face.validate(m.vertices.len())?;
                }
                ensure!(
                    skel.vertices.len() == m.vertices.len(),
                    "Skeleton vertex count mismatch"
                );
                let bone_count = skel.bones.len();
                ensure!(
                    skel.attachments.len() <= 512
                        && skel
                            .attachments
                            .iter()
                            .all(|a| (a.bone as usize) < bone_count
                                && !a.name.is_empty()
                                && a.name.len() <= 256
                                && a.bind_transform.is_finite()),
                    "Повреждена точка привязки модели"
                );
                ensure!(
                    skel.bones
                        .iter()
                        .all(|b| b.parent < 0 || (b.parent as usize) < bone_count),
                    "Invalid bone parent index"
                );
                ensure!(
                    skel.vertices.iter().all(|v| v
                        .bones
                        .iter()
                        .zip(v.weights.iter())
                        .all(|(&b, &w)| w <= 0.0 || (b as usize) < bone_count)),
                    "Invalid skin bone index"
                );
            }
        }
        for e in &self.entities {
            ensure!(
                e.pos.is_finite()
                    && e.scale.is_finite()
                    && e.angles.is_finite()
                    && e.scale.min_element() > 0.0
                    && e.tint.is_finite()
                    && e.power.is_finite()
                    && e.travel.is_finite(),
                "Invalid transform on {}",
                e.name
            );
            ensure!(
                e.mesh.is_none_or(|i| i < self.meshes.len())
                    && e.material
                        .is_none_or(|i| (i as usize) < self.materials.len()),
                "Invalid asset on {}",
                e.name
            );
        }
        Ok(())
    }
    // Saving a copy in Studio and exporting a standalone game must not
    // depend on the original project. Only copy referenced surface pairs.
    fn save_surfaces(&self, path: &Path) -> Result<()> {
        let Some(bank) = &self.surface_bank else {
            return Ok(());
        };
        let target = path.with_extension("xhd");
        if target.try_exists()? && target.canonicalize()? == *bank {
            return Ok(());
        }
        fs::create_dir_all(&target)?;
        let dir = target.canonicalize()?;
        ensure!(
            dir.parent()
                == Some(
                    path.parent()
                        .unwrap_or(Path::new("."))
                        .join(".")
                        .canonicalize()?
                        .as_path()
                ),
            "Каталог XHD должен находиться рядом со сценой"
        );
        let mut bytes = 0u64;
        let mut copied = std::collections::BTreeSet::new();
        for m in &self.materials {
            let Some(id) = m.surface_id() else { continue };
            if !copied.insert(id) {
                continue;
            }
            let src = m.surface_file(bank)?;
            let dst = dir.join(format!("{id}.xhd"));
            let mut input = fs::File::open(src)?;
            let size = input.metadata()?.len();
            ensure!(
                (12..=180_000_000).contains(&size) && bytes + size <= 900_000_000,
                "Превышен размер банка XHD"
            );
            bytes += size;
            let tmp = dst.with_extension("xhd.tmp");
            let mut out = fs::File::create_new(&tmp)?;
            let result = std::io::copy(&mut (&mut input).take(size), &mut out);
            drop(out);
            if result.as_ref().ok() != Some(&size) {
                let _ = fs::remove_file(&tmp);
                result?;
                anyhow::bail!("Неполная карта XHD {id}")
            }
            if let Err(e) = fs::rename(&tmp, &dst) {
                let _ = fs::remove_file(&tmp);
                return Err(e.into());
            }
        }
        Ok(())
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        ensure!(
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("xscene")),
            "Use .xscene"
        );
        self.save_surfaces(path)?;
        let tmp = path.with_extension("xscene.tmp");
        let mut out = BufWriter::new(
            fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&tmp)?,
        );
        let write = || -> Result<()> {
            // XSC3 appends environment and sparse material extensions to XSC2.
            // Keep writing XSC2 for projects that do not use any new features.
            let details: Vec<_> = self
                .materials
                .iter()
                .enumerate()
                .filter(|(_, m)| !m.detail.is_empty())
                .map(|(i, m)| (i as u32, &m.detail))
                .collect();
            let extended = !details.is_empty()
                || self.environment.skybox.is_some()
                || self.environment.fog.is_some();
            let has_space = !self.space.is_empty();
            // XSC5 leaves the old skeleton layout intact. Append only
            // layer tables for meshes that actually use composite clips.
            let layers: Vec<_> = self
                .meshes
                .iter()
                .enumerate()
                .filter_map(|(i, m)| {
                    let rig = m.skeleton.as_ref()?;
                    (!rig.layers.is_empty()).then_some((i as u32, &rig.layers))
                })
                .collect();
            let attachments: Vec<_> = self
                .meshes
                .iter()
                .enumerate()
                .filter_map(|(i, m)| {
                    let rig = m.skeleton.as_ref()?;
                    (!rig.attachments.is_empty()).then_some((i as u32, &rig.attachments))
                })
                .collect();
            let faces: Vec<_> = self
                .meshes
                .iter()
                .enumerate()
                .filter_map(|(i, m)| Some((i as u32, m.skeleton.as_ref()?.face.as_ref()?)))
                .collect();
            out.write_all(if !faces.is_empty() {
                b"XSC7"
            } else if !attachments.is_empty() {
                b"XSC6"
            } else if !layers.is_empty() {
                b"XSC5"
            } else if has_space {
                b"XSC4"
            } else if extended {
                b"XSC3"
            } else {
                b"XSC2"
            })?;
            let mut zip = ZlibEncoder::new(out, Compression::fast());
            if !attachments.is_empty() || !faces.is_empty() {
                bincode::options().serialize_into(
                    &mut zip,
                    &(
                        self,
                        &self.environment,
                        details,
                        &self.space,
                        layers,
                        attachments,
                    ),
                )?;
                if !faces.is_empty() {
                    bincode::options().serialize_into(&mut zip, &faces)?;
                }
            } else if !layers.is_empty() {
                bincode::options().serialize_into(
                    &mut zip,
                    &(self, &self.environment, details, &self.space, layers),
                )?;
            } else if has_space {
                bincode::options()
                    .serialize_into(&mut zip, &(self, &self.environment, details, &self.space))?;
            } else if extended {
                bincode::options().serialize_into(&mut zip, &(self, &self.environment, details))?;
            } else {
                bincode::options().serialize_into(&mut zip, self)?;
            }
            let mut writer = zip.finish()?;
            writer.flush()?;
            writer.get_ref().sync_all()?;
            Ok(())
        };
        if let Err(e) = write() {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        fs::rename(&tmp, path).context("Cannot replace scene file")
    }
    pub fn load(path: &Path) -> Result<Self> {
        #[derive(Deserialize)]
        struct MeshV1 {
            vertices: Vec<Vertex>,
            indices: Vec<u32>,
            bounds: Bounds,
        }
        #[derive(Deserialize)]
        struct SceneV1 {
            name: String,
            camera: Camera,
            sun: Vec3,
            sunlight: f32,
            haze: f32,
            materials: Vec<Material>,
            meshes: Vec<Arc<MeshV1>>,
            entities: Vec<Entity>,
            lightmap: Option<Arc<Texture>>,
            notes: Vec<String>,
        }

        let mut input = BufReader::new(fs::File::open(path)?);
        let mut magic = [0; 4];
        input.read_exact(&mut magic)?;
        ensure!(
            magic[0..3] == *b"XSC" && (b'1'..=b'7').contains(&magic[3]),
            "Unknown Xscene version"
        );
        let mut stream = BufReader::new(ZlibDecoder::new(input));
        let opts = bincode::options().with_limit(1024 * 1024 * 1024);
        let version = magic[3] - b'0';
        let mut s = if version >= 3 {
            let (mut scene, env, details): (Scene, Environment, Vec<(u32, MaterialDetail)>) =
                opts.deserialize_from(&mut stream)?;
            scene.environment = env;
            if version >= 4 {
                scene.space = opts.deserialize_from(&mut stream)?;
            }
            if version >= 5 {
                let entries: Vec<(u32, crate::anim::SequenceLayers)> =
                    opts.deserialize_from(&mut stream)?;
                let mut prev = None;
                for (i, layers) in entries {
                    ensure!(
                        prev.is_none_or(|n| n < i),
                        "Повторный или несортированный индекс скелета"
                    );
                    prev = Some(i);
                    let m = scene
                        .meshes
                        .get_mut(i as usize)
                        .context("Неверный индекс модели со слоями")?;
                    let rig = Arc::make_mut(m)
                        .skeleton
                        .as_mut()
                        .context("Для слоя анимации нужен скелет")?;
                    Arc::make_mut(rig).layers = layers;
                }
            }
            if version >= 6 {
                let entries: Vec<(u32, Vec<crate::anim::Attachment>)> =
                    opts.deserialize_from(&mut stream)?;
                let mut prev = None;
                for (i, attachments) in entries {
                    ensure!(
                        prev.is_none_or(|n| n < i),
                        "Повторный или неупорядоченный индекс модели"
                    );
                    prev = Some(i);
                    let mesh = scene
                        .meshes
                        .get_mut(i as usize)
                        .context("Модель с точкой привязки не найдена")?;
                    let rig = Arc::make_mut(mesh)
                        .skeleton
                        .as_mut()
                        .context("Нет скелета для точки привязки")?;
                    Arc::make_mut(rig).attachments = attachments;
                }
            }
            if version >= 7 {
                let entries: Vec<(u32, crate::anim::flex::FaceRig)> =
                    opts.deserialize_from(&mut stream)?;
                let mut prev = None;
                for (i, face) in entries {
                    ensure!(
                        prev.is_none_or(|n| n < i),
                        "Повторный или неупорядоченный индекс мимики"
                    );
                    prev = Some(i);
                    let mesh = scene
                        .meshes
                        .get_mut(i as usize)
                        .context("Для мимики не найдена модель")?;
                    let rig = Arc::make_mut(mesh)
                        .skeleton
                        .as_mut()
                        .context("Нет скелета для мимики")?;
                    Arc::make_mut(rig).face = Some(face);
                }
            }
            let mut last = None;
            for (index, detail) in details {
                ensure!(
                    last.is_none_or(|n| n < index),
                    "Duplicate or unordered material"
                );
                last = Some(index);
                scene
                    .materials
                    .get_mut(index as usize)
                    .context("Invalid material extension index")?
                    .detail = detail;
            }
            scene
        } else if &magic == b"XSC2" {
            opts.deserialize_from::<_, Self>(&mut stream)?
        } else {
            let v1: SceneV1 = opts.deserialize_from(&mut stream)?;
            Self {
                name: v1.name,
                camera: v1.camera,
                sun: v1.sun,
                sunlight: v1.sunlight,
                haze: v1.haze,
                materials: v1.materials,
                meshes: v1
                    .meshes
                    .into_iter()
                    .map(|m| {
                        Arc::new(Mesh {
                            vertices: m.vertices.clone(),
                            indices: m.indices.clone(),
                            bounds: m.bounds,
                            skeleton: None,
                            version: 0,
                        })
                    })
                    .collect(),
                entities: v1.entities,
                lightmap: v1.lightmap,
                notes: v1.notes,
                vcd_scenes: BTreeMap::new(),
                sound_scripts: BTreeMap::new(),
                audio_clips: BTreeMap::new(),
                captions: BTreeMap::new(),
                environment: Environment::default(),
                space: Arc::default(),
                surface_bank: None,
            }
        };
        ensure!(stream.read(&mut [0])? == 0, "Unexpected scene data");
        s.validate()?;
        if s.materials.iter().any(|m| m.surface_id().is_some()) {
            let bank = path.with_extension("xhd");
            let dir = bank
                .canonicalize()
                .context("Не найден каталог карт поверхностей XHD")?;
            ensure!(
                dir.is_dir() && dir.parent() == path.canonicalize()?.parent(),
                "Каталог XHD должен находиться рядом со сценой"
            );
            for m in s.materials.iter().filter(|m| m.surface_id().is_some()) {
                m.surface_file(&dir)?;
            }
            s.surface_bank = Some(dir);
        }
        Ok(s)
    }
}

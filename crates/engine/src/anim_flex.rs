//! Declarative Source 1 vertex flexes. Convert only bounded scalar weight
//! expressions and mesh-local deltas. No callbacks or external scripts.
use super::*;

const MAX_CHANNELS: usize = 512;
const MAX_SHAPES: usize = 2048;
const MAX_PATCHES: usize = 4096;
const MAX_DELTAS: usize = 524_288;
const MAX_TERMS: usize = 128;
const FIXED_SCALE: i32 = 0x0020_0000;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Controller {
    pub name: String,
    pub min: f32,
    pub max: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Term {
    Scalar(f32),
    Input(u16),
    Weight(u16),
    Plus,
    Minus,
    Product,
    Ratio,
    Negative,
    Larger,
    Smaller,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Expression {
    pub shape: u16,
    pub terms: Vec<Term>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Delta {
    pub vertex: u32,
    pub side: u8,
    pub position: Vec3,
    pub normal: Vec3,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Patch {
    pub shape: u16,
    pub pair: Option<u16>,
    pub ramp: [f32; 4],
    pub deltas: Vec<Delta>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct FaceRig {
    pub controllers: Vec<Controller>,
    pub shapes: Vec<String>,
    pub expressions: Vec<Expression>,
    pub patches: Vec<Patch>,
}

fn bounded(v: f32) -> bool {
    v.is_finite() && v.abs() <= 16384.
}

impl Expression {
    fn sample(&self, controls: &[f32], weights: &[f32]) -> Option<f32> {
        if self.terms.len() > MAX_TERMS {
            return None;
        }
        let mut values = [0.; MAX_TERMS];
        let mut len = 0usize;
        for &term in &self.terms {
            let v = match term {
                Term::Scalar(v) if bounded(v) => v,
                Term::Input(i) => *controls.get(i as usize)?,
                Term::Weight(i) => *weights.get(i as usize)?,
                Term::Negative if len >= 1 => {
                    len -= 1;
                    -values[len]
                }
                op if len >= 2 => {
                    len -= 2;
                    let a: f32 = values[len];
                    let b: f32 = values[len + 1];
                    match op {
                        Term::Plus => a + b,
                        Term::Minus => a - b,
                        Term::Product => a * b,
                        Term::Ratio if b.abs() > 1e-5 => a / b,
                        Term::Ratio => 0.,
                        Term::Larger => a.max(b),
                        Term::Smaller => a.min(b),
                        _ => return None,
                    }
                }
                _ => return None,
            };
            if !v.is_finite() {
                return None;
            }
            values[len] = v.clamp(-16384., 16384.);
            len += 1;
        }
        (len == 1).then_some(values[0])
    }
}

fn intensity([a, b, c, d]: [f32; 4], v: f32) -> f32 {
    if v < a || v > d {
        0.
    } else if v < b {
        (v - a) / (b - a)
    } else if v <= c {
        1.
    } else {
        (d - v) / (d - c)
    }
}

impl FaceRig {
    pub fn validate(&self, vertices: usize) -> Result<()> {
        ensure!(
            self.controllers.len() <= MAX_CHANNELS
                && self.shapes.len() <= MAX_SHAPES
                && self.expressions.len() <= MAX_SHAPES
                && self.patches.len() <= MAX_PATCHES,
            "Превышен лимит мимики MDL"
        );
        let valid = |s: &str| !s.is_empty() && s.len() <= 256;
        ensure!(
            self.shapes.iter().all(|s| valid(s))
                && self
                    .controllers
                    .iter()
                    .all(|c| valid(&c.name) && bounded(c.min) && bounded(c.max) && c.min <= c.max),
            "Повреждён канал мимики"
        );
        let input = vec![0.; self.controllers.len()];
        let weights = vec![0.; self.shapes.len()];
        let shape = |i: u16| (i as usize) < self.shapes.len();
        for rule in &self.expressions {
            ensure!(
                shape(rule.shape) && rule.sample(&input, &weights).is_some(),
                "Ошибка формулы мимики"
            );
        }
        let mut left = MAX_DELTAS;
        for p in &self.patches {
            ensure!(
                shape(p.shape)
                    && p.pair.is_none_or(shape)
                    && p.ramp.iter().copied().all(bounded)
                    && p.ramp.is_sorted()
                    && p.deltas.len() <= left,
                "Ошибка формы мимики"
            );
            left -= p.deltas.len();
            for d in &p.deltas {
                ensure!(
                    (d.vertex as usize) < vertices
                        && d.position.is_finite()
                        && d.normal.is_finite()
                        && d.position.abs().max_element() <= 128.
                        && d.normal.abs().max_element() <= 8.,
                    "Ошибка вершины мимики"
                );
            }
        }
        Ok(())
    }

    pub fn weights(&self, controls: &[f32]) -> Vec<f32> {
        let mut weights = vec![0.; self.shapes.len().min(MAX_SHAPES)];
        for rule in self.expressions.iter().take(MAX_SHAPES) {
            if let Some(value) = rule.sample(controls, &weights)
                && let Some(dst) = weights.get_mut(rule.shape as usize)
            {
                *dst = value;
            }
        }
        weights
    }

    pub(super) fn apply(&self, weights: &[f32], vertices: &mut [Vertex]) {
        for patch in &self.patches {
            let sample = |id: u16| {
                weights
                    .get(id as usize)
                    .map_or(0., |&v| intensity(patch.ramp, v))
            };
            let a = sample(patch.shape);
            let b = patch.pair.map_or(a, sample);
            if a.max(b) < 0.0001 {
                continue;
            }
            for d in &patch.deltas {
                let w = a + (b - a) * (d.side as f32 / 255.);
                if let Some(vertex) = vertices.get_mut(d.vertex as usize) {
                    vertex.pos += d.position * w;
                    vertex.normal += d.normal * w;
                }
            }
        }
    }
}

fn usize_at(data: &[u8], at: usize) -> Option<usize> {
    usize::try_from(read_i32_le(data, at)?).ok()
}

// Eyelid contours are driven by a weighted height, not by the raw
// controller value. The middle target is typically far from zero.
fn lid_expression(data: &[u8], eye: usize, lid: usize, shapes: usize) -> Option<Expression> {
    let id = |at| usize_at(data, at).filter(|&i| i < shapes).map(|i| i as u16);
    let shape = id(eye + 116 + lid * 4)?;
    let mut terms = Vec::with_capacity(11);
    for i in 0..3 {
        let k = 12 * lid + 4 * i;
        let source = id(eye + 68 + k)?;
        if source == shape {
            return None;
        }
        let height = read_f32_le(data, eye + 92 + k).filter(|v| v.abs() <= 16.)?;
        terms.extend([Term::Weight(source), Term::Scalar(height), Term::Product]);
        if i > 0 {
            terms.push(Term::Plus);
        }
    }
    Some(Expression { shape, terms })
}

fn component(raw: [u8; 2], scale: Option<f32>) -> f32 {
    // Older MDLs use binary16. Treating their sign bit as the sign
    // of a fixed-point displacement can move vertices across the head.
    match scale {
        Some(scale) => i16::from_le_bytes(raw) as f32 * scale,
        None => half::f16::from_le_bytes(raw).to_f32(),
    }
}
fn name(data: &[u8], base: usize, offset: usize) -> Option<String> {
    read_rel_cstr(data, base, read_i32_le(data, base + offset)?).map(|s| s.to_ascii_lowercase())
}
fn expression(data: &[u8], base: usize) -> Option<Expression> {
    let shape = u16::try_from(usize_at(data, base)?).ok()?;
    let count = usize_at(data, base + 4)?;
    if !(1..=MAX_TERMS).contains(&count) {
        return None;
    }
    let start = base.checked_add(usize_at(data, base + 8)?)?;
    let mut terms = Vec::with_capacity(count);
    for i in 0..count {
        let at = start.checked_add(i * 8)?;
        let index = || u16::try_from(usize_at(data, at + 4)?).ok();
        terms.push(match usize_at(data, at)? {
            1 => Term::Scalar(read_f32_le(data, at + 4)?),
            2 => Term::Input(index()?),
            3 => Term::Weight(index()?),
            4 => Term::Plus,
            5 => Term::Minus,
            6 => Term::Product,
            7 => Term::Ratio,
            8 => Term::Negative,
            13 => Term::Larger,
            14 => Term::Smaller,
            _ => return None,
        });
    }
    Some(Expression { shape, terms })
}

pub(super) struct Reader<'a> {
    data: &'a [u8],
    scale: Option<f32>,
    left: usize,
    rig: FaceRig,
}

impl<'a> Reader<'a> {
    pub(super) fn new(data: &'a [u8]) -> Option<Self> {
        let n = |i| usize_at(data, i);
        let (shapes, channels, rules) = (n(260)?, n(268)?, n(276)?);
        if !(1..=MAX_SHAPES).contains(&shapes)
            || !(1..=MAX_CHANNELS).contains(&channels)
            || rules > MAX_SHAPES
        {
            return None;
        }
        let scale = if read_i32_le(data, 152)? & FIXED_SCALE != 0 {
            Some(read_f32_le(data, 392).filter(|v| (1e-8..=0.01).contains(v))?)
        } else {
            None
        };
        let mut rig = FaceRig::default();
        for i in 0..shapes {
            rig.shapes.push(name(data, n(264)? + i * 4, 0)?);
        }
        for i in 0..channels {
            let at = n(272)? + i * 20;
            rig.controllers.push(Controller {
                name: name(data, at, 4)?,
                min: read_f32_le(data, at + 12)?,
                max: read_f32_le(data, at + 16)?,
            });
        }
        for i in 0..rules {
            if let Some(rule) = expression(data, n(280)? + i * 12) {
                rig.expressions.push(rule);
            }
        }
        rig.validate(0).ok()?;
        Some(Self {
            data,
            scale,
            left: MAX_DELTAS,
            rig,
        })
    }
    pub(super) fn mesh(
        &mut self,
        [part, choice, index]: [usize; 3],
        base: usize,
        map: &BTreeMap<usize, u32>,
    ) -> Option<()> {
        let data = self.data;
        let n = |i| usize_at(data, i);
        let p = n(236)?.checked_add(part.checked_mul(16)?)?;
        let model = p
            .checked_add(n(p + 12)?)?
            .checked_add(choice.checked_mul(148)?)?;
        let mesh = model
            .checked_add(n(model + 76)?)?
            .checked_add(index.checked_mul(116)?)?;
        if index == 0
            && let Some(eyes) = model.checked_add(n(model + 104)?)
        {
            for i in 0..n(model + 100)?.min(16) {
                for lid in 0..2 {
                    if let Some(expr) =
                        lid_expression(data, eyes + 172 * i, lid, self.rig.shapes.len())
                        && self.rig.expressions.len() < MAX_SHAPES
                        && !self.rig.expressions.iter().any(|x| x.shape == expr.shape)
                    {
                        self.rig.expressions.push(expr);
                    }
                }
            }
        }
        let count = n(mesh + 16)?;
        if count > MAX_SHAPES || count > MAX_PATCHES - self.rig.patches.len() {
            return None;
        }
        let first = mesh.checked_add(n(mesh + 20)?)?;
        for i in 0..count {
            let at = first + i * 60;
            let shape = u16::try_from(n(at)?).ok()?;
            let ramp = [
                read_f32_le(data, at + 4)?,
                read_f32_le(data, at + 8)?,
                read_f32_le(data, at + 12)?,
                read_f32_le(data, at + 16)?,
            ];
            let pair = u16::try_from(n(at + 28)?).ok()?;
            let stride = match data.get(at + 32)? {
                0 => 16,
                1 => 18,
                _ => return None,
            };
            let start = at.checked_add(n(at + 24)?)?;
            let len = n(at + 20)?;
            if len > self.left || len > 65_536 {
                return None;
            }
            self.left -= len;
            let records = data.get(start..start.checked_add(len * stride)?)?;
            let mut deltas = Vec::with_capacity(len.min(map.len()));
            for bytes in records.chunks_exact(stride) {
                let local = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
                let Some(&vertex) = map.get(&base.checked_add(local)?) else {
                    continue;
                };
                let f = |j: usize| component([bytes[j], bytes[j + 1]], self.scale);
                let vec = |j| Vec3::new(f(j), f(j + 2), f(j + 4));
                deltas.push(Delta {
                    vertex,
                    side: bytes[3],
                    position: vec(4),
                    normal: vec(10),
                });
            }
            if !deltas.is_empty() {
                self.rig.patches.push(Patch {
                    shape,
                    pair: (pair != 0).then_some(pair),
                    ramp,
                    deltas,
                });
            }
        }
        Some(())
    }
    pub(super) fn finish(self, vertices: usize) -> Option<FaceRig> {
        self.rig.validate(vertices).ok()?;
        (!self.rig.patches.is_empty()).then_some(self.rig)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_and_fixed_point_models_decode_to_the_same_signed_displacement() {
        for v in [-0.25f32, 0., 0.375] {
            let old = half::f16::from_f32(v).to_le_bytes();
            let fixed = ((v * 4096.) as i16).to_le_bytes();
            assert_eq!(component(old, None), v);
            assert_eq!(component(fixed, Some(1. / 4096.)), v);
        }
    }
    #[test]
    fn eyes_use_authored_neutral_height_and_blink_targets() {
        let mut data = [0u8; 172];
        for (i, height) in [-0.2f32, 0.125, 0.25].into_iter().enumerate() {
            data[68 + 4 * i..72 + 4 * i].copy_from_slice(&(i as u32 + 1).to_le_bytes());
            data[92 + 4 * i..96 + 4 * i].copy_from_slice(&height.to_le_bytes());
        }
        let rule = lid_expression(&data, 0, 0, 4).unwrap();
        assert_eq!(rule.sample(&[], &[0., 0., 1., 0.]), Some(0.125));
        assert_eq!(rule.sample(&[], &[0., 1., 0., 0.]), Some(-0.2));
        assert_eq!(rule.sample(&[], &[0., 0., 0.5, 0.5]), Some(0.1875));
        assert!(lid_expression(&data[..120], 0, 1, 4).is_none());
    }
}

//! Cache edits in absolute grid coordinates, independent of the current
//! simulation window. Store only altered 64 cm patches. Shared pages keep
//! checkpoints cheap and identical after arbitrarily long trips.
use super::strata::Core;
use super::*;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Change {
    dz: f32,
    skin: Surface,
}
type Page = Arc<[Change]>;
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub(crate) struct SoilMemory {
    pages: BTreeMap<(i32, i32), Page>,
    sections: BTreeMap<(i32, i32), Vec<(u16, Core)>>,
}

impl SoilMemory {
    pub(crate) fn nearby(&self, p: Vec2) -> bool {
        if self.pages.is_empty() {
            return false;
        }
        let (x, y) = Self::origin(Self::snap(p));
        self.pages
            .range((x, y)..=(x + COLS as i32, y + ROWS as i32))
            .any(|(&(a, b), _)| a < x + COLS as i32 && (y..y + ROWS as i32).contains(&b))
    }
    pub(crate) fn snapshot(
        &self,
        load: &EarthLoad,
        config: crate::wild::Config,
    ) -> anyhow::Result<Vec<u8>> {
        use bincode::Options;
        let mut bytes = Vec::from(b"XSL1".as_slice());
        let header = (
            config.layout.marker(),
            config.seed,
            config.span,
            config.density,
            config.relief,
        );
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        bincode::DefaultOptions::new()
            .with_limit(134217728)
            .serialize_into(&mut encoder, &(header, self, load))?;
        let body = encoder.finish()?;
        bytes.extend(crc32fast::hash(&body).to_le_bytes());
        bytes.extend(body);
        Ok(bytes)
    }
    pub(crate) fn restore(
        bytes: &[u8],
        config: crate::wild::Config,
    ) -> anyhow::Result<(Self, EarthLoad)> {
        use anyhow::ensure;
        use bincode::Options;
        use std::io::Read;
        ensure!(
            (9..=134217728).contains(&bytes.len()) && bytes.starts_with(b"XSL1"),
            "Неверный формат снимка грунта"
        );
        ensure!(
            bytes[4..8] == crc32fast::hash(&bytes[8..]).to_le_bytes(),
            "Снимок грунта повреждён"
        );
        let decoder = flate2::read::ZlibDecoder::new(&bytes[8..]);
        let mut body = Vec::new();
        decoder.take(134217729).read_to_end(&mut body)?;
        ensure!(body.len() <= 134217728, "Слишком большой снимок грунта");
        type MapId = (String, u32, u32, f32, f32);
        let (id, soil, load): (MapId, Self, EarthLoad) = bincode::DefaultOptions::new()
            .with_limit(134217728)
            .reject_trailing_bytes()
            .deserialize(&body)?;
        ensure!(
            id == (
                config.layout.marker().to_owned(),
                config.seed,
                config.span,
                config.density,
                config.relief
            ),
            "Снимок относится к другой карте"
        );
        ensure!(load.valid(), "Некорректное содержимое лопаты");
        for (&(x, y), page) in &soil.pages {
            ensure!(
                x.unsigned_abs() < 20000 && y.unsigned_abs() < 20000 && page.len() == TILE * TILE,
                "Неверный участок грунта"
            );
            for sample in page.iter() {
                let a = sample.skin;
                ensure!(
                    (-2.0..=8.).contains(&sample.dz)
                        && [a.wet, a.film, a.churn, a.packed]
                            .into_iter()
                            .all(|v| (-0.00001..=1.00001).contains(&v)),
                    "Повреждена поверхность грунта"
                );
            }
        }
        for (key, cols) in &soil.sections {
            let page = soil
                .pages
                .get(key)
                .ok_or_else(|| anyhow::anyhow!("Участок без поверхности"))?;
            let mut last = None;
            for (k, c) in cols {
                ensure!(
                    last.is_none_or(|n| n < *k)
                        && (*k as usize) < page.len()
                        && c.valid()
                        && (page[*k as usize].dz - c.floor()).abs() < 0.001,
                    "Некорректные слои грунта"
                );
                last = Some(*k);
            }
        }
        Ok((soil, load))
    }
    pub(crate) fn len(&self) -> usize {
        self.pages.len()
    }
    pub(crate) fn snap(xy: Vec2) -> Vec2 {
        let step = CELL * TILE as f32 * 6.;
        (xy / step).round() * step
    }
    fn origin(xy: Vec2) -> (i32, i32) {
        let p = ((xy - EXTENT) / (CELL * TILE as f32)).round().as_ivec2();
        (p.x, p.y)
    }
    fn index(t: usize, k: usize) -> usize {
        (t / COLS * TILE + k / TILE) * WIDTH + t % COLS * TILE + k % TILE
    }
    pub(crate) fn store(&mut self, xy: Vec2, g: &Ground) {
        self.record(xy, g, false);
    }
    // A snapshot holding fluid must retain wet pores even when the dry
    // elevation did not change. Normal streaming still uses sparse pages.
    pub(crate) fn store_wet(&mut self, xy: Vec2, g: &Ground) {
        self.record(xy, g, true);
    }
    fn record(&mut self, xy: Vec2, g: &Ground, wet: bool) {
        let (ox, oy) = Self::origin(xy);
        let mut sections = BTreeMap::<_, Vec<_>>::new();
        for (i, c) in g.strata.cores.iter() {
            let (x, y) = (i % WIDTH, i / WIDTH);
            if x + 1 == WIDTH || y + 1 == HEIGHT {
                continue;
            }
            let k = (y % TILE) * TILE + x % TILE;
            sections
                .entry((ox + (x / TILE) as i32, oy + (y / TILE) as i32))
                .or_default()
                .push((k as u16, c.clone()));
        }
        for t in 0..COLS * ROWS {
            let key = (ox + (t % COLS) as i32, oy + (t / COLS) as i32);
            self.sections.remove(&key);
            let mut changed = if let Some(data) = sections.remove(&key) {
                self.sections.insert(key, data);
                true
            } else {
                false
            };
            for k in 0..TILE * TILE {
                let i = Self::index(t, k);
                let a = g.skin[i];
                if g.z[i] != g.initial[i]
                    || a.churn > 0.0001
                    || a.packed > 0.
                    || (a.film > 0.03 && a.film < 0.98)
                {
                    changed = true;
                    break;
                }
            }
            if !wet && !changed {
                self.pages.remove(&key);
                continue;
            }
            let packed = (0..TILE * TILE)
                .map(|k| {
                    let i = Self::index(t, k);
                    Change {
                        dz: g.z[i] - g.initial[i],
                        skin: g.skin[i],
                    }
                })
                .collect::<Vec<_>>();
            self.pages.insert(key, packed.into());
        }
    }

    pub(crate) fn load(
        &self,
        xy: Vec2,
        sample: impl Fn(Vec2) -> (f32, f32, f32, Soil) + Sync,
    ) -> Ground {
        let mut z = vec![0.; WIDTH * HEIGHT];
        let mut skin = vec![Surface::default(); WIDTH * HEIGHT];
        let mut host = vec![Soil::default(); WIDTH * HEIGHT];
        z.par_chunks_mut(WIDTH)
            .zip(skin.par_chunks_mut(WIDTH))
            .zip(host.par_chunks_mut(WIDTH))
            .enumerate()
            .for_each(|(y, ((row, state), kinds))| {
                for (x, (h, a)) in row.iter_mut().zip(state).enumerate() {
                    let p = Ground::point(y * WIDTH + x);
                    let (elevation, wet, film, kind) = sample(p);
                    kinds[x] = kind;
                    *h = elevation;
                    a.wet = wet;
                    a.film = film;
                }
            });
        let mut g = Ground {
            datum: xy,
            strata: Strata {
                host,
                ..Default::default()
            },
            initial: z.clone(),
            z,
            skin,
            active: vec![0; COLS * ROWS],
            dirty: vec![false; COLS * ROWS],
            epoch: 0,
            removed: 0.,
            deposited: 0.,
        };
        let (ox, oy) = Self::origin(xy);
        let mut delta = 0.;
        // The last vertex belongs to the next page. Read that shared row
        // too so stepping on a window boundary never duplicates a berm.
        for y in 0..=ROWS {
            for x in 0..=COLS {
                let Some(page) = self.pages.get(&(ox + x as i32, oy + y as i32)) else {
                    continue;
                };
                let mut displaced = false;
                if let Some(data) = self.sections.get(&(ox + x as i32, oy + y as i32)) {
                    for &(k, ref c) in data {
                        let k = k as usize;
                        if (y == ROWS && k / TILE != 0) || (x == COLS && !k.is_multiple_of(TILE)) {
                            continue;
                        }
                        let i = (y * TILE + k / TILE) * WIDTH + x * TILE + k % TILE;
                        g.strata.cores.insert(i, c.clone());
                        if !c.suspended().is_empty() {
                            g.strata.open.insert(i);
                        }
                        displaced = true;
                    }
                }
                for (k, v) in page.iter().enumerate() {
                    if (y == ROWS && k / TILE != 0) || (x == COLS && !k.is_multiple_of(TILE)) {
                        continue;
                    }
                    let i = (y * TILE + k / TILE) * WIDTH + x * TILE + k % TILE;
                    g.z[i] += v.dz;
                    g.skin[i] = v.skin;
                    displaced |= v.dz != 0.;
                    delta += f64::from(g.z[i] - g.initial[i]) + f64::from(v.skin.packed);
                }
                if displaced && x < COLS && y < ROWS {
                    g.dirty[y * COLS + x] = true;
                    g.active[y * COLS + x] = 8;
                    g.epoch = 1;
                }
            }
        }
        g.strata.initial_pores = g.deep_water_m3();
        delta += g.hanging_height();
        g.deposited = delta.max(0.) * f64::from(AREA);
        g.removed = (-delta).max(0.) * f64::from(AREA);
        g
    }
}

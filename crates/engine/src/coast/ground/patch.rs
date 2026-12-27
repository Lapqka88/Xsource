//! Cache edits in absolute grid coordinates, independent of the current
//! simulation window. Store only altered 64 cm patches. Shared pages keep
//! checkpoints cheap and identical after arbitrarily long trips.
use super::*;
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
struct Change {
    dz: f32,
    skin: Surface,
}
type Page = Arc<[Change]>;
#[derive(Clone, Default, Debug)]
pub(crate) struct SoilMemory {
    pages: BTreeMap<(i32, i32), Page>,
}

impl SoilMemory {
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
        let (ox, oy) = Self::origin(xy);
        for t in 0..COLS * ROWS {
            let key = (ox + (t % COLS) as i32, oy + (t / COLS) as i32);
            let mut changed = false;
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
            if !changed {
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

    pub(crate) fn load(&self, xy: Vec2, sample: impl Fn(Vec2) -> (f32, f32, f32) + Sync) -> Ground {
        let mut z = vec![0.; WIDTH * HEIGHT];
        let mut skin = vec![Surface::default(); WIDTH * HEIGHT];
        z.par_chunks_mut(WIDTH)
            .zip(skin.par_chunks_mut(WIDTH))
            .enumerate()
            .for_each(|(y, (row, state))| {
                for (x, (h, a)) in row.iter_mut().zip(state).enumerate() {
                    let p = Ground::point(y * WIDTH + x);
                    let (elevation, wet, film) = sample(p);
                    *h = elevation;
                    a.wet = wet;
                    a.film = film;
                }
            });
        let mut g = Ground {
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
                for (k, v) in page.iter().enumerate() {
                    if (y == ROWS && k / TILE != 0) || (x == COLS && k % TILE != 0) {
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
        g.deposited = delta.max(0.) * f64::from(AREA);
        g.removed = (-delta).max(0.) * f64::from(AREA);
        g
    }
}

//! Sparse vertical sections. A run of 64 consecutive samples uses one
//! occupancy word. A pristine bed does not allocate a directory or sections.
//! Bit order is global node order, also used by snapshots and pair fluxes.
use super::{Core, HEIGHT, WIDTH};

const N: usize = u64::BITS as usize;

#[derive(Clone, Debug, Default)]
struct Page {
    live: u64,
    cells: Option<Box<[Core; N]>>,
}

#[derive(Clone, Debug, Default)]
pub(in crate::coast::ground) struct Sections(Vec<Page>);

fn nodes(page: usize, mut word: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if word == 0 {
            return None;
        }
        let pos = word.trailing_zeros() as usize;
        word &= word - 1;
        Some(page * N + pos)
    })
}

impl Sections {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[inline]
    pub fn get(&self, i: usize) -> Option<&Core> {
        let page = self.0.get(i / N)?;
        if page.live & (1 << (i % N)) == 0 {
            return None;
        }
        Some(&page.cells.as_ref()?[i % N])
    }

    #[inline]
    pub fn get_mut(&mut self, i: usize) -> Option<&mut Core> {
        let page = self.0.get_mut(i / N)?;
        if page.live & (1 << (i % N)) == 0 {
            return None;
        }
        Some(&mut page.cells.as_mut()?[i % N])
    }

    pub fn insert(&mut self, i: usize, c: Core) {
        debug_assert!(i < WIDTH * HEIGHT);
        if self.0.is_empty() {
            self.0
                .resize_with((WIDTH * HEIGHT).div_ceil(N), Page::default);
        }
        let page = &mut self.0[i / N];
        let cells = page
            .cells
            .get_or_insert_with(|| Box::new(std::array::from_fn(|_| Core(Vec::new()))));
        cells[i % N] = c;
        page.live |= 1 << (i % N);
    }

    pub fn iter(&self) -> impl Iterator<Item = (usize, &Core)> {
        self.0.iter().enumerate().flat_map(|(k, page)| {
            nodes(k, page.live).map(move |i| (i, &page.cells.as_ref().unwrap()[i % N]))
        })
    }

    pub fn values(&self) -> impl Iterator<Item = &Core> {
        self.iter().map(|(_, c)| c)
    }

    pub fn pages(&self) -> std::ops::Range<usize> {
        0..self.0.len()
    }

    /// Each column exchanges water once in eight ticks. Copy the word
    /// first so the caller can update both endpoints while iterating.
    pub fn phase(&self, page: usize, tick: u64) -> impl Iterator<Item = usize> + use<> {
        let mask = 0x0101_0101_0101_0101u64 << (tick.wrapping_neg() & 7);
        nodes(page, self.0[page].live & mask)
    }
}

impl std::ops::Index<usize> for Sections {
    type Output = Core;
    fn index(&self, i: usize) -> &Core {
        self.get(i).expect("missing soil section")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_and_snapshot_order_ignore_allocation_order() {
        let mut sections = Sections::default();
        let mut indices: Vec<_> = (0..WIDTH * HEIGHT).step_by(127).collect();
        indices.extend([1, 63, 64, 65, WIDTH * HEIGHT - 1]);
        for &i in indices.iter().rev() {
            sections.insert(i, Core(Vec::new()));
        }
        indices.sort_unstable();
        indices.dedup();
        let copy = sections.clone();
        assert!(copy.iter().map(|(i, _)| i).eq(indices.iter().copied()));
        for tick in 0..8 {
            let active = copy.pages().flat_map(|p| copy.phase(p, tick));
            assert!(
                active.eq(indices
                    .iter()
                    .copied()
                    .filter(|&i| (i as u64 + tick).is_multiple_of(8)))
            );
        }
    }
}

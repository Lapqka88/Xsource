//! Fine, independent patches at the last edited reaches. A patch touching
//! the player's grid is a handoff buffer, never a second solver on those cells.
use super::*;
use crate::coast::{EXTENT, EarthLoad, SoilMemory, WaterState};
use anyhow::{Result, ensure};
use bincode::Options;
use serde::{Deserialize, Serialize};
use std::io::Read;

const KEEP: usize = 2;
const LIMIT: usize = 128 * 1024 * 1024;

impl Shore {
    pub(super) fn intersects(&self, center: Vec2) -> bool {
        self.local(center).abs().cmple(EXTENT * 2.).all()
    }
    fn merge(&mut self, newer: &Shore) {
        self.water
            .overlay(self.origin, &newer.water, newer.origin, &self.ground);
    }
}

impl Wilderness {
    pub fn reach_at(&self, p: Vec2) -> Option<&Shore> {
        self.shore
            .as_deref()
            .filter(|s| s.contains(p))
            .or_else(|| self.reaches.iter().find(|s| s.contains(p)))
    }

    pub fn remote_reaches(&self) -> impl Iterator<Item = &Shore> {
        self.reaches.iter().filter(|s| {
            !self
                .shore
                .as_ref()
                .is_some_and(|local| local.intersects(s.origin.truncate()))
        })
    }

    pub(super) fn publish_beds(&mut self, center: Vec2) {
        for s in &self.reaches {
            if s.intersects(center)
                || self
                    .shore
                    .as_ref()
                    .is_some_and(|local| local.intersects(s.origin.truncate()))
            {
                self.memory.store_wet(s.origin.truncate(), &s.ground);
            }
        }
        if let Some(old) = &self.shore {
            if old.tracked
                || self
                    .reaches
                    .iter()
                    .any(|s| s.intersects(old.origin.truncate()))
            {
                self.memory.store_wet(old.origin.truncate(), &old.ground);
            } else {
                self.memory.store(old.origin.truncate(), &old.ground);
            }
        }
    }

    pub(super) fn retain_reach(&mut self, mut s: Shore) {
        if self
            .reaches
            .iter()
            .any(|old| old.intersects(s.origin.truncate()))
        {
            return;
        }
        if self.reaches.len() == KEEP {
            let retired = self.reaches.remove(0);
            // A foreground overlap has already been published last. Do not
            // overwrite the newer version of its bed with an older strip.
            if !self
                .shore
                .as_ref()
                .is_some_and(|local| local.intersects(retired.origin.truncate()))
            {
                self.memory
                    .store_wet(retired.origin.truncate(), &retired.ground);
            }
        }
        s.tracked = true;
        self.reaches.push(s);
    }

    pub(super) fn handoff(&mut self, target: Option<Vec2>) {
        let old = self.shore.take();
        // Keep the last shared strip current during an ordinary walk. Reload
        // the substrate too, including new cavities cut since the previous move.
        if let Some(s) = old.as_deref() {
            for r in self
                .reaches
                .iter_mut()
                .filter(|r| r.intersects(s.origin.truncate()))
            {
                r.ground = Shore::load_bed(&self.world, &self.memory, r.origin.truncate()).1;
                r.merge(s);
            }
        }
        if let Some(center) = target {
            if let Some(i) = self
                .reaches
                .iter()
                .position(|s| s.origin.truncate() == center)
            {
                self.shore = Some(Box::new(self.reaches.remove(i)));
            } else {
                let previous = old.as_deref().filter(|s| s.intersects(center));
                let mut next =
                    Shore::create(&self.world, &self.memory, center, previous, &self.waves);
                for r in self.reaches.iter().filter(|s| s.intersects(center)) {
                    next.merge(r);
                }
                self.shore = Some(Box::new(next));
            }
        }
        if let Some(s) = old
            && s.tracked
        {
            self.retain_reach(*s);
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Record {
    center: Vec2,
    tracked: bool,
    water: WaterState,
}

pub(super) struct Restore {
    pub pages: SoilMemory,
    pub load: EarthLoad,
    pub near: Option<Box<Shore>>,
    pub far: Vec<Shore>,
}

impl Wilderness {
    pub(super) fn save_reaches(&self) -> Result<Vec<u8>> {
        let mut pages = self.memory.clone();
        let mut records = Vec::new();
        // Write the foreground last. Its cells own any shared strip.
        for s in self.reaches.iter().chain(self.shore.as_deref()) {
            let center = s.origin.truncate();
            pages.store_wet(center, &s.ground);
            records.push(Record {
                center,
                tracked: s.tracked,
                water: s.water.history(),
            });
        }
        let soil = pages.snapshot(&self.earth, self.world.config)?;
        if records.is_empty() {
            return Ok(soil);
        }
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        bincode::DefaultOptions::new()
            .with_limit(LIMIT as u64)
            .serialize_into(&mut encoder, &(self.shore.is_some(), records))?;
        let water = encoder.finish()?;
        ensure!(
            soil.len() + water.len() + 12 <= LIMIT,
            "Слишком большой снимок долины"
        );
        let mut bytes = Vec::from(b"XSL2".as_slice());
        bytes.extend((soil.len() as u32).to_le_bytes());
        bytes.extend(crc32fast::hash(&water).to_le_bytes());
        bytes.extend(soil);
        bytes.extend(water);
        Ok(bytes)
    }

    pub(super) fn read_reaches(&self, bytes: &[u8]) -> Result<Restore> {
        if bytes.starts_with(b"XSL1") {
            let (pages, load) = SoilMemory::restore(bytes, self.world.config)?;
            return Ok(Restore {
                pages,
                load,
                near: None,
                far: vec![],
            });
        }
        ensure!(
            bytes.starts_with(b"XSL2") && (13..=LIMIT).contains(&bytes.len()),
            "Неверный снимок долины"
        );
        let size = u32::from_le_bytes(bytes[4..8].try_into()?) as usize;
        ensure!(size < bytes.len() - 12, "Неверный размер снимка грунта");
        let (soil, water) = bytes[12..].split_at(size);
        ensure!(
            bytes[8..12] == crc32fast::hash(water).to_le_bytes(),
            "Снимок воды повреждён"
        );
        let (pages, load) = SoilMemory::restore(soil, self.world.config)?;
        let mut raw = Vec::new();
        const MAX_WATER: usize = 12 * 1024 * 1024;
        flate2::read::ZlibDecoder::new(water)
            .take((MAX_WATER + 1) as u64)
            .read_to_end(&mut raw)?;
        ensure!(raw.len() <= MAX_WATER, "Слишком большой снимок воды");
        let (has_near, records): (bool, Vec<Record>) = bincode::DefaultOptions::new()
            .with_limit(MAX_WATER as u64)
            .reject_trailing_bytes()
            .deserialize(&raw)?;
        ensure!(
            (1..=KEEP + usize::from(has_near)).contains(&records.len()),
            "Неверное число участков воды"
        );
        let mut far = Vec::<Shore>::new();
        let n = records.len();
        for (i, record) in records.into_iter().enumerate() {
            let c = record.center;
            ensure!(
                c.is_finite()
                    && c.abs().max_element() <= self.world.config.span as f32 * 0.5 + 4.
                    && c == SoilMemory::snap(c),
                "Неверное положение участка воды"
            );
            ensure!(
                !far.iter()
                    .any(|s| s.origin.truncate() == c
                        || ((!has_near || i + 1 < n) && s.intersects(c))),
                "Перекрывающиеся участки воды"
            );
            let mut s = Shore::create(&self.world, &pages, c, None, &self.waves);
            s.water.restore_water(record.water, &s.ground)?;
            s.tracked = record.tracked;
            far.push(s);
        }
        let near = if has_near {
            far.pop().map(Box::new)
        } else {
            None
        };
        Ok(Restore {
            pages,
            load,
            near,
            far,
        })
    }
}

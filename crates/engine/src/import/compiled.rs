//! Read the Source 1 VSIF string pool and just the BVCD records named by
//! local map entities. Only event data understood by Xsource is retained.
use anyhow::{Context, Result, ensure};
use lzma_rust2::LzmaReader;
use std::{collections::HashMap, fmt::Write, io::Read};

const MAX_SCENE: usize = 4 << 20;
const MAX_EVENTS: usize = 4096;
const MAX_STR: usize = 4096;

struct Stream<'a>(&'a [u8]);
impl<'a> Stream<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (value, rest) = self
            .0
            .split_at_checked(n)
            .context("Оборванная запись BVCD")?;
        self.0 = rest;
        Ok(value)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn word(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?))
    }
    fn int(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }
    fn time(&mut self) -> Result<f32> {
        let value = f32::from_bits(self.int()?);
        ensure!(
            value.is_finite() && (-3600.0..=86400.).contains(&value),
            "Неверное время BVCD"
        );
        Ok(value.max(0.))
    }
    fn skip_array(&mut self, stride: usize) -> Result<()> {
        let count = self.byte()? as usize;
        self.take(stride * count)?;
        Ok(())
    }
    fn flex(&mut self) -> Result<()> {
        self.take(2)?;
        let flags = self.byte()?;
        self.take(8)?;
        for _ in 0..if flags & 2 != 0 { 2 } else { 1 } {
            let count = self.word()? as usize;
            self.take(count * 7)?;
        }
        Ok(())
    }
}

struct Record {
    start: usize,
    size: usize,
    summary: usize,
}
pub(super) struct Image<'a> {
    raw: &'a [u8],
    pool: Vec<usize>,
    records: HashMap<u32, Record>,
}
fn key(path: &str) -> u32 {
    let name = path
        .trim_start_matches(['/', '\\'])
        .replace('/', "\\")
        .to_ascii_lowercase();
    let name = name.strip_prefix("scenes\\").unwrap_or(&name);
    crc32fast::hash(format!("scenes\\{name}").as_bytes())
}
fn decompress(data: &[u8]) -> Result<Vec<u8>> {
    ensure!(data.len() <= MAX_SCENE, "Слишком большая запись сцены");
    let Some(body) = data.strip_prefix(b"LZMA") else {
        return Ok(data.to_vec());
    };
    let mut reader = Stream(body);
    let length = reader.int()? as usize;
    let packed = reader.int()? as usize;
    let props = reader.byte()?;
    let dict = reader.int()?;
    ensure!(
        length <= MAX_SCENE && dict <= 64 << 20 && packed <= MAX_SCENE,
        "Превышен лимит распаковки сцены"
    );
    let decoder =
        LzmaReader::new_with_props(reader.take(packed)?, length as u64, props, dict, None)?;
    let mut output = Vec::with_capacity(length);
    decoder.take(length as u64 + 1).read_to_end(&mut output)?;
    ensure!(output.len() == length, "Повреждена сжатая сцена");
    Ok(output)
}
impl<'a> Image<'a> {
    pub fn open(raw: &'a [u8]) -> Result<Self> {
        let mut input = Stream(raw);
        ensure!(
            input.take(4)? == b"VSIF" && matches!(input.int()?, 2 | 3),
            "Неверный заголовок scenes.image"
        );
        let count = input.int()? as usize;
        let strings = input.int()? as usize;
        let offset = input.int()? as usize;
        ensure!(
            count <= 262144 && strings <= 65536 && offset >= 20 + strings * 4,
            "Неверные размеры VSIF"
        );
        let mut pool = Vec::with_capacity(strings);
        for _ in 0..strings {
            let start = input.int()? as usize;
            ensure!(
                start >= 20 + strings * 4 && start < offset,
                "Смещение строки за границами VSIF"
            );
            pool.push(start);
        }
        let mut table = Stream(raw.get(offset..).context("Нет таблицы сцен")?);
        ensure!(table.0.len() >= count * 16, "Оборвана таблица сцен");
        let mut records = HashMap::with_capacity(count);
        for _ in 0..count {
            let hash = table.int()?;
            let start = table.int()? as usize;
            let size = table.int()? as usize;
            let summary = table.int()? as usize;
            ensure!(
                start.checked_add(size).is_some_and(|v| v <= raw.len()) && summary <= raw.len(),
                "Запись VSIF вне файла"
            );
            records.insert(
                hash,
                Record {
                    start,
                    size,
                    summary,
                },
            );
        }
        Ok(Self { raw, pool, records })
    }

    fn string(&self, s: &mut Stream<'_>) -> Result<String> {
        let id = s.word()? as usize;
        if id == 65535 {
            return Ok(String::new());
        }
        let offset = *self.pool.get(id).context("Неизвестная строка BVCD")?;
        let slice = self.raw.get(offset..).context("Неверная строка BVCD")?;
        let len = slice
            .iter()
            .take(MAX_STR)
            .position(|v| *v == 0)
            .context("Длинная строка BVCD")?;
        // Keep normalized text suitable for the same parser as loose VCDs.
        Ok(String::from_utf8_lossy(&slice[..len])
            .replace('\\', "\\\\")
            .replace('"', "\\\""))
    }
    pub fn scene(&self, path: &str) -> Result<Option<String>> {
        let Some(r) = self.records.get(&key(path)) else {
            return Ok(None);
        };
        let data = decompress(&self.raw[r.start..r.start + r.size])?;
        let mut stream = Stream(&data);
        ensure!(
            stream.take(4)? == b"bvcd" && stream.byte()? == 4,
            "Неподдерживаемый вариант BVCD"
        );
        stream.take(4)?;
        let mut out = String::new();
        let mut remaining = MAX_EVENTS - 1;
        self.events(&mut stream, &mut remaining, &mut out)?;
        for _ in 0..stream.byte()? {
            let actor = self.string(&mut stream)?;
            let actor_begin = out.len();
            writeln!(out, "actor \"{actor}\" {{")?;
            for _ in 0..stream.byte()? {
                let channel = self.string(&mut stream)?;
                let channel_begin = out.len();
                writeln!(out, "channel \"{channel}\" {{")?;
                self.events(&mut stream, &mut remaining, &mut out)?;
                writeln!(out, "}}")?;
                if stream.byte()? == 0 {
                    out.truncate(channel_begin);
                }
            }
            writeln!(out, "}}")?;
            if stream.byte()? == 0 {
                out.truncate(actor_begin);
            }
        }
        stream.skip_array(5)?;
        stream.byte()?;
        if let Some(bytes) = self.raw.get(r.summary..)
            && let Ok(millis) = Stream(bytes).int()
            && millis < 86_400_000
        {
            let duration = millis as f32 / 1000.;
            writeln!(out, "event generic \"duration\" {{ time 0 {duration} }}")?;
        }
        ensure!(out.len() <= MAX_SCENE, "Слишком длинная сцена");
        Ok(Some(out))
    }
    fn events(&self, s: &mut Stream<'_>, remaining: &mut usize, out: &mut String) -> Result<()> {
        let count = s.byte()? as usize;
        ensure!(count <= *remaining, "Слишком много событий BVCD");
        *remaining -= count;
        for _ in 0..count {
            let ty = s.byte()?;
            let name = self.string(s)?;
            let start = s.time()?;
            let end = s.time()?.max(start);
            let param = self.string(s)?;
            let param2 = self.string(s)?;
            s.word()?;
            s.skip_array(5)?;
            let flags = s.byte()?;
            s.take(4)?;
            for stride in [3, 3, 4, 4] {
                s.skip_array(stride)?;
            }
            if ty == 6 {
                s.take(4)?;
            }
            if s.byte()? != 0 {
                s.take(4)?;
            }
            for _ in 0..s.byte()? {
                s.flex()?;
            }
            if ty == 5 {
                s.take(4)?;
            }
            if ty == 12 {
                s.byte()?;
            }
            if flags & 8 == 0 {
                continue;
            }
            let kind = match ty {
                3 => "lookat",
                4 => "moveto",
                5 => "speak",
                6 => "gesture",
                7 => "sequence",
                8 => "face",
                9 => "firetrigger",
                _ => continue,
            };
            writeln!(
                out,
                "event {kind} \"{name}\" {{ time {start} {end} param \"{param}\" param2 \"{param2}\" }}"
            )?;
            ensure!(out.len() <= MAX_SCENE, "Слишком длинная сцена");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Vec<u8> {
        let mut data = b"bvcd\x04\0\0\0\0\x01".to_vec();
        data.push(9);
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0.25f32.to_le_bytes());
        data.extend_from_slice(&0.3f32.to_le_bytes());
        for v in [1u16, 2, 2] {
            data.extend_from_slice(&v.to_le_bytes());
        }
        data.extend_from_slice(&[0, 8]); // empty ramp and active flag
        data.extend_from_slice(&[0; 13]); // distance, tags, relative tag, flex, actors and curve
        let mut bytes = b"VSIF".to_vec();
        let pool = b"door\0\x33\0\0";
        let table = 32 + pool.len() as u32;
        for v in [2, 1, 3, table, 32, 37, 39] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes.extend_from_slice(pool);
        for v in [
            crc32fast::hash(b"scenes\\map\\demo.vcd"),
            table + 20,
            data.len() as u32,
            table + 16,
            1200,
        ] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes.extend_from_slice(&data);
        bytes
    }
    #[test]
    fn loads_trigger_from_compiled_table() {
        let bytes = fixture();
        let index = Image::open(&bytes).unwrap();
        let text = index.scene("MAP/Demo.vcd").unwrap().unwrap();
        let vcd = crate::choreo::parse_vcd(&text).unwrap();
        assert!(
            vcd.events
                .iter()
                .any(|e| e.kind == crate::choreo::ChoreoEventKind::FireTrigger
                    && e.param == "3"
                    && e.start == 0.25)
        );
        assert_eq!(vcd.duration, 1.2);
        assert!(index.scene("missing.vcd").unwrap().is_none());
    }
    #[test]
    fn rejects_truncated_tables_and_oversize_lzma() {
        let bytes = fixture();
        for n in 0..bytes.len() {
            assert!(Image::open(&bytes[..n]).is_err());
        }
        let mut huge = b"LZMA".to_vec();
        huge.extend_from_slice(&u32::MAX.to_le_bytes());
        huge.extend_from_slice(&[0; 9]);
        assert!(decompress(&huge).is_err());
    }
}

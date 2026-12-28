//! Streaming GMAD directory. Payloads stay in the local archive.
use super::clean;
use anyhow::{Result, ensure};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
pub const MAX_ARCHIVE: u64 = 8 << 30;
pub struct Record {
    pub name: String,
    pub offset: u64,
    pub size: u64,
}
pub struct Directory {
    pub title: String,
    pub records: Vec<Record>,
}
fn number<const N: usize>(r: &mut impl Read) -> Result<[u8; N]> {
    let mut b = [0; N];
    r.read_exact(&mut b)?;
    Ok(b)
}
fn string(r: &mut impl BufRead, cap: u64) -> Result<String> {
    let mut bytes = Vec::new();
    r.take(cap + 1).read_until(0, &mut bytes)?;
    ensure!(
        bytes.pop() == Some(0),
        "Слишком длинная или оборванная строка GMA"
    );
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
pub fn index(path: &Path) -> Result<Directory> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    ensure!(len <= MAX_ARCHIVE, "Архив превышает 8 ГиБ");
    const TABLE: u64 = 32 << 20;
    let mut r = BufReader::new((&mut f).take(TABLE));
    ensure!(&number::<4>(&mut r)? == b"GMAD", "Неверный заголовок GMA");
    let [version] = number(&mut r)?;
    ensure!(version <= 3, "Версия GMA не поддерживается");
    number::<16>(&mut r)?;
    if version > 1 {
        let mut deps = 0;
        while !string(&mut r, 1024)?.is_empty() {
            deps += 1;
            ensure!(deps <= 4096, "Слишком много зависимостей GMA");
        }
    }
    let title = string(&mut r, 4096)?;
    string(&mut r, 1 << 20)?;
    string(&mut r, 4096)?;
    number::<4>(&mut r)?;
    let mut records = Vec::new();
    let mut total = 0u64;
    let mut count = 0;
    while u32::from_le_bytes(number(&mut r)?) != 0 {
        count += 1;
        ensure!(count <= 131072, "Слишком много файлов GMA");
        let raw = string(&mut r, 4096)?;
        let size = u64::from_le_bytes(number(&mut r)?);
        number::<4>(&mut r)?;
        ensure!(size <= len - total, "Оборванный файл GMA");
        if size <= 128 << 20
            && size > 0
            && !raw.contains(['\\', '\u{fffd}'])
            && let Some(name) = clean(&raw)
        {
            records.push(Record {
                name,
                offset: total,
                size,
            });
        }
        total += size;
    }
    let base = TABLE - r.get_ref().limit() - r.buffer().len() as u64;
    ensure!(total <= len - base, "Неверная граница данных GMA");
    for rec in &mut records {
        rec.offset += base;
    }
    Ok(Directory { title, records })
}
impl Record {
    pub fn script(&self, file: &mut std::fs::File) -> Result<Vec<u8>> {
        ensure!(
            self.size <= 256 << 10 && self.name.starts_with("lua/") && self.name.ends_with(".lua"),
            "Границы скрипта"
        );
        file.seek(SeekFrom::Start(self.offset))?;
        let mut bytes = vec![0; self.size as usize];
        file.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

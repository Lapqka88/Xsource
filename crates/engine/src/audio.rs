//! Headless audio decoding (WAV/IMA-ADPCM/float, MP3), soundscripts,
//! closed captions and 3D spatial stereo mixer.
use crate::Vec3;
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
use vformats::{
    Limits, keyvalues,
    soundscript::{
        normalize_script_path, parse_manifest_files, parse_sound_level_db, parse_sound_scripts,
        parse_volume, sound_wave_archive_path,
    },
};

const MAX_AUDIO_BYTES: usize = 64 * 1024 * 1024;
const IMA_STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];
const IMA_INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SoundScriptEntry {
    pub channel: String,
    pub volume: f32,
    pub pitch_min: f32,
    pub pitch_max: f32,
    pub sound_level_db: f32,
    pub waves: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AudioClip {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
    pub duration: f32,
    pub loop_start: Option<u32>,
}

fn read_u16(bytes: &[u8], off: usize) -> Option<u16> {
    let s = bytes.get(off..off.checked_add(2)?)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32(bytes: &[u8], off: usize) -> Option<u32> {
    let s = bytes.get(off..off.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn ima_step(nibble: u8, predictor: &mut i32, step_index: &mut i32) -> f32 {
    let step = IMA_STEP_TABLE[*step_index as usize];
    let mut diff = step >> 3;
    if nibble & 4 != 0 {
        diff += step;
    }
    if nibble & 2 != 0 {
        diff += step >> 1;
    }
    if nibble & 1 != 0 {
        diff += step >> 2;
    }
    if nibble & 8 != 0 {
        *predictor -= diff;
    } else {
        *predictor += diff;
    }
    *predictor = (*predictor).clamp(-32768, 32767);
    *step_index = (*step_index + IMA_INDEX_TABLE[nibble as usize]).clamp(0, 88);
    *predictor as f32 / 32768.0
}

fn decode_ima_adpcm(data: &[u8], channels: u16, block_align: usize) -> Result<Vec<f32>> {
    ensure!(
        matches!(channels, 1 | 2) && block_align >= channels as usize * 4,
        "Unsupported IMA ADPCM layout"
    );
    let mut mono = Vec::new();
    let ch = channels as usize;
    for block in data.chunks(block_align) {
        if block.len() < ch * 4 {
            break;
        }
        let mut pred = [0i32; 2];
        let mut idx = [0i32; 2];
        for c in 0..ch {
            let off = c * 4;
            pred[c] = i16::from_le_bytes([block[off], block[off + 1]]) as i32;
            idx[c] = (block[off + 2] as i32).clamp(0, 88);
        }
        let first = (0..ch).map(|c| pred[c] as f32 / 32768.0).sum::<f32>() / ch as f32;
        mono.push(first);
        let mut off = ch * 4;
        if ch == 1 {
            while off < block.len() {
                let b = block[off];
                mono.push(ima_step(b & 0x0f, &mut pred[0], &mut idx[0]));
                mono.push(ima_step(b >> 4, &mut pred[0], &mut idx[0]));
                off += 1;
            }
        } else {
            while off + 8 <= block.len() {
                for nibble_byte in 0..4 {
                    let b0 = block[off + nibble_byte];
                    let b1 = block[off + 4 + nibble_byte];
                    let l0 = ima_step(b0 & 0x0f, &mut pred[0], &mut idx[0]);
                    let r0 = ima_step(b1 & 0x0f, &mut pred[1], &mut idx[1]);
                    mono.push((l0 + r0) * 0.5);
                    let l1 = ima_step(b0 >> 4, &mut pred[0], &mut idx[0]);
                    let r1 = ima_step(b1 >> 4, &mut pred[1], &mut idx[1]);
                    mono.push((l1 + r1) * 0.5);
                }
                off += 8;
            }
        }
    }
    Ok(mono)
}

/// Decode RIFF/WAVE audio (PCM 8/16/24/32-bit, IEEE float 32-bit, IMA ADPCM) into mono f32.
pub fn decode_wav(bytes: &[u8]) -> Result<AudioClip> {
    ensure!(bytes.len() <= MAX_AUDIO_BYTES, "WAV exceeds 64 MiB limit");
    ensure!(
        bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE",
        "Invalid RIFF/WAVE header"
    );

    let mut format_tag = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut block_align = 0u16;
    let mut bits_per_sample = 0u16;
    let mut data: Option<&[u8]> = None;
    let mut loop_start: Option<u32> = None;

    let mut off = 12usize;
    while off + 8 <= bytes.len() {
        let id = &bytes[off..off + 4];
        let size = read_u32(bytes, off + 4).unwrap_or(0) as usize;
        let payload_start = off + 8;
        let Some(payload_end) = payload_start.checked_add(size) else {
            break;
        };
        let clamped_end = payload_end.min(bytes.len());
        let chunk = &bytes[payload_start..clamped_end];
        match id {
            b"fmt " if chunk.len() >= 16 => {
                format_tag = read_u16(chunk, 0).unwrap_or(0);
                channels = read_u16(chunk, 2).unwrap_or(0);
                sample_rate = read_u32(chunk, 4).unwrap_or(0);
                block_align = read_u16(chunk, 12).unwrap_or(0);
                bits_per_sample = read_u16(chunk, 14).unwrap_or(0);
            }
            b"data" => data = Some(chunk),
            b"smpl" if chunk.len() >= 60 => {
                let num_loops = read_u32(chunk, 28).unwrap_or(0);
                if num_loops > 0 {
                    loop_start = read_u32(chunk, 44);
                }
            }
            _ => {}
        }
        off = payload_start + size + (size & 1);
    }

    ensure!(
        channels > 0 && sample_rate > 0,
        "WAV missing valid fmt chunk"
    );
    let data = data.ok_or_else(|| anyhow::anyhow!("WAV missing data chunk"))?;

    let samples = match format_tag {
        1 => match bits_per_sample {
            8 => data
                .chunks_exact(channels as usize)
                .map(|frame| {
                    let sum: f32 = frame.iter().map(|&s| (s as f32 - 128.0) / 128.0).sum();
                    sum / channels as f32
                })
                .collect(),
            16 => {
                let step = channels as usize * 2;
                data.chunks_exact(step)
                    .map(|frame| {
                        let sum: f32 = frame
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|&b| i16::from_le_bytes(b) as f32 / 32768.0)
                            .sum();
                        sum / channels as f32
                    })
                    .collect()
            }
            24 => {
                let step = channels as usize * 3;
                data.chunks_exact(step)
                    .map(|frame| {
                        let sum: f32 = frame
                            .as_chunks::<3>()
                            .0
                            .iter()
                            .map(|&b| {
                                let raw =
                                    (b[0] as i32) | ((b[1] as i32) << 8) | ((b[2] as i32) << 16);
                                let signed = if raw & 0x80_0000 != 0 {
                                    raw | !0xFF_FFFF
                                } else {
                                    raw
                                };
                                signed as f32 / 8_388_608.0
                            })
                            .sum();
                        sum / channels as f32
                    })
                    .collect()
            }
            32 => {
                let step = channels as usize * 4;
                data.chunks_exact(step)
                    .map(|frame| {
                        let sum: f32 = frame
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|&b| i32::from_le_bytes(b) as f32 / 2_147_483_648.0)
                            .sum();
                        sum / channels as f32
                    })
                    .collect()
            }
            _ => bail!("Unsupported WAV PCM bit depth: {bits_per_sample}"),
        },
        3 if bits_per_sample == 32 => {
            let step = channels as usize * 4;
            data.chunks_exact(step)
                .map(|frame| {
                    let sum: f32 = frame
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|&b| {
                            let v = f32::from_le_bytes(b);
                            if v.is_finite() {
                                v.clamp(-1.0, 1.0)
                            } else {
                                0.0
                            }
                        })
                        .sum();
                    sum / channels as f32
                })
                .collect()
        }
        17 => decode_ima_adpcm(data, channels, block_align as usize)?,
        _ => bail!("Unsupported WAV format tag {format_tag}"),
    };

    let duration = samples.len() as f32 / sample_rate as f32;
    Ok(AudioClip {
        sample_rate,
        channels,
        samples,
        duration,
        loop_start: loop_start.filter(|&l| (l as usize) < usize::MAX),
    })
}

/// Scan MPEG-1/2 Layer III headers to determine duration, sample rate and channel count.
/// For header inspection only. Use decode_mp3 for playback.
pub fn decode_mp3_info(bytes: &[u8]) -> Result<AudioClip> {
    ensure!(bytes.len() <= MAX_AUDIO_BYTES, "MP3 exceeds 64 MiB limit");
    let mut off = 0usize;
    if bytes.len() >= 10 && &bytes[0..3] == b"ID3" {
        let size = ((bytes[6] as usize & 0x7f) << 21)
            | ((bytes[7] as usize & 0x7f) << 14)
            | ((bytes[8] as usize & 0x7f) << 7)
            | (bytes[9] as usize & 0x7f);
        off = (10 + size).min(bytes.len());
    }

    const BITRATES_V1_L3: [u32; 16] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
    ];
    const BITRATES_V2_L3: [u32; 16] = [
        0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
    ];
    const RATES_V1: [u32; 4] = [44_100, 48_000, 32_000, 0];
    const RATES_V2: [u32; 4] = [22_050, 24_000, 16_000, 0];
    const RATES_V25: [u32; 4] = [11_025, 12_000, 8_000, 0];

    let mut sample_rate = 0u32;
    let mut channels = 0u16;
    let mut total_samples = 0u64;
    let mut frames = 0u32;

    while off + 4 <= bytes.len() {
        let h = u32::from_be_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
        if (h & 0xFFE0_0000) != 0xFFE0_0000 {
            off += 1;
            continue;
        }
        let ver_bits = (h >> 19) & 3;
        let layer_bits = (h >> 17) & 3;
        let br_idx = ((h >> 12) & 0xf) as usize;
        let sr_idx = ((h >> 10) & 3) as usize;
        let pad = (h >> 9) & 1;
        let ch_mode = (h >> 6) & 3;
        if ver_bits == 1 || layer_bits != 1 {
            off += 1;
            continue;
        }
        let (sr, br, spf) = match ver_bits {
            3 => (RATES_V1[sr_idx], BITRATES_V1_L3[br_idx], 1152u32),
            2 => (RATES_V2[sr_idx], BITRATES_V2_L3[br_idx], 576u32),
            0 => (RATES_V25[sr_idx], BITRATES_V2_L3[br_idx], 576u32),
            _ => {
                off += 1;
                continue;
            }
        };
        if sr == 0 || br == 0 {
            off += 1;
            continue;
        }
        let frame_len = if ver_bits == 3 {
            (144 * br * 1000 / sr + pad) as usize
        } else {
            (72 * br * 1000 / sr + pad) as usize
        };
        if frame_len < 4 || off + frame_len > bytes.len() {
            break;
        }
        if sample_rate == 0 {
            sample_rate = sr;
            channels = if ch_mode == 3 { 1 } else { 2 };
        }
        total_samples += spf as u64;
        frames += 1;
        off += frame_len;
    }

    ensure!(frames > 0 && sample_rate > 0, "No valid MP3 frames found");
    Ok(AudioClip {
        sample_rate,
        channels,
        samples: Vec::new(),
        duration: total_samples as f32 / sample_rate as f32,
        loop_start: None,
    })
}

pub fn decode_mp3(bytes: &[u8]) -> Result<AudioClip> {
    decode_compressed(bytes, "mp3")
}

fn decode_compressed(bytes: &[u8], ext: &str) -> Result<AudioClip> {
    use anyhow::Context;
    use symphonia::core::{audio::SampleBuffer, errors::Error, io::MediaSourceStream, probe::Hint};
    use symphonia::default::{get_codecs, get_probe};
    ensure!(bytes.len() <= MAX_AUDIO_BYTES, "Слишком большой файл {ext}");
    let mut hint = Hint::new();
    hint.with_extension(ext);
    let input = MediaSourceStream::new(
        Box::new(std::io::Cursor::new(bytes.to_vec())),
        Default::default(),
    );
    let mut reader = get_probe()
        .format(&hint, input, &Default::default(), &Default::default())?
        .format;
    let track = reader.default_track().context("Нет аудиодорожки")?;
    let id = track.id;
    let mut decoder = get_codecs().make(&track.codec_params, &Default::default())?;
    let mut samples = Vec::new();
    let mut sample_rate = 0;
    let mut skipped = 0;
    loop {
        let packet = match reader.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(err) => return Err(err.into()),
        };
        if packet.track_id() != id {
            continue;
        }
        let frame = match decoder.decode(&packet) {
            Ok(f) => f,
            Err(Error::DecodeError(_)) if skipped < 8 => {
                skipped += 1;
                continue;
            }
            Err(err) => return Err(err.into()),
        };
        let spec = *frame.spec();
        let channels = spec.channels.count();
        ensure!(
            (1..=2).contains(&channels)
                && (8000..=96000).contains(&spec.rate)
                && (sample_rate == 0 || sample_rate == spec.rate),
            "Неверный формат {ext}"
        );
        sample_rate = spec.rate;
        let mut buffer = SampleBuffer::<f32>::new(frame.capacity() as u64, spec);
        buffer.copy_interleaved_ref(frame);
        ensure!(
            samples.len() + buffer.len() / channels <= MAX_AUDIO_BYTES / 4,
            "Превышен лимит декодирования {ext}"
        );
        samples.extend(
            buffer
                .samples()
                .chunks_exact(channels)
                .map(|chunk| (chunk.iter().sum::<f32>() / channels as f32).clamp(-1., 1.)),
        );
    }
    ensure!(
        !samples.is_empty() && samples.iter().all(|v| v.is_finite()),
        "Повреждённый звук {ext}"
    );
    Ok(AudioClip {
        duration: samples.len() as f32 / sample_rate as f32,
        samples,
        sample_rate,
        channels: 1,
        loop_start: None,
    })
}

pub fn decode_audio(path_hint: &str, bytes: &[u8]) -> Result<AudioClip> {
    let lower = path_hint.to_ascii_lowercase();
    if lower.ends_with(".mp3") {
        decode_mp3(bytes)
    } else if lower.ends_with(".ogg") {
        decode_compressed(bytes, "ogg")
    } else {
        decode_wav(bytes)
    }
}

fn parse_pitch_range(raw: Option<&str>) -> (f32, f32) {
    let Some(s) = raw else {
        return (1.0, 1.0);
    };
    let t = s.trim();
    if t.eq_ignore_ascii_case("PITCH_NORM") {
        return (1.0, 1.0);
    }
    if t.eq_ignore_ascii_case("PITCH_LOW") {
        return (0.95, 0.95);
    }
    if t.eq_ignore_ascii_case("PITCH_HIGH") {
        return (1.2, 1.2);
    }
    let mut vals = t
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter_map(|p| p.parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0));
    let lo = (vals.next().unwrap_or(100.0) / 100.0).clamp(0.2, 4.0);
    let hi = (vals.next().unwrap_or(lo * 100.0) / 100.0).clamp(lo, 4.0);
    (lo, hi)
}

pub fn parse_sound_scripts_text(text: &str) -> BTreeMap<String, SoundScriptEntry> {
    let clean = text.trim_start_matches('\u{feff}').trim_end_matches('\0');
    let Ok(parsed) = parse_sound_scripts(clean, &Limits::default()) else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for (name, sc) in parsed {
        let (pitch_min, pitch_max) = parse_pitch_range(sc.pitch.as_deref());
        let waves: Vec<String> = sc
            .waves
            .iter()
            .filter_map(|w| sound_wave_archive_path(w))
            .collect();
        out.insert(
            name,
            SoundScriptEntry {
                channel: sc
                    .channel
                    .map_or_else(|| "CHAN_AUTO".into(), |c| c.into_owned()),
                volume: parse_volume(sc.volume.as_deref()),
                pitch_min,
                pitch_max,
                sound_level_db: parse_sound_level_db(sc.sound_level.as_deref()),
                waves,
            },
        );
    }
    out
}

pub fn parse_manifest_paths(text: &str) -> Vec<String> {
    let clean = text.trim_start_matches('\u{feff}').trim_end_matches('\0');
    let Ok(files) = parse_manifest_files(clean, &Limits::default()) else {
        return Vec::new();
    };
    files
        .into_iter()
        .filter_map(|p| normalize_script_path(&p))
        .collect()
}

pub fn strip_caption_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            let mut tag = String::new();
            let mut closed = false;
            for tc in chars.by_ref() {
                if tc == '>' {
                    closed = true;
                    break;
                }
                tag.push(tc);
                if tag.len() > 64 {
                    break;
                }
            }
            if closed {
                let lower = tag.to_ascii_lowercase();
                if lower == "cr" {
                    out.push(' ');
                }
                continue;
            }
            out.push('<');
            out.push_str(&tag);
        } else {
            out.push(c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Decode a Source `closecaption_*.txt` (UTF-16LE or UTF-8) into lowercased token -> plain text.
pub fn parse_closecaption(bytes: &[u8]) -> BTreeMap<String, String> {
    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| u16::from_le_bytes(b))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else if bytes.len() >= 4 && bytes[1] == 0 && bytes[3] == 0 {
        let u16s: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| u16::from_le_bytes(b))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let clean = text.trim_start_matches('\u{feff}').trim_end_matches('\0');
    let Ok(doc) = keyvalues::parse(
        clean,
        &Limits {
            max_entries: 1_000_000,
            ..Default::default()
        },
    ) else {
        return BTreeMap::new();
    };
    let tokens_block = doc.blocks("tokens").next().or_else(|| {
        doc.blocks("lang")
            .next()
            .and_then(|l| l.blocks("tokens").next())
    });
    let Some(block) = tokens_block else {
        return BTreeMap::new();
    };
    let mut map = BTreeMap::new();
    for pair in &block.pairs {
        if let Some(val) = pair.value.as_str() {
            let cleaned = strip_caption_tags(val);
            if !cleaned.is_empty() {
                map.insert(pair.key.to_ascii_lowercase(), cleaned);
            }
        }
    }
    map
}

#[derive(Clone, Debug)]
pub struct SoundVoice {
    pub id: u64,
    pub clip_key: String,
    pub position: Option<Vec3>,
    pub radius: f32,
    pub sound_level_db: f32,
    pub volume: f32,
    pub pitch: f32,
    pub looping: bool,
    pub cursor: f64,
    pub entity: Option<usize>,
    pub fade_rate: f32,
    pub fade_target: f32,
}

#[derive(Clone, Debug)]
pub struct AudioMixer {
    pub voices: Vec<SoundVoice>,
    pub master_volume: f32,
    pub played_count: u64,
    pub external_pull: bool,
    next_id: u64,
}

impl Default for AudioMixer {
    fn default() -> Self {
        Self {
            voices: Vec::new(),
            master_volume: 0.85,
            played_count: 0,
            external_pull: false,
            next_id: 1,
        }
    }
}

impl AudioMixer {
    #[allow(clippy::too_many_arguments)]
    pub fn play(
        &mut self,
        clip_key: String,
        position: Option<Vec3>,
        radius: f32,
        sound_level_db: f32,
        volume: f32,
        pitch: f32,
        looping: bool,
        entity: Option<usize>,
    ) -> u64 {
        if self.voices.len() >= 64 {
            self.voices.remove(0);
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.played_count = self.played_count.wrapping_add(1);
        let vol = volume.clamp(0.0, 1.0);
        self.voices.push(SoundVoice {
            id,
            clip_key,
            position,
            radius: radius.max(64.0),
            sound_level_db,
            volume: vol,
            pitch: pitch.clamp(0.2, 4.0),
            looping,
            cursor: 0.0,
            entity,
            fade_rate: 0.0,
            fade_target: vol,
        });
        id
    }

    pub fn stop_entity(&mut self, entity: usize) {
        self.voices.retain(|v| v.entity != Some(entity));
    }

    pub fn set_entity_pos(&mut self, entity: usize, pos: Vec3) {
        for v in &mut self.voices {
            if v.entity == Some(entity) && v.position.is_some() {
                v.position = Some(pos);
            }
        }
    }

    pub fn set_entity_volume(&mut self, entity: usize, volume: f32) {
        let vol = volume.clamp(0.0, 1.0);
        for v in &mut self.voices {
            if v.entity == Some(entity) {
                v.volume = vol;
                v.fade_target = vol;
                v.fade_rate = 0.0;
            }
        }
    }

    pub fn set_entity_pitch(&mut self, entity: usize, pitch: f32) {
        let p = pitch.clamp(0.2, 4.0);
        for v in &mut self.voices {
            if v.entity == Some(entity) {
                v.pitch = p;
            }
        }
    }

    pub fn fade_entity(&mut self, entity: usize, target: f32, duration: f32) {
        let tgt = target.clamp(0.0, 1.0);
        for v in &mut self.voices {
            if v.entity == Some(entity) {
                if duration <= 1e-4 {
                    v.volume = tgt;
                    v.fade_target = tgt;
                    v.fade_rate = 0.0;
                } else {
                    v.fade_target = tgt;
                    v.fade_rate = (tgt - v.volume).abs() / duration;
                }
            }
        }
    }

    fn update_fades(&mut self, dt: f32) {
        for v in &mut self.voices {
            if v.fade_rate > 0.0 {
                let diff = v.fade_target - v.volume;
                let step = v.fade_rate * dt;
                if diff.abs() <= step {
                    v.volume = v.fade_target;
                    v.fade_rate = 0.0;
                } else {
                    v.volume += diff.signum() * step;
                }
            }
        }
        self.voices
            .retain(|v| v.volume > 1e-4 || v.fade_target > 1e-4 || v.fade_rate > 0.0);
    }

    pub fn advance_headless(&mut self, clips: &BTreeMap<String, Arc<AudioClip>>, dt: f32) {
        if self.external_pull {
            return;
        }
        self.update_fades(dt);
        let mut keep = Vec::with_capacity(self.voices.len());
        for mut v in self.voices.drain(..) {
            if let Some(clip) = clips.get(&v.clip_key) {
                if !clip.samples.is_empty() {
                    let rate = clip.sample_rate as f64 * v.pitch as f64;
                    v.cursor += rate * dt as f64;
                    let len = clip.samples.len() as f64;
                    if v.cursor >= len {
                        if v.looping {
                            let loop_start = clip.loop_start.unwrap_or(0) as f64;
                            let span = (len - loop_start).max(1.0);
                            v.cursor = loop_start + (v.cursor - loop_start).rem_euclid(span);
                        } else {
                            continue;
                        }
                    }
                } else {
                    // Metadata-only clip (e.g. MP3 without PCM decoder): advance by seconds.
                    v.cursor += v.pitch as f64 * dt as f64;
                    if v.cursor >= clip.duration as f64 {
                        if v.looping && clip.duration > 0.01 {
                            v.cursor = v.cursor.rem_euclid(clip.duration as f64);
                        } else {
                            continue;
                        }
                    }
                }
            } else {
                // Unknown clip reference: keep voice briefly so headless tests can inspect it.
                v.cursor += dt as f64;
                if !v.looping && v.cursor > 3.0 {
                    continue;
                }
            }
            keep.push(v);
        }
        self.voices = keep;
    }

    /// Mix all active voices into interleaved stereo `i16` samples (`[L, R, L, R, ...]`).
    pub fn mix_stereo_i16(
        &mut self,
        clips: &BTreeMap<String, Arc<AudioClip>>,
        listener_pos: Vec3,
        listener_right: Vec3,
        sample_rate: u32,
        out: &mut [i16],
    ) {
        let frames = out.len() / 2;
        if frames == 0 || sample_rate == 0 {
            return;
        }
        let dt = frames as f32 / sample_rate as f32;
        self.update_fades(dt);
        let right = listener_right.normalize_or_zero();
        let master = self.master_volume.clamp(0.0, 2.0);
        let mut mix = vec![[0.0f32; 2]; frames];

        let mut keep = Vec::with_capacity(self.voices.len());
        for mut v in self.voices.drain(..) {
            let Some(clip) = clips.get(&v.clip_key) else {
                continue;
            };
            if clip.samples.is_empty() {
                v.cursor += v.pitch as f64 * dt as f64;
                if v.looping || v.cursor < clip.duration as f64 {
                    keep.push(v);
                }
                continue;
            }
            let (gain_l, gain_r) = if let Some(pos) = v.position {
                let to_src = pos - listener_pos;
                let dist = to_src.length();
                let atten_ref = (v.sound_level_db * 4.0).max(80.0);
                let dist_gain = if dist >= v.radius {
                    0.0
                } else {
                    (1.0 / (1.0 + dist / atten_ref)) * (1.0 - (dist / v.radius).powi(2))
                };
                let pan = if dist > 1e-3 {
                    (to_src / dist).dot(right).clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                let angle = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
                let g = dist_gain * v.volume * master;
                (g * angle.cos(), g * angle.sin())
            } else {
                let g = v.volume * master * std::f32::consts::FRAC_1_SQRT_2;
                (g, g)
            };

            let step = (clip.sample_rate as f64 * v.pitch as f64) / sample_rate as f64;
            let len = clip.samples.len();
            let loop_start = clip.loop_start.unwrap_or(0) as usize;
            let mut finished = false;

            for dst in &mut mix {
                let i0 = v.cursor.floor() as usize;
                if i0 >= len {
                    if v.looping && len > loop_start {
                        v.cursor = loop_start as f64
                            + (v.cursor - loop_start as f64).rem_euclid((len - loop_start) as f64);
                    } else {
                        finished = true;
                        break;
                    }
                }
                let i0 = (v.cursor.floor() as usize).min(len - 1);
                let i1 = if i0 + 1 < len {
                    i0 + 1
                } else if v.looping && len > loop_start {
                    loop_start
                } else {
                    i0
                };
                let frac = (v.cursor - v.cursor.floor()) as f32;
                let s = clip.samples[i0] + (clip.samples[i1] - clip.samples[i0]) * frac;
                dst[0] += s * gain_l;
                dst[1] += s * gain_r;
                v.cursor += step;
            }
            if !finished {
                keep.push(v);
            }
        }
        self.voices = keep;

        for (i, lr) in mix.iter().enumerate() {
            let l = (lr[0].tanh() * 32767.0).clamp(-32767.0, 32767.0) as i16;
            let r = (lr[1].tanh() * 32767.0).clamp(-32767.0, 32767.0) as i16;
            out[i * 2] = l;
            out[i * 2 + 1] = r;
        }
    }
}

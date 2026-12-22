//! Facial tracks shared by loose VCD and the bounded BVCD reader.
use super::*;

#[derive(Clone, Debug)]
pub struct FlexTrack {
    pub name: String,
    pub range: [f32; 2],
    pub values: Vec<[f32; 2]>,
    pub balance: Vec<[f32; 2]>,
}

fn sample(keys: &[[f32; 2]], time: f32) -> Option<f32> {
    let split = keys.partition_point(|[t, _]| *t <= time);
    if split == 0 {
        return Some(keys.first()?[1]);
    }
    let [a, u] = keys[split - 1];
    let Some(&[b, v]) = keys.get(split) else {
        return Some(u);
    };
    Some(u + (v - u) * ((time - a) / (b - a).max(1e-6)).clamp(0., 1.))
}

impl FlexTrack {
    pub fn value(&self, time: f32, channel: &str) -> Option<f32> {
        let mut side = 1.;
        if self.name != channel {
            let balance = sample(&self.balance, time).unwrap_or(0.5);
            side = if channel.strip_prefix("left_") == Some(self.name.as_str()) {
                (balance * 2.).min(1.)
            } else if channel.strip_prefix("right_") == Some(self.name.as_str()) {
                ((1. - balance) * 2.).min(1.)
            } else {
                return None;
            };
        }
        let [lo, hi] = self.range;
        Some((lo + (hi - lo) * sample(&self.values, time)?) * side)
    }
}

fn curve(cur: &mut Cursor<'_>) -> Result<Vec<[f32; 2]>> {
    ensure!(
        matches!(cur.next(), Some(Tok::Open)),
        "Отсутствует кривая мимики"
    );
    let mut keys = Vec::new();
    let mut time = None;
    loop {
        match cur.next() {
            Some(Tok::Close) => break,
            Some(Tok::Open) => cur.skip_block()?,
            Some(Tok::Word(word)) => {
                // VCD can name an easing function after each numerical pair.
                let Ok(v) = word.parse::<f32>() else {
                    continue;
                };
                ensure!(v.is_finite(), "Нечисловое значение мимики");
                if let Some(t) = time.take() {
                    ensure!(keys.len() < 65536, "Слишком длинная кривая мимики");
                    keys.push([t, v.clamp(0., 1.)]);
                } else {
                    time = Some(v.clamp(0., 86400.));
                }
            }
            None => bail!("Оборванная кривая мимики"),
        }
    }
    keys.sort_by(|a, b| a[0].total_cmp(&b[0]));
    Ok(keys)
}

pub(super) fn parse(cur: &mut Cursor<'_>, out: &mut Vec<FlexTrack>) -> Result<()> {
    while let Some(Tok::Word(_)) = cur.peek() {
        cur.next();
    }
    ensure!(
        matches!(cur.next(), Some(Tok::Open)),
        "Отсутствует блок мимики"
    );
    loop {
        let name = match cur.next() {
            Some(Tok::Word(w)) => w.to_ascii_lowercase(),
            Some(Tok::Open) => {
                cur.skip_block()?;
                continue;
            }
            Some(Tok::Close) => break,
            None => bail!("Оборванный блок мимики"),
        };
        let mut disabled = false;
        let mut combo = false;
        let mut range = [0., 1.];
        while let Some(Tok::Word(_)) = cur.peek() {
            let Some(word) = cur.next_word() else {
                break;
            };
            match word.to_ascii_lowercase().as_str() {
                "disabled" => disabled = true,
                "combo" => combo = true,
                "range" => {
                    for v in &mut range {
                        *v = cur
                            .next_word()
                            .and_then(|s| s.parse::<f32>().ok())
                            .filter(|v| v.is_finite() && v.abs() <= 16384.)
                            .ok_or_else(|| anyhow::anyhow!("Неверный диапазон мимики"))?;
                    }
                }
                _ => {}
            }
        }
        let values = curve(cur)?;
        let balance = if combo && matches!(cur.peek(), Some(Tok::Open)) {
            curve(cur)?
        } else {
            vec![]
        };
        if !disabled
            && !values.is_empty()
            && !name.is_empty()
            && name.len() <= 256
            && range[0] <= range[1]
        {
            ensure!(out.len() < 512, "Превышен предел каналов мимики");
            out.push(FlexTrack {
                name,
                values,
                range,
                balance,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn time_curves_interpolate_and_preserve_left_right_channels() {
        let s = parse_vcd(
            r#"actor "performer" { channel "expression" {
            event flexanimation "brow" { time 2 4 flexanimations samples_use_time {
                "inner_raiser" combo range 0 1 { 0 0 curve_linear 1 1 } { 0 0.5 1 1 }
                "blink" disabled { 0 1 }
                "jaw_drop" range 0 0.8 { 0 0.25 2 1 }
            } }
        } }"#,
        )
        .unwrap();
        let event = &s.events[0];
        assert_eq!(event.kind, ChoreoEventKind::FlexAnimation);
        assert_eq!(event.flexes.len(), 2);
        let c = &event.flexes[0];
        assert_eq!(c.value(0.5, "left_inner_raiser"), Some(0.5));
        assert_eq!(c.value(0.5, "right_inner_raiser"), Some(0.25));
        assert_eq!(event.flexes[1].value(0., "jaw_drop"), Some(0.2));
        assert_eq!(c.value(1., "jaw_drop"), None);
    }
}

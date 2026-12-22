//! Source 1 `.vcd` choreography scene parser.
use anyhow::{Result, bail, ensure};
use std::sync::Arc;
#[path = "choreo_flex.rs"]
mod flex;
pub use flex::FlexTrack;

const MAX_VCD_BYTES: usize = 4 * 1024 * 1024;
const MAX_VCD_DEPTH: usize = 32;
const MAX_VCD_EVENTS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoreoEventKind {
    Speak,
    Sequence,
    Gesture,
    LookAt,
    Face,
    MoveTo,
    FireTrigger,
    FlexAnimation,
    Generic,
}

#[derive(Clone, Debug)]
pub struct ChoreoEvent {
    pub kind: ChoreoEventKind,
    pub name: String,
    pub actor: String,
    pub start: f32,
    pub end: f32,
    pub param: String,
    pub param2: String,
    pub flexes: Arc<[FlexTrack]>,
}

#[derive(Clone, Debug, Default)]
pub struct ChoreoScene {
    pub actors: Vec<String>,
    pub events: Vec<ChoreoEvent>,
    pub duration: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Word(String),
    Open,
    Close,
}

fn tokenize(text: &str) -> Result<Vec<Tok>> {
    ensure!(text.len() <= MAX_VCD_BYTES, "VCD exceeds 4 MiB limit");
    let src = text.trim_start_matches('\u{feff}');
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut out = Vec::new();
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'{' {
            out.push(Tok::Open);
            i += 1;
            continue;
        }
        if b == b'}' {
            out.push(Tok::Close);
            i += 1;
            continue;
        }
        if b == b'"' {
            i += 1;
            let start = i;
            let mut s = String::new();
            let mut chunk_start = start;
            while i < bytes.len() && bytes[i] != b'"' {
                if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                    s.push_str(&src[chunk_start..i]);
                    s.push('"');
                    i += 2;
                    chunk_start = i;
                } else {
                    i += 1;
                }
            }
            s.push_str(&src[chunk_start..i]);
            if i < bytes.len() && bytes[i] == b'"' {
                i += 1;
            }
            out.push(Tok::Word(s));
            continue;
        }
        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'{' | b'}' | b'"')
        {
            i += 1;
        }
        out.push(Tok::Word(src[start..i].to_owned()));
    }
    Ok(out)
}

struct Cursor<'a> {
    toks: &'a [Tok],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn next(&mut self) -> Option<&'a Tok> {
        let t = self.toks.get(self.pos)?;
        self.pos += 1;
        Some(t)
    }
    fn peek(&self) -> Option<&'a Tok> {
        self.toks.get(self.pos)
    }
    fn next_word(&mut self) -> Option<&'a str> {
        match self.next()? {
            Tok::Word(w) => Some(w.as_str()),
            _ => None,
        }
    }
    fn skip_block(&mut self) -> Result<()> {
        let mut depth = 1usize;
        while let Some(tok) = self.next() {
            match tok {
                Tok::Open => {
                    depth += 1;
                    ensure!(depth <= MAX_VCD_DEPTH, "VCD nesting too deep");
                }
                Tok::Close => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(());
                    }
                }
                Tok::Word(_) => {}
            }
        }
        bail!("Unclosed block in VCD")
    }
}

fn event_kind(name: &str) -> ChoreoEventKind {
    match name.to_ascii_lowercase().as_str() {
        "speak" => ChoreoEventKind::Speak,
        "sequence" => ChoreoEventKind::Sequence,
        "gesture" => ChoreoEventKind::Gesture,
        "lookat" => ChoreoEventKind::LookAt,
        "face" => ChoreoEventKind::Face,
        "moveto" => ChoreoEventKind::MoveTo,
        "firetrigger" => ChoreoEventKind::FireTrigger,
        "flexanimation" => ChoreoEventKind::FlexAnimation,
        _ => ChoreoEventKind::Generic,
    }
}

fn parse_event(cur: &mut Cursor<'_>, actor: &str, depth: usize) -> Result<Option<ChoreoEvent>> {
    ensure!(depth <= MAX_VCD_DEPTH, "VCD nesting too deep");
    let Some(kind_str) = cur.next_word() else {
        return Ok(None);
    };
    let kind = event_kind(kind_str);
    let name = match cur.peek() {
        Some(Tok::Word(_)) => cur.next_word().unwrap_or("").to_owned(),
        _ => String::new(),
    };
    if !matches!(cur.peek(), Some(Tok::Open)) {
        return Ok(None);
    }
    cur.next(); // consume '{'

    let mut start = 0.0f32;
    let mut end = 0.0f32;
    let mut param = String::new();
    let mut param2 = String::new();
    let mut flexes = Vec::new();

    while let Some(tok) = cur.next() {
        match tok {
            Tok::Close => break,
            Tok::Open => cur.skip_block()?,
            Tok::Word(key) => {
                let lower = key.to_ascii_lowercase();
                if lower == "flexanimations" {
                    flex::parse(cur, &mut flexes)?;
                    continue;
                }
                if matches!(cur.peek(), Some(Tok::Open)) {
                    cur.next();
                    cur.skip_block()?;
                    continue;
                }
                match lower.as_str() {
                    "time" => {
                        if let Some(s) = cur.next_word().and_then(|v| v.parse::<f32>().ok())
                            && s.is_finite()
                        {
                            start = s.max(0.0);
                        }
                        if let Some(Tok::Word(w)) = cur.peek()
                            && let Ok(e) = w.parse::<f32>()
                            && e.is_finite()
                        {
                            end = e.max(start);
                            cur.next();
                        } else {
                            end = start;
                        }
                    }
                    "param" => {
                        if let Some(v) = cur.next_word() {
                            param = v.to_owned();
                        }
                    }
                    "param2" => {
                        if let Some(v) = cur.next_word() {
                            param2 = v.to_owned();
                        }
                    }
                    _ => {
                        // Consume single line values belonging to unknown keys if they are words
                        // and not nested block starts or known event keywords.
                        if matches!(
                            cur.peek(),
                            Some(Tok::Word(next))
                                if !matches!(
                                    next.to_ascii_lowercase().as_str(),
                                    "time" | "param" | "param2" | "event" | "actor" | "channel" | "flexanimation" | "event_ramp" | "ramp" | "scalesettings"
                                )
                        ) {
                            cur.next();
                        }
                    }
                }
            }
        }
    }

    Ok(Some(ChoreoEvent {
        kind,
        name,
        actor: actor.to_owned(),
        start,
        end: end.max(start),
        param,
        param2,
        flexes: flexes.into(),
    }))
}

fn parse_channel(
    cur: &mut Cursor<'_>,
    actor: &str,
    events: &mut Vec<ChoreoEvent>,
    depth: usize,
) -> Result<()> {
    ensure!(depth <= MAX_VCD_DEPTH, "VCD nesting too deep");
    if matches!(cur.peek(), Some(Tok::Word(_))) {
        cur.next(); // channel name
    }
    if !matches!(cur.peek(), Some(Tok::Open)) {
        return Ok(());
    }
    cur.next(); // consume '{'
    while let Some(tok) = cur.next() {
        match tok {
            Tok::Close => break,
            Tok::Open => cur.skip_block()?,
            Tok::Word(key) if key.eq_ignore_ascii_case("event") => {
                if let Some(ev) = parse_event(cur, actor, depth + 1)?
                    && events.len() < MAX_VCD_EVENTS
                {
                    events.push(ev);
                }
            }
            Tok::Word(_) => {
                if matches!(cur.peek(), Some(Tok::Open)) {
                    cur.next();
                    cur.skip_block()?;
                }
            }
        }
    }
    Ok(())
}

fn parse_actor(
    cur: &mut Cursor<'_>,
    actors: &mut Vec<String>,
    events: &mut Vec<ChoreoEvent>,
    depth: usize,
) -> Result<()> {
    ensure!(depth <= MAX_VCD_DEPTH, "VCD nesting too deep");
    let actor = cur.next_word().unwrap_or("").to_owned();
    if !actor.is_empty() && !actors.iter().any(|a| a.eq_ignore_ascii_case(&actor)) {
        actors.push(actor.clone());
    }
    if !matches!(cur.peek(), Some(Tok::Open)) {
        return Ok(());
    }
    cur.next(); // consume '{'
    while let Some(tok) = cur.next() {
        match tok {
            Tok::Close => break,
            Tok::Open => cur.skip_block()?,
            Tok::Word(key) if key.eq_ignore_ascii_case("channel") => {
                parse_channel(cur, &actor, events, depth + 1)?;
            }
            Tok::Word(key) if key.eq_ignore_ascii_case("event") => {
                if let Some(ev) = parse_event(cur, &actor, depth + 1)?
                    && events.len() < MAX_VCD_EVENTS
                {
                    events.push(ev);
                }
            }
            Tok::Word(_) => {
                if matches!(cur.peek(), Some(Tok::Open)) {
                    cur.next();
                    cur.skip_block()?;
                }
            }
        }
    }
    Ok(())
}

/// Parse a Source 1 `.vcd` choreography scene file.
pub fn parse_vcd(text: &str) -> Result<ChoreoScene> {
    let toks = tokenize(text)?;
    let mut cur = Cursor {
        toks: &toks,
        pos: 0,
    };
    let mut actors = Vec::new();
    let mut events = Vec::new();

    while let Some(tok) = cur.next() {
        match tok {
            Tok::Open => cur.skip_block()?,
            Tok::Close => {}
            Tok::Word(key) => {
                if key.eq_ignore_ascii_case("actor") {
                    parse_actor(&mut cur, &mut actors, &mut events, 1)?;
                } else if key.eq_ignore_ascii_case("event") {
                    if let Some(ev) = parse_event(&mut cur, "", 1)?
                        && events.len() < MAX_VCD_EVENTS
                    {
                        events.push(ev);
                    }
                } else if key.eq_ignore_ascii_case("channel") {
                    parse_channel(&mut cur, "", &mut events, 1)?;
                } else if matches!(cur.peek(), Some(Tok::Open)) {
                    cur.next();
                    cur.skip_block()?;
                }
            }
        }
    }

    events.sort_by(|a, b| a.start.total_cmp(&b.start));
    let duration = events
        .iter()
        .map(|e| e.end.max(e.start))
        .fold(0.0f32, f32::max);
    Ok(ChoreoScene {
        actors,
        events,
        duration,
    })
}

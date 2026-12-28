//! An open window of the world's watershed. The outer flow supplies only
//! Riemann states outside the grid. A rock, cut or dam inside the window
//! changes both water elevation and discharge, including at the boundary.
use super::*;

#[derive(Clone, Copy, Debug)]
struct Stream {
    level: f32,
    velocity: Vec2,
    ocean: bool,
    wave: [f32; 4],
}
#[derive(Clone, Debug)]
pub(super) struct OpenEdges {
    x: Vec<[Stream; 2]>,
    y: Vec<[Stream; 2]>,
    offset: Vec2,
    receiving: bool,
}
impl Sea {
    /// Coordinates and water levels are local to the same origin as the soil.
    /// On a move, preserve the entire overlap, including discharge, wet-front
    /// foam, solids and the sediment tracer. Only new strips need a state.
    pub(crate) fn reach(
        ground: &Ground,
        origin: Vec3,
        previous: Option<(&Sea, Vec3)>,
        sample: impl Fn(Vec2) -> (f32, Vec2, bool),
        wave: impl Fn(Vec2) -> [f32; 4],
    ) -> Self {
        let mut s = Self::new(ground, 0., false);
        let at = |i| {
            let (level, velocity, ocean) = sample(Self::point(i));
            Stream {
                level,
                velocity,
                ocean,
                wave: [0.; 4],
            }
        };
        s.open = true;
        s.edges = Some(Box::new(OpenEdges {
            x: (0..H).map(|j| [at(j * W), at(j * W + W - 1)]).collect(),
            y: (0..W).map(|i| [at(i), at(W * (H - 1) + i)]).collect(),
            offset: origin.truncate(),
            receiving: false,
        }));
        let shift = previous.map(|(_, old)| ((origin - old).truncate() / DX).round().as_ivec2());
        if let Some((old, place)) = previous {
            s.spray = old
                .spray
                .iter()
                .filter_map(|&p| {
                    let position = p.position + (place - origin);
                    Ground::contains(position.truncate()).then_some(Droplet { position, ..p })
                })
                .collect();
            s.time = old.time;
            s.surge_start = old.surge_start;
            s.tick = old.tick;
        }
        let mut peak = Vec2::ZERO;
        for i in 0..N {
            let c = &mut s.cells[i];
            if let (Some((old, _)), Some(d)) = (previous, shift)
                && let (x, y) = ((i % W) as i32 + d.x, (i / W) as i32 + d.y)
                && (0..W as i32).contains(&x)
                && (0..H as i32).contains(&y)
            {
                let j = y as usize * W + x as usize;
                s.cover[i] = old.cover[j];
                *c = Column {
                    bed: c.bed + s.cover[i],
                    ..old.cells[j]
                };
                s.q[i] = old.q[j];
                s.strand[i] = old.strand[j];
                s.residue_added += c.residue.as_dvec2() * f64::from(AREA);
            } else {
                let outside = at(i);
                let [eta, u, v, foam] = wave(origin.truncate() + Self::point(i));
                c.depth = (outside.level + eta - c.bed).max(0.);
                c.foam = if c.depth > EPS { foam } else { 0. };
                s.q[i] = (outside.velocity + Vec2::new(u, v)) * c.depth;
            }
            peak = peak.max(Vec2::new(
                c.depth,
                s.q[i].length() / c.depth.max(0.005) + (GRAVITY * c.depth).sqrt(),
            ));
        }
        s.max_depth = peak.x;
        s.max_signal = peak.y;
        s.initial = s.water_m3() + s.airborne_m3();
        if previous.is_some() {
            s.initial_sediment_m3 += s.suspended_m3();
        }
        s
    }
    // Only the exterior Riemann states are driven by the large scale
    // mode. The local solver still owns every interior column and records
    // the actual signed flux across all four sides.
    pub(crate) fn receive(&mut self, active: bool, at: impl Fn(Vec2) -> [f32; 4]) {
        let Some(edges) = &mut self.edges else {
            return;
        };
        if !active && !edges.receiving {
            return;
        }
        edges.receiving = active;
        let sample = |i| {
            if active {
                at(edges.offset + Self::point(i))
            } else {
                [0.; 4]
            }
        };
        for (j, pair) in edges.x.iter_mut().enumerate() {
            pair[0].wave = sample(j * W);
            pair[1].wave = sample(j * W + W - 1);
        }
        for (i, pair) in edges.y.iter_mut().enumerate() {
            pair[0].wave = sample(i);
            pair[1].wave = sample(i + W * (H - 1));
        }
    }

    /// At the coast the swell travels east. In a river the upstream side
    /// supplies a finite pulse, and all four faces pass the natural current.
    pub(super) fn exterior(&self, i: usize, j: usize, x: bool, high: bool) -> (Column, Vec2) {
        let edges = self.edges.as_ref().unwrap();
        let data = if x { edges.x[j] } else { edges.y[j] }[usize::from(high)];
        let bed = self.cells[i].bed;
        let [eta, u, v, foam] = data.wave;
        let level = data.level + eta;
        let h0 = (level - bed).max(0.);
        let mut depth = h0;
        let mut velocity = data.velocity + Vec2::new(u, v);
        if x && data.ocean && !high {
            let phase = (Self::point(i).y + edges.offset.y).rem_euclid(80.) - 40.;
            depth = (level + self.incident(phase) - bed).max(0.);
            velocity.x += 2. * ((GRAVITY * depth).sqrt() - (GRAVITY * h0).sqrt());
        } else if x
            && !data.ocean
            && high
            && let Some(t) = self.surge_time()
        {
            let pulse = (1. - ((t - 2.2) / 1.9).abs()).max(0.);
            let swell = 0.54 * (pulse * std::f32::consts::FRAC_PI_2).sin().powi(2);
            depth = (level + swell - bed).max(0.);
            velocity.x -= 2. * ((GRAVITY * depth).sqrt() - (GRAVITY * h0).sqrt());
        }
        (
            Column {
                bed,
                depth,
                foam,
                ..Column::default()
            },
            velocity,
        )
    }

    /// Rainfall is accounted as a volume, including droplets absorbed on
    /// dry land. A uniform amount can be spread across the whole control area.
    pub(crate) fn rain(&mut self, depth: f32) {
        if depth <= 0. || !depth.is_finite() {
            return;
        }
        let mut total = 0.;
        for c in &mut self.cells {
            let before = c.depth;
            c.depth += depth;
            total += f64::from(c.depth - before);
        }
        self.supplied += total * f64::from(AREA);
    }
}

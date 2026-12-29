//! Count real Player frame intervals, including UI and presentation waits.
//! The clock is sampled before input. Simulation and submission below belong
//! to the previous frame, so skip the first sample after warm-up too.
use xsource::sim::StepStats;
use xsource_renderer::Renderer;

pub(super) const WARMUP: u32 = 60;

pub(super) struct FrameProbe {
    count: usize,
    timings: Vec<f64>,
    simulation_ms: f64,
    submitted_ms: f64,
    ticks: u64,
    dropped: f64,
    pub last_submission_ms: f64,
}
impl FrameProbe {
    pub fn new(count: usize) -> Self {
        Self {
            count,
            timings: Vec::with_capacity(count),
            simulation_ms: 0.,
            submitted_ms: 0.,
            ticks: 0,
            dropped: 0.,
            last_submission_ms: 0.,
        }
    }

    pub fn sample(&mut self, frame: u32, seconds: f64, stats: StepStats) -> bool {
        if frame <= WARMUP {
            return false;
        }
        self.timings.push(seconds * 1000.);
        self.simulation_ms += stats.simulation_ms;
        self.submitted_ms += self.last_submission_ms;
        self.ticks += u64::from(stats.ticks);
        self.dropped += stats.dropped_seconds + (seconds - 0.1).max(0.);
        self.timings.len() == self.count
    }

    pub fn report(&mut self, renderer: &Renderer) {
        self.timings.sort_unstable_by(f64::total_cmp);
        let p = |percent: usize| self.timings[(percent * self.count).div_ceil(100) - 1];
        let n = self.count as f64;
        let ms = self.timings.iter().sum::<f64>() / n;
        let [width, height] = renderer.output_size();
        let [x, y] = renderer.internal_size();
        eprintln!(
            "Player {width}×{height} • {x}×{y} {} • прогрев {WARMUP} • кадров {} • шагов {} • пропущено {:.3} с",
            renderer.active_upscale().short_label(),
            self.count,
            self.ticks,
            self.dropped
        );
        eprintln!(
            "FPS {:.2} • кадр {:.3} мс • P50 {:.3} • P95 {:.3} • P99 {:.3} • симуляция {:.3} • подача {:.3}",
            1000. / ms,
            ms,
            p(50),
            p(95),
            p(99),
            self.simulation_ms / n,
            self.submitted_ms / n
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_intervals_after_warmup_including_stalls() {
        let mut probe = FrameProbe::new(2);
        for frame in 0..=WARMUP {
            assert!(!probe.sample(frame, 1., StepStats::default()));
        }
        assert!(!probe.sample(WARMUP + 1, 0.012, StepStats::default()));
        assert!(probe.sample(WARMUP + 2, 0.25, StepStats::default()));
        assert_eq!(probe.timings, [12., 250.]);
        assert_eq!(probe.dropped, 0.15);
    }
}

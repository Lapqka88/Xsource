//! Optional device timestamps. Resolve only after the benchmark to avoid a CPU/GPU
//! synchronization point in the render loop. A sample belongs to the main view.
use super::Renderer;
use wgpu::{BufferUsages as Usage, CommandEncoder, Features};

pub(super) const CLOCK: Features =
    Features::TIMESTAMP_QUERY.union(Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);

pub(super) struct Timing {
    queries: wgpu::QuerySet,
    used: u32,
    capacity: u32,
}

impl Timing {
    pub fn stamp(&mut self, e: &mut CommandEncoder, main: bool) {
        if main && self.used < self.capacity {
            e.write_timestamp(&self.queries, self.used);
            self.used += 1;
        }
    }
}

impl Renderer {
    pub fn start_gpu_profile(&mut self, count: u32) {
        if count == 0 || !self.device.features().contains(CLOCK) {
            return;
        }
        let capacity = count.min(1024) * 3;
        self.timing = Some(Timing {
            queries: self.device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("World and reconstruction"),
                ty: wgpu::QueryType::Timestamp,
                count: capacity,
            }),
            used: 0,
            capacity,
        });
    }
    /// Milliseconds on the device per frame, split before HDR reconstruction.
    pub fn finish_gpu_profile(&mut self) -> anyhow::Result<Vec<[f64; 2]>> {
        let Some(t) = self.timing.take().filter(|t| t.used >= 3) else {
            return Ok(Vec::new());
        };
        let size = u64::from(t.used) * 8;
        let buffer = |usage| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("GPU timestamps"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let resolved = buffer(Usage::QUERY_RESOLVE | Usage::COPY_SRC);
        let read = buffer(Usage::COPY_DST | Usage::MAP_READ);
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.resolve_query_set(&t.queries, 0..t.used, &resolved, 0);
        enc.copy_buffer_to_buffer(&resolved, 0, &read, 0, size);
        self.queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        read.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let data = read.slice(..).get_mapped_range()?;
        let ms = f64::from(self.queue.get_timestamp_period()) * 1e-6;
        Ok(bytemuck::cast_slice::<_, u64>(&data)
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|v| v[2] > v[0] && v[1] >= v[0] && v[2] >= v[1])
            .map(|v| [(v[1] - v[0]) as f64 * ms, (v[2] - v[1]) as f64 * ms])
            .collect())
    }
}

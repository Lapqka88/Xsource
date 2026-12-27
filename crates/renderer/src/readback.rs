//! Shared readback of the final 8-bit image for Studio and MCP.
use anyhow::{Result, ensure};

/// Copy the renderer's single-layer RGBA8 output without row padding.
pub fn read_rgba8(d: &wgpu::Device, q: &wgpu::Queue, tex: &wgpu::Texture) -> Result<Vec<u8>> {
    let extent = tex.size();
    ensure!(
        tex.format() == wgpu::TextureFormat::Rgba8Unorm
            && tex.sample_count() == 1
            && tex.dimension() == wgpu::TextureDimension::D2
            && extent.depth_or_array_layers == 1
            && tex.usage().contains(wgpu::TextureUsages::COPY_SRC),
        "Для снимка нужен один слой RGBA8 с поддержкой копирования"
    );

    let stride = (extent.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = d.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Capture"),
        size: stride as u64 * extent.height as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = d.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        extent,
    );
    q.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |result| {
        let _ = tx.send(result);
    });
    d.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let data = buffer.slice(..).get_mapped_range()?;
    let pixels = data
        .chunks_exact(stride as usize)
        .flat_map(|row| row[..extent.width as usize * 4].iter().copied())
        .collect::<Vec<_>>();
    Ok(pixels)
}

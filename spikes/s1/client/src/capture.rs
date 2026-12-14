//! Spike helper: reads the rendered surface back so the window can be checked without a
//! screen recording permission.

use std::sync::mpsc;

/// Writes `texture` (8-bit BGRA or RGBA, with COPY_SRC) as a PPM file.
pub fn save(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    path: &str,
) -> anyhow::Result<()> {
    let size = texture.size();
    let stride = (size.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("capture"),
        size: u64::from(stride) * u64::from(size.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let data = buffer.slice(..).get_mapped_range()?;
    let bgra = matches!(
        texture.format(),
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    );
    let mut ppm = format!("P6\n{} {}\n255\n", size.width, size.height).into_bytes();
    for row in data.chunks(stride as usize) {
        for p in row[..size.width as usize * 4].as_chunks::<4>().0 {
            let (r, b) = if bgra { (p[2], p[0]) } else { (p[0], p[2]) };
            ppm.extend_from_slice(&[r, p[1], b]);
        }
    }
    std::fs::write(path, ppm)?;
    Ok(())
}

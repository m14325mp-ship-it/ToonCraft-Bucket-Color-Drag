//! Frames copied into a window that takes no surface of the GPU's: where a driver refuses the
//! window's surface again and again, the canvas is drawn into a texture off the screen
//! ([`CopiedFrames`]), read back, and copied row by row into the window's own buffer
//! ([`copy_rows`]). One readback and one copy a frame slower than a surface, and only used there.

use std::mem::MaybeUninit;

use crate::Gpu;

/// The format copied frames are drawn in: 4 bytes a pixel, in the order a window's buffer keeps.
pub const COPIED_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A texture off the screen the size of a window, drawn into in the place of the window's surface.
pub struct CopiedFrames {
    texture: wgpu::Texture,
    size: (u32, u32),
}

impl CopiedFrames {
    /// One for a window of `size` pixels on `device`: at least one pixel each way, and no more
    /// than the device's textures take.
    pub fn new(device: &wgpu::Device, size: (u32, u32)) -> CopiedFrames {
        let most = device.limits().max_texture_dimension_2d.max(1);
        let size = (size.0.clamp(1, most), size.1.clamp(1, most));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("copied frame"),
            size: crate::extent(size.0, size.1),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COPIED_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        CopiedFrames { texture, size }
    }

    /// Its size in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// What a frame is drawn into.
    pub fn view(&self) -> wgpu::TextureView {
        self.texture.create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// The frame last drawn: 4 bytes a pixel, rows top to bottom without padding.
    pub fn pixels(&self, gpu: &Gpu) -> Result<Vec<u8>, String> {
        crate::read_texture(gpu, &self.texture, self.size.0, self.size.1)
    }
}

/// A byte of a buffer rows are copied into: a window's (not written yet) or a plain one.
pub trait WindowByte {
    fn put(&mut self, byte: u8);
}

impl WindowByte for u8 {
    fn put(&mut self, byte: u8) {
        *self = byte;
    }
}

impl WindowByte for MaybeUninit<u8> {
    fn put(&mut self, byte: u8) {
        self.write(byte);
    }
}

/// Copies a frame's `pixels` (`size` pixels of 4 bytes, rows without padding) into `into`, a
/// window's buffer of `window` pixels whose rows start `stride` pixels apart: row for row from the
/// top left. What the buffer has no room for is left out; what the frame doesn't cover stays as
/// it was. How many rows were copied.
pub fn copy_rows<B: WindowByte>(
    pixels: &[u8],
    size: (u32, u32),
    into: &mut [B],
    stride: usize,
    window: (usize, usize),
) -> usize {
    let (width, height) = (size.0 as usize, size.1 as usize);
    let across = width.min(window.0).min(stride) * 4;
    if across == 0 {
        return 0;
    }
    let mut rows = 0;
    for (from, to) in pixels.chunks_exact(width * 4).zip(into.chunks_mut(stride * 4)).take(height.min(window.1)) {
        let (Some(from), Some(to)) = (from.get(..across), to.get_mut(..across)) else { break };
        for (t, f) in to.iter_mut().zip(from) {
            t.put(*f);
        }
        rows += 1;
    }
    rows
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_copied_as_far_apart_as_the_windows_buffer_keeps_them() {
        // a 3×2 frame whose pixel (x, y) is four bytes of 10·y + x
        let pixels: Vec<u8> = (0..2u8).flat_map(|y| (0..3u8).flat_map(move |x| [10 * y + x; 4])).collect();
        // a window's buffer of 3×2 pixels whose rows start 5 pixels apart
        let mut into = vec![0xEEu8; 5 * 4 * 2];
        assert_eq!(copy_rows(&pixels, (3, 2), &mut into, 5, (3, 2)), 2);
        assert_eq!(&into[..12], &pixels[..12]);
        assert_eq!(&into[12..20], &[0xEE; 8], "the bytes between rows are left alone");
        assert_eq!(&into[20..32], &pixels[12..24]);
        assert_eq!(&into[32..], &[0xEE; 8]);
    }

    #[test]
    fn a_frame_and_a_buffer_of_different_sizes_are_copied_where_both_are() {
        let pixels = vec![7u8; 4 * 4 * 3]; // 4×3
        // a smaller buffer takes its own share
        let mut small = vec![0u8; 2 * 4 * 2];
        assert_eq!(copy_rows(&pixels, (4, 3), &mut small, 2, (2, 2)), 2);
        assert!(small.iter().all(|b| *b == 7));
        // a larger one keeps the rest as it was
        let mut large = vec![0u8; 8 * 4 * 5];
        assert_eq!(copy_rows(&pixels, (4, 3), &mut large, 8, (6, 5)), 3);
        assert_eq!(large.iter().filter(|b| **b == 7).count(), 4 * 4 * 3);
        // a buffer shorter than it says, no frame and rows no pixels apart: nothing copied, no panic
        let mut short = vec![0u8; 5];
        assert_eq!(copy_rows(&pixels, (4, 3), &mut short, 8, (6, 5)), 0);
        assert_eq!(copy_rows(&[], (0, 0), &mut large, 8, (6, 5)), 0);
        assert_eq!(copy_rows(&pixels, (4, 3), &mut large, 0, (6, 5)), 0);
        // a frame with fewer pixels than its size says is copied as far as it goes
        assert_eq!(copy_rows(&pixels[..4 * 4 * 2], (4, 3), &mut large, 8, (6, 5)), 2);
        // and into bytes not written yet, as a window's buffer has them
        let mut window = [MaybeUninit::<u8>::uninit(); 16];
        assert_eq!(copy_rows(&pixels, (4, 3), &mut window, 2, (2, 2)), 2);
    }

    #[test]
    fn a_copied_frame_reads_back_as_it_was_drawn() {
        let gpu = match Gpu::headless() {
            Ok(g) => g,
            Err(e) => {
                eprintln!("skipped: {e}");
                return;
            }
        };
        // (70 pixels across: rows a readback pads)
        let frames = CopiedFrames::new(&gpu.device, (70, 3));
        assert_eq!(frames.size(), (70, 3));
        let view = frames.view();
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r: 1.0, g: 0.0, b: 1.0, a: 1.0 }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }));
        gpu.queue.submit([encoder.finish()]);
        let pixels = frames.pixels(&gpu).unwrap();
        assert_eq!(pixels.len(), 70 * 3 * 4);
        assert!(pixels.as_chunks::<4>().0.iter().all(|p| *p == [255, 0, 255, 255]));
        // into a window's buffer whose rows start 72 pixels apart
        let mut into = vec![0u8; 72 * 4 * 3];
        assert_eq!(copy_rows(&pixels, frames.size(), &mut into, 72, (70, 3)), 3);
        for row in into.as_chunks::<{ 72 * 4 }>().0 {
            assert!(row[..70 * 4].as_chunks::<4>().0.iter().all(|p| *p == [255, 0, 255, 255]));
            assert_eq!(&row[70 * 4..], &[0; 8]);
        }
        // a window of no size yet has a frame of one pixel; one past the GPU's textures, their most
        assert_eq!(CopiedFrames::new(&gpu.device, (0, 0)).size(), (1, 1));
        let most = gpu.device.limits().max_texture_dimension_2d;
        assert_eq!(CopiedFrames::new(&gpu.device, (most + 1, 2)).size(), (most, 2));
    }
}

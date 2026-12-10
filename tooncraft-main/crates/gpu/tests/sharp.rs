//! Vector layers past 100 %: drawn sharp at the view's scale; pixel layers and views at 100 % or
//! less as before.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tooncraft_engine::brush::BlendMode;
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::layered::Layered;
use tooncraft_engine::raster::{Raster, TILE};
use tooncraft_engine::vector::{VectorArt, VectorShape};
use tooncraft_gpu::{
    Frame, FrameLayer, Gpu, Renderer, Sharp, UNMOVED, draw_sharp, holds_for, plane_for, read_texture, wgpu,
};

fn gpu() -> Option<Gpu> {
    Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok()
}

fn quad(x0: f32, y0: f32, x1: f32, y1: f32, colour: u32) -> VectorShape {
    let pts = vec![Vec2 { x: x0, y: y0 }, Vec2 { x: x1, y: y0 }, Vec2 { x: x1, y: y1 }, Vec2 { x: x0, y: y1 }];
    VectorShape::filled(&[pts], Rgba::from_rgb_hex(colour))
}

fn inked(w: u32, h: u32) -> Raster {
    let mut r = Raster::new(w, h);
    for y in 10..40 {
        for x in 20..70 {
            let tile = r.tile_mut(x / TILE, y / TILE).unwrap();
            let at = (((y % TILE) * TILE + x % TILE) * 4) as usize;
            tile.px[at..at + 4].copy_from_slice(&[200, 0, 30, 255]);
        }
    }
    r
}

fn layer(id: u64, pixels: &Raster) -> Layered<FrameLayer<'_>> {
    Layered::One(FrameLayer {
        nested: None,
        id,
        pixels,
        opacity: 1.0,
        tint: None,
        transform: UNMOVED,
        nearest: false,
        blend: BlendMode::Normal,
    })
}

fn frame<'a>(canvas: (u32, u32), layers: Vec<Layered<FrameLayer<'a>>>) -> Frame<'a> {
    Frame { canvas, paper: Some([1.0, 1.0, 1.0]), paper_infinite: false, layers, selection: None, revision: 1 }
}

/// The sharp pictures of `arts` (id, shapes, own picture) for `view` in a target `target`.
fn sharp_of(arts: &[(u64, &VectorArt, &Raster)], view: [f32; 6], target: (u32, u32)) -> Arc<Sharp> {
    let (plane, holds) = (plane_for(view).unwrap(), holds_for(view, target).unwrap());
    let layers: HashMap<_, _> =
        arts.iter().map(|(id, art, own)| (*id, draw_sharp(art, UNMOVED, own.stamp(), plane, holds))).collect();
    Arc::new(Sharp::new(plane, holds, layers))
}

/// `frame` drawn at `view` into a target `size` pixels, read back.
fn shown(gpu: &Gpu, r: &mut Renderer, frame: &Frame<'_>, view: [f32; 6], size: (u32, u32)) -> Vec<u8> {
    let out = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target = out.create_view(&wgpu::TextureViewDescriptor::default());
    let cmds = r.render(&gpu.device, &gpu.queue, frame, &target, size, view, [0.2, 0.2, 0.2, 1.0]);
    gpu.queue.submit([cmds]);
    read_texture(gpu, &out, size.0, size.1).unwrap()
}

/// How many pixels of row `y` within `xs` are part way between the paper and the ink.
fn ramp(px: &[u8], width: u32, y: u32, xs: std::ops::Range<u32>) -> usize {
    xs.filter(|x| {
        let v = px[((y * width + x) * 4) as usize];
        (8..=247).contains(&v)
    })
    .count()
}

const VIEW_400: [f32; 6] = [4.0, 0.0, 0.0, 4.0, -100.0, -100.0];

#[test]
fn a_vector_edge_at_400_percent_has_at_most_two_pixels_of_ramp() {
    let Some(gpu) = gpu() else { return };
    let size = (512, 512);
    // edges at x 60.3 and 180.3: on the screen at 141.2 and 621.2
    let art = VectorArt { shapes: vec![quad(60.3, 50.0, 180.3, 200.0, 0x000000)] };
    let own = art.render_reaching(256, 256);
    let f = frame((256, 256), vec![layer(7, &own)]);
    let mut plain = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let before = shown(&gpu, &mut plain, &f, VIEW_400, size);
    let mut sharp = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    sharp.set_sharp(Some(sharp_of(&[(7, &art, &own)], VIEW_400, size)));
    let after = shown(&gpu, &mut sharp, &f, VIEW_400, size);
    for y in [200, 300, 400] {
        let (b, a) = (ramp(&before, size.0, y, 120..170), ramp(&after, size.0, y, 120..170));
        eprintln!("row {y}: ramp {b} px at the canvas's pixels, {a} px sharp");
        assert!(b >= 4, "the canvas-size path shows its pixel ({b})");
        assert!(a <= 2, "sharp: {a} px of ramp");
        // the edge where it was: the first ink within a pixel
        let first = |px: &[u8]| (120..170).find(|x| px[((y * size.0 + x) * 4) as usize] < 128).unwrap();
        assert!(first(&before).abs_diff(first(&after)) <= 2);
    }
}

#[test]
fn pixel_layers_show_bit_exact_as_before() {
    let Some(gpu) = gpu() else { return };
    let size = (512, 512);
    let ink = inked(256, 256);
    let art = VectorArt { shapes: vec![quad(120.5, 20.0, 200.0, 120.0, 0x204080)] };
    let own = art.render_reaching(256, 256);
    let view = [4.0, 0.0, 0.0, 4.0, -40.0, 0.0];
    let s = sharp_of(&[(7, &art, &own)], view, size);
    // a pixel layer alone, a renderer holding sharp pictures or not
    let alone = frame((256, 256), vec![layer(5, &ink)]);
    let mut plain = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let mut held = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    held.set_sharp(Some(s.clone()));
    assert!(shown(&gpu, &mut plain, &alone, view, size) == shown(&gpu, &mut held, &alone, view, size));
    // beside a sharp vector layer: everything left of the vector layer as before
    let both = frame((256, 256), vec![layer(5, &ink), layer(7, &own)]);
    let (b, a) = (shown(&gpu, &mut plain, &both, view, size), shown(&gpu, &mut held, &both, view, size));
    assert!(b != a, "the vector layer drawn sharp");
    let left = (4.0 * 120.0 - 40.0) as u32;
    for y in 0..size.1 {
        let row = |px: &[u8]| px[(y * size.0 * 4) as usize..((y * size.0 + left) * 4) as usize].to_vec();
        assert!(row(&b) == row(&a), "row {y} changed");
    }
}

#[test]
fn at_100_percent_or_less_nothing_changes() {
    let Some(gpu) = gpu() else { return };
    let size = (512, 512);
    let ink = inked(256, 256);
    let art = VectorArt { shapes: vec![quad(60.3, 50.0, 180.3, 200.0, 0x000000)] };
    let own = art.render_reaching(256, 256);
    let f = frame((256, 256), vec![layer(5, &ink), layer(7, &own)]);
    let s = sharp_of(&[(7, &art, &own)], VIEW_400, size);
    for view in [[1.0, 0.0, 0.0, 1.0, 30.0, 20.0], [0.5, 0.0, 0.0, 0.5, 10.5, 3.25], [2.0, 0.0, 0.0, 2.0, 0.0, 0.0]] {
        let mut plain = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        let mut held = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
        held.set_sharp(Some(s.clone()));
        let (b, a) = (shown(&gpu, &mut plain, &f, view, size), shown(&gpu, &mut held, &f, view, size));
        assert!(b == a, "view {view:?}");
        assert!(plain.read_canvas(&gpu).unwrap() == held.read_canvas(&gpu).unwrap());
    }
}

#[test]
fn twenty_vector_layers_at_400_percent_keep_frames_quick() {
    let Some(gpu) = gpu() else { return };
    let (canvas, size) = ((1920, 1080), (2560, 1600));
    let view = [4.0, 0.0, 0.0, 4.0, -2560.0, -1400.0];
    let arts: Vec<VectorArt> = (0..20)
        .map(|i| {
            let (x, y) = (560.0 + 13.7 * i as f32, 300.0 + 9.3 * i as f32);
            VectorArt { shapes: vec![quad(x, y, x + 300.5, y + 200.25, 0x101010 * (i % 15 + 1))] }
        })
        .collect();
    let owns: Vec<Raster> = arts.iter().map(|a| a.render_reaching(canvas.0, canvas.1)).collect();
    let started = Instant::now();
    let ids: Vec<(u64, &VectorArt, &Raster)> = (0..20).map(|i| (100 + i as u64, &arts[i], &owns[i])).collect();
    let s = sharp_of(&ids, view, size);
    let drawing = started.elapsed() / 20;
    let f = frame(canvas, ids.iter().map(|(id, _, own)| layer(*id, own)).collect());
    let time = |r: &mut Renderer| {
        let t = Instant::now();
        let px = shown(&gpu, r, &f, view, size);
        (t.elapsed(), px)
    };
    // the canvas's pictures shown first (as the app shows them until the sharp ones come)
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let (p_first, _) = time(&mut r);
    let (p_held, plain) = time(&mut r);
    // then the sharp ones: sent a frame's share at a time, the canvas's showing meanwhile
    r.set_sharp(Some(s));
    let mut sending = Vec::new();
    while r.sharp_sending() {
        let (t, px) = time(&mut r);
        assert!(!r.sharp_sending() || px == plain, "the last pictures show while the next are sent");
        sending.push(t);
        assert!(sending.len() < 100);
    }
    let (s_first, sharp) = time(&mut r);
    assert!(sharp != plain);
    let (s_held, _) = time(&mut r);
    let most = sending.iter().max().copied().unwrap_or_default();
    eprintln!("20 vector layers at 400 %: a picture {drawing:?}; the canvas's first {p_first:?}, held {p_held:?}");
    eprintln!(
        "sent over {} frames, the longest {most:?}; first sharp {s_first:?}, held {s_held:?} (with reading back)",
        sending.len()
    );
    assert!(drawing < Duration::from_millis(250), "a layer's picture {drawing:?}");
    for t in [most, s_first, s_held] {
        assert!(t < Duration::from_millis(20), "a frame took {t:?}");
    }
}

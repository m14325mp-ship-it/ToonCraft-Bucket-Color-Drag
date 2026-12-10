//! Vector layers past 100 % through the app's own frames: sharp once their pictures come, no frame
//! waiting for them, and the export as before (those on a real device skipped where there is none).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use tooncraft_engine::colour::Rgba;
use tooncraft_engine::export::frames::At;
use tooncraft_engine::export::render::{Antialiasing, Resampling};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::project::Project;
use tooncraft_engine::projfile::EditState;
use tooncraft_engine::vector::{VectorArt, VectorShape};
use tooncraft_gpu::{Gpu, Renderer, read_texture, wgpu};

use crate::Session;

fn quad(x0: f32, y0: f32, x1: f32, y1: f32, colour: u32) -> VectorShape {
    let pts = vec![Vec2 { x: x0, y: y0 }, Vec2 { x: x1, y: y0 }, Vec2 { x: x1, y: y1 }, Vec2 { x: x0, y: y1 }];
    VectorShape::filled(&[pts], Rgba::from_rgb_hex(colour))
}

/// A `canvas` project of one drawing with a vector layer of each of `quads` (`[x0, y0, x1, y1]`,
/// colour).
fn vector_project(canvas: (u32, u32), quads: &[([f32; 4], u32)]) -> Project {
    let mut p = Project::new("sharp", canvas.0, canvas.1, 24);
    let mut row = p.new_animation_layer("Row");
    let mut d = p.new_drawing(1, 1);
    d.layers = quads
        .iter()
        .enumerate()
        .map(|(i, &([x0, y0, x1, y1], colour))| {
            let mut l = p.new_vector_layer(&format!("Vector {i}"));
            l.vector = Some(VectorArt { shapes: vec![quad(x0, y0, x1, y1, colour)] });
            l.redraw();
            l
        })
        .collect();
    row.drawings = vec![d];
    p.scenes[0].layers = vec![row];
    p
}

/// A session on `p` in a window `size` pixels, zoomed to `zoom` about its middle.
fn session_at(p: Project, size: (u32, u32), zoom: f32) -> Arc<Session> {
    let s = Session::new();
    s.with(|st| st.editor.open(p, &EditState::default()));
    s.set_viewport(size.0 as f32, size.1 as f32, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.with(|st| {
        let k = zoom / st.editor.view().zoom();
        st.editor.gesture(Vec2::new(size.0 as f32 / 2.0, size.1 as f32 / 2.0), Vec2::ZERO, k, 0.0);
    });
    s
}

fn target(gpu: &Gpu, size: (u32, u32)) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// One frame of `s` drawn into `out` as the app draws it, the GPU waited for: how long it took.
fn frame(s: &Session, gpu: &Gpu, r: &mut Renderer, out: &wgpu::Texture, size: (u32, u32)) -> Duration {
    let view = out.create_view(&wgpu::TextureViewDescriptor::default());
    let started = Instant::now();
    let commands = s.render(r, &gpu.device, &gpu.queue, &view, size);
    let done = gpu.queue.submit([commands]);
    let _ = gpu.device.poll(wgpu::PollType::Wait { submission_index: Some(done), timeout: None });
    started.elapsed()
}

/// Frames of `s` until its sharp pictures are drawn and shown (at most `most`), a display's
/// frame apart: each frame's time.
fn until_settled(s: &Session, gpu: &Gpu, r: &mut Renderer, out: &wgpu::Texture, size: (u32, u32)) -> Vec<Duration> {
    let mut times = vec![frame(s, gpu, r, out, size)];
    let began = Instant::now();
    while s.wants_frames() && began.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(8));
        times.push(frame(s, gpu, r, out, size));
    }
    assert!(!s.wants_frames(), "settled within 20 s");
    // (and one more: the pictures sent last frame shown)
    times.push(frame(s, gpu, r, out, size));
    times
}

/// How many pixels of row `y` within `xs` are part way between the paper and the ink.
fn ramp(px: &[u8], width: u32, y: u32, xs: std::ops::Range<u32>) -> usize {
    xs.filter(|x| (8..=247).contains(&px[((y * width + x) * 4) as usize])).count()
}

#[test]
fn a_vector_layer_at_400_percent_shows_sharp_through_the_apps_frames() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (512, 512);
    let p = vector_project((256, 256), &[([100.3, 90.0, 150.3, 170.0], 0x000000)]);
    let s = session_at(p, size, 4.0);
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    // where the left edge shows: canvas x 100.3, rows of y 110 to 150
    let m = s.view_map();
    assert!((m[0] - 4.0).abs() < 1e-3 && m[1] == 0.0, "the view at 400 %: {m:?}");
    let x = (m[0] * 100.3 + m[4]) as u32;
    let rows: Vec<u32> = [110.0, 130.0, 150.0].iter().map(|y| (m[3] * y + m[5]) as u32).collect();
    let xs = x - 12..x + 12;
    frame(&s, &gpu, &mut r, &out, size);
    let before = read_texture(&gpu, &out, size.0, size.1).unwrap();
    let times = until_settled(&s, &gpu, &mut r, &out, size);
    let after = read_texture(&gpu, &out, size.0, size.1).unwrap();
    for &y in &rows {
        let (b, a) = (ramp(&before, size.0, y, xs.clone()), ramp(&after, size.0, y, xs.clone()));
        eprintln!("row {y}: ramp {b} px at first, {a} px settled ({} frames)", times.len());
        assert!(b >= 4, "the first frame shows the canvas's pixel ({b})");
        assert!(a <= 2, "settled: {a} px of ramp");
        let first = |px: &[u8]| xs.clone().find(|x| px[((y * size.0 + x) * 4) as usize] < 128).unwrap();
        assert!(first(&before).abs_diff(first(&after)) <= 2, "the edge where it was");
    }
}

#[test]
fn twenty_vector_layers_at_400_percent_never_hold_a_frame_up() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let (canvas, size) = ((1920, 1080), (2560, 1600));
    let quads: Vec<([f32; 4], u32)> = (0..20)
        .map(|i| {
            let (x, y) = (700.0 + 13.7 * i as f32, 400.0 + 9.3 * i as f32);
            ([x, y, x + 300.5, y + 200.25], 0x101010 * (i % 15 + 1))
        })
        .collect();
    let s = session_at(vector_project(canvas, &quads), size, 1.0);
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    // the canvas shown before, its pictures sent (as the app has it before a zoom)
    until_settled(&s, &gpu, &mut r, &out, size);
    let mid = Vec2::new(size.0 as f32 / 2.0, size.1 as f32 / 2.0);
    s.with(|st| st.editor.gesture(mid, Vec2::ZERO, 4.0, 0.0));
    let settle = Instant::now();
    let zoomed = until_settled(&s, &gpu, &mut r, &out, size);
    let settled = settle.elapsed();
    // a pinch of ten frames from there, then resting again
    let mut pinch = Vec::new();
    for _ in 0..10 {
        s.with(|st| st.editor.gesture(mid, Vec2::new(3.0, 2.0), 1.02, 0.0));
        pinch.push(frame(&s, &gpu, &mut r, &out, size));
        std::thread::sleep(Duration::from_millis(8));
    }
    let rested = until_settled(&s, &gpu, &mut r, &out, size);
    let held: Vec<Duration> = (0..5).map(|_| frame(&s, &gpu, &mut r, &out, size)).collect();
    // and back to 100 %, the sharp pictures let go of (a few frames' share of their textures each)
    s.with(|st| {
        let k = 1.0 / st.editor.view().zoom();
        st.editor.gesture(mid, Vec2::ZERO, k, 0.0);
    });
    let mut back = until_settled(&s, &gpu, &mut r, &out, size);
    back.extend((0..10).map(|_| frame(&s, &gpu, &mut r, &out, size)));
    let most = |t: &[Duration]| t.iter().max().copied().unwrap_or_default();
    eprintln!(
        "20 vector layers at 400 %: sharp in {settled:?} over {} frames, the longest {:?}; pinch's longest {:?}; \
         after it {} frames, the longest {:?}; held {:?}; back at 100 % the longest {:?}",
        zoomed.len(),
        most(&zoomed),
        most(&pinch),
        rested.len(),
        most(&rested),
        most(&held),
        most(&back),
    );
    let all = [("zoomed", &zoomed), ("pinch", &pinch), ("rested", &rested), ("held", &held), ("back", &back)];
    for (what, times) in all {
        assert!(most(times) < Duration::from_millis(20), "{what}: a frame took {:?}", most(times));
    }
    assert!(settled < Duration::from_secs(5), "sharp in {settled:?}");
}

#[test]
fn the_export_is_the_same_zoomed_in_with_sharp_pictures_shown() {
    let Some(gpu) = Gpu::headless().map_err(|e| eprintln!("skipped: {e}")).ok() else { return };
    let size = (512, 512);
    let s = session_at(vector_project((256, 256), &[([100.3, 90.0, 150.3, 170.0], 0x204080)]), size, 1.0);
    let exported = |s: &Session| {
        let p = s.with(|st| st.editor.project.clone());
        let aa = Antialiasing { passes: 17, always: false };
        crate::export::draw(&p, At { scene: 0, frame: 1 }, p.width, p.height, Resampling::Standard, aa)
    };
    let before = exported(&s);
    let mut r = Renderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let out = target(&gpu, size);
    s.with(|st| st.editor.gesture(Vec2::new(256.0, 256.0), Vec2::ZERO, 3.0, 0.0));
    until_settled(&s, &gpu, &mut r, &out, size);
    assert!(!s.with(|st| st.sharp.busy()) && !r.sharp_sending());
    assert!(exported(&s) == before);
}

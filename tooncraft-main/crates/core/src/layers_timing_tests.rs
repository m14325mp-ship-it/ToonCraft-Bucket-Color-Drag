//! Drawing a stroke and dragging a row among 5, 10 and 20 rows on a 1920 × 1080 canvas, some of
//! them imported pictures (2048 pixels a side, as symbols or as pixel layers) and SVG files: what
//! each frame costs.

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tooncraft_engine::project::{Drawing, Project};
use tooncraft_engine::projfile::EditState;
use tooncraft_gpu::Gpu;

use super::drag_timing_tests::{Costs, H, W, drag_with, gpu, painted, svg};
use crate::Session;
use crate::editor::Tool;
use crate::library_import::{Picture, decode_picture};

/// The moves a frame of a stroke takes in, and how far they go together (screen pixels).
const SAMPLES: usize = 4;
const STROKE_STEP: f32 = 12.0;

/// A 2048 × 2048 picture read from a PNG file: opaque but for a clear edge.
fn picture() -> &'static Picture {
    static P: OnceLock<Picture> = OnceLock::new();
    P.get_or_init(|| {
        let img = image::RgbaImage::from_fn(2048, 2048, |x, y| {
            let edge = x < 64 || y < 64 || x >= 1984 || y >= 1984;
            image::Rgba([(x / 8) as u8, (y / 8) as u8, 120, if edge { 0 } else { 255 }])
        });
        let mut bytes = std::io::Cursor::new(Vec::new());
        img.write_to(&mut bytes, image::ImageFormat::Png).expect("encoded");
        decode_picture(bytes.get_ref()).expect("decoded")
    })
}

/// The selected row's name.
fn selected(s: &Session) -> String {
    s.with(|st| {
        let at = st.editor.selected_layer();
        st.editor.clip().and_then(|c| c.layers.get(at)).map(|r| r.name.clone()).unwrap_or_default()
    })
}

fn select(s: &Session, name: &str) {
    let at = s.with(|st| st.editor.clip().and_then(|c| c.layers.iter().position(|r| r.name == name)));
    s.select_layer(at.expect("the row") as u32);
}

/// A session on a project of `n` rows: two in five imported pictures (symbols when `as_symbols`),
/// one in five an imported SVG file of twelve shapes, the rest painted; the first picture's row's
/// name, and what taking a picture in took.
fn session(n: usize, as_symbols: bool) -> (Arc<Session>, String, f64) {
    let (pictures, svgs) = (n * 2 / 5, n / 5);
    let rows = n - pictures - svgs;
    let mut p = Project::new("layers", W, H, 24);
    let mut list = Vec::new();
    for i in 0..rows {
        let mut row = p.new_animation_layer(&format!("Row {i}"));
        let mut d: Drawing = p.new_drawing(1, 1);
        d.layers[0].pixels = painted(60 + (i * 20) as u8, 1.0 - i as f32 / rows as f32 * 0.5);
        row.drawings = vec![d];
        list.push(row);
    }
    p.scenes[0].layers = list;
    let s = Session::new();
    s.with(|st| st.editor.open(p, &EditState::default()));
    s.set_viewport(2000.0, 1200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.fit();
    let picture = picture();
    let (mut first, mut taking) = (String::new(), 0.0);
    for i in 0..pictures.max(svgs) {
        if i < pictures {
            let t = Instant::now();
            s.with(|st| assert!(st.editor.import_image(&format!("Photo {i}.png"), picture, as_symbols)));
            taking += t.elapsed().as_secs_f64() * 1e3 / pictures as f64;
            if i == 0 {
                first = selected(&s);
            }
        }
        if i < svgs {
            s.add_layer();
            s.with(|st| assert!(st.editor.import_svg(&format!("Shapes {i}.svg"), svg(4).as_bytes()).is_ok()));
        }
    }
    (s, first, taking)
}

fn told(what: &str, c: &Costs, samples: usize) {
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    println!(
        "  {what}: {:.2} ms a frame (moves {:.2}, {:.3} each; gathering {:.2}; sending and drawing {:.2} of which \
         {:.2} making the commands; {} texture writes, {} bindings made, {:.1} canvases laid); still frame {:.2}; \
         first frame {:.1}; press and lift {:.2}",
        ms(c.total()),
        ms(c.input),
        ms(c.input) / samples as f64,
        ms(c.gather),
        ms(c.draw),
        ms(c.encode),
        c.writes,
        c.binds,
        c.laid,
        ms(c.still),
        ms(c.first),
        ms(c.ends),
    );
}

/// What a frame costs among `n` rows: of a stroke on the lowest painted row, of a stroke on a new
/// row over all, and of dragging the first picture.
pub(super) fn measured(n: usize, as_symbols: bool, gpu: Option<&Gpu>) -> [Costs; 3] {
    let (s, photo, taking) = session(n, as_symbols);
    println!(
        "{n} rows, pictures as {}: a picture taken in in {taking:.1} ms",
        if as_symbols { "symbols" } else { "pixel layers" }
    );
    select(&s, "Row 0");
    s.tap_tool(Tool::Brush);
    let _ = drag_with(&s, gpu, SAMPLES, STROKE_STEP);
    let under = drag_with(&s, gpu, SAMPLES, STROKE_STEP);
    told("a stroke on a painted row", &under, SAMPLES);
    select(&s, &photo);
    s.add_layer();
    s.add_layer();
    s.tap_tool(Tool::Brush);
    let _ = drag_with(&s, gpu, SAMPLES, STROKE_STEP);
    let over = drag_with(&s, gpu, SAMPLES, STROKE_STEP);
    told(&format!("a stroke on a new row ({})", selected(&s)), &over, SAMPLES);
    select(&s, &photo);
    s.tap_tool(Tool::Pointer);
    let _ = drag_with(&s, gpu, 1, 2.0);
    let moved = drag_with(&s, gpu, 1, 2.0);
    told("the first picture dragged", &moved, 1);
    [under, over, moved]
}

#[test]
fn a_stroke_or_a_drag_among_pictures_keeps_each_frame_quick() {
    let gpu = gpu();
    let mut most = None;
    for as_symbols in [true, false] {
        for n in [5, 10, 20] {
            let costs = measured(n, as_symbols, gpu.as_ref());
            if as_symbols && n == 20 {
                most = Some(costs);
            }
        }
    }
    let (Some([under, over, moved]), true) = (most, gpu.is_some()) else { return };
    // a picture put in as a symbol and an SVG file's group are laid only where they lie, not over
    // the whole canvas each. Before, on the PC that measured it, among 20 rows a frame of the
    // stroke under them laid 10.1 canvases, of the stroke on the new row 8.3, of the drag 9.7.
    // A stroke lays the rows over it again only where its last step went, not over the canvas:
    // before, among 20 rows a frame of the stroke under them laid 6.1 canvases, of the stroke on
    // the new row 4.8.
    assert!(under.laid < 2.0, "{under:?}");
    assert!(over.laid < 2.0, "{over:?}");
    assert!(moved.laid < 7.5, "{moved:?}");
    for c in [&under, &over, &moved] {
        assert!(c.total() < Duration::from_millis(40), "{c:?}");
    }
}

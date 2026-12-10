//! Vector layers drawn sharp past 100 %. A vector layer's picture is drawn at the canvas's pixels,
//! so zoomed in it shows them as a pixel layer does. Past 100 % its shapes are drawn again at the
//! view's scale over the part of the canvas in sight (and a margin round it), and the frame is
//! composited in that scaled plane, a screen's size, in place of at the canvas's pixels. Nothing
//! changes while no vector layer has such a picture.

use std::any::Any;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, mpsc};

use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::raster::Raster;
use tooncraft_engine::vector::VectorArt;

use crate::{Area, Frame, FrameLayer, FrameSelection, UNMOVED, ViewMap};

/// The view's scale (screen pixels to a canvas pixel) past which vector layers are drawn sharp.
pub const SHARP_ABOVE: f32 = 1.001;

/// How far sharp pictures reach past the part in sight, each side, as a share of its size: a pan
/// within it keeps them.
pub const SHARP_MARGIN: f32 = 0.25;

/// The most pixels a side of a sharp picture.
pub const SHARP_MOST_SIDE: u32 = 8192;

/// The most tiles of new sharp pictures a frame sends to their textures (6 MB): the last ones
/// show until they are all sent.
pub const SHARP_SEND_TILES: usize = 384;

/// The most textures of sharp pictures no longer shown a frame lets go of (each a fraction of a
/// millisecond).
pub(crate) const SHARP_LET_GO_TEXTURES: usize = 4;

/// `t` dropped away from the frames, on a thread of its own: a screen's worth of pictures' tiles
/// takes milliseconds to let go of. (Here, should the thread not start.)
pub fn let_go<T: Send + 'static>(t: T) {
    static AWAY: OnceLock<Option<mpsc::Sender<Box<dyn Any + Send>>>> = OnceLock::new();
    let away = AWAY.get_or_init(|| {
        let (send, take) = mpsc::channel::<Box<dyn Any + Send>>();
        let thread = std::thread::Builder::new().name("let go".into()).spawn(move || take.iter().for_each(drop));
        thread.ok().map(|_| send)
    });
    if let Some(away) = away {
        let _ = away.send(Box::new(t));
    }
}

/// One vector layer's shapes drawn in a plane: the picture, its corner in the plane's pixels, and
/// the stamp of the layer's own picture and its map to the canvas it was drawn for (a layer
/// changed or moved since shows its own picture until it is drawn again).
#[derive(Clone, Debug)]
pub struct SharpLayer {
    pub pixels: Raster,
    pub at: (i32, i32),
    pub stamp: u64,
    pub transform: [f32; 6],
}

/// Vector layers' sharp pictures: the plane they were drawn in (canvas pixels to it, a scale and a
/// move), the part of the canvas they hold `[x0, y0, x1, y1]`, and each by its layer's id.
#[derive(Clone, Debug)]
pub struct Sharp {
    pub plane: [f32; 6],
    pub holds: [f32; 4],
    pub layers: HashMap<u64, SharpLayer>,
    generation: u64,
}

static GENERATION: AtomicU64 = AtomicU64::new(1);

impl Sharp {
    pub fn new(plane: [f32; 6], holds: [f32; 4], layers: HashMap<u64, SharpLayer>) -> Sharp {
        Sharp { plane, holds, layers, generation: GENERATION.fetch_add(1, Ordering::Relaxed) }
    }

    /// The one usable for `layer`: drawn for its picture as it is, where it is.
    fn for_layer(&self, layer: &FrameLayer<'_>) -> Option<&SharpLayer> {
        self.layers
            .get(&layer.id)
            .filter(|s| layer.nested.is_none() && s.stamp == layer.pixels.stamp() && s.transform == layer.transform)
    }
}

fn affine(m: [f32; 6]) -> Affine {
    let [a, b, c, d, e, f] = m;
    Affine { a, b, c, d, e, f }
}

/// `first`, then `next`.
fn then(first: [f32; 6], next: [f32; 6]) -> [f32; 6] {
    let m = affine(first).then(affine(next));
    [m.a, m.b, m.c, m.d, m.e, m.f]
}

fn upright(view: ViewMap) -> bool {
    let [a, b, c, d, ..] = view;
    b == 0.0 && c == 0.0 && a > 0.0 && (a - d).abs() <= a * 1e-6
}

/// The plane for `view` past [`SHARP_ABOVE`]: the canvas scaled as the view scales it, moved by the
/// view's fraction of a pixel when it isn't turned (so that the plane's pixels are the screen's).
pub fn plane_for(view: ViewMap) -> Option<[f32; 6]> {
    if !view.iter().all(|v| v.is_finite()) {
        return None;
    }
    let [a, b, c, d, e, f] = view;
    let k = (a * d - b * c).abs().sqrt();
    if k.is_nan() || k <= SHARP_ABOVE {
        return None;
    }
    let (x, y) = if upright(view) { (e - e.floor(), f - f.floor()) } else { (0.0, 0.0) };
    Some([k, 0.0, 0.0, k, x, y])
}

/// The part of the canvas `[x0, y0, x1, y1]` a target `target` pixels shows through `view`.
pub fn in_sight(view: ViewMap, target: (u32, u32)) -> Option<[f32; 4]> {
    let back = affine(view).inverse()?;
    let (w, h) = (target.0 as f32, target.1 as f32);
    let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| back.apply(Vec2::new(x, y)));
    let mut r = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for p in corners {
        r = [r[0].min(p.x), r[1].min(p.y), r[2].max(p.x), r[3].max(p.y)];
    }
    r.iter().all(|v| v.is_finite()).then_some(r)
}

/// What sharp pictures made for `view` hold: the part in sight and [`SHARP_MARGIN`] round it.
pub fn holds_for(view: ViewMap, target: (u32, u32)) -> Option<[f32; 4]> {
    let [x0, y0, x1, y1] = in_sight(view, target)?;
    let (mx, my) = ((x1 - x0) * SHARP_MARGIN, (y1 - y0) * SHARP_MARGIN);
    Some([x0 - mx, y0 - my, x1 + mx, y1 + my])
}

/// Whether `outer` holds all of `inner`.
pub fn holds(outer: [f32; 4], inner: [f32; 4]) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && outer[2] >= inner[2] && outer[3] >= inner[3]
}

/// The shapes of a vector layer whose own picture has `stamp` and goes on the canvas through
/// `transform`, drawn in `plane` over the part `holds` of the canvas (at most
/// [`SHARP_MOST_SIDE`] pixels a side).
pub fn draw_sharp(art: &VectorArt, transform: [f32; 6], stamp: u64, plane: [f32; 6], holds: [f32; 4]) -> SharpLayer {
    let p = affine(plane);
    let (a, b) = (p.apply(Vec2::new(holds[0], holds[1])), p.apply(Vec2::new(holds[2], holds[3])));
    let (x0, y0) = (a.x.min(b.x).floor(), a.y.min(b.y).floor());
    let side = |len: f32| (len.ceil().max(1.0) as u32).min(SHARP_MOST_SIDE);
    let (w, h) = (side(a.x.max(b.x) - x0), side(a.y.max(b.y) - y0));
    let m = then(then(transform, plane), [1.0, 0.0, 0.0, 1.0, -x0, -y0]);
    let pixels = art.mapped(affine(m)).render(w, h);
    SharpLayer { pixels, at: (x0 as i32, y0 as i32), stamp, transform }
}

/// The plane to composite `frame` in for `view` in a target `target` pixels with `sharp`'s
/// pictures, and the part of it in sight: none when the view isn't past 100 %, the pictures don't
/// hold what it shows, or none is for a layer of the frame. At the pictures' scale (a pan) their
/// own plane, so they stay pixel for pixel.
pub(crate) fn engage(sharp: &Sharp, frame: &Frame<'_>, view: ViewMap, target: (u32, u32)) -> Option<([f32; 6], Area)> {
    let now = plane_for(view)?;
    if !holds(sharp.holds, in_sight(view, target)?) || !frame.leaves().iter().any(|l| sharp.for_layer(l).is_some()) {
        return None;
    }
    let same = upright(view) && (now[0] - sharp.plane[0]).abs() <= sharp.plane[0] * 1e-5;
    let plane = if same { sharp.plane } else { now };
    // the plane's part in sight: the target carried back through the view as the plane sees it
    let sight = in_sight(then(invert(plane)?, view), target)?;
    let (x0, y0) = (sight[0].floor(), sight[1].floor());
    let (w, h) = ((sight[2].ceil() - x0).max(1.0), (sight[3].ceil() - y0).max(1.0));
    let area = Area { x: x0 as i32, y: y0 as i32, width: w as u32, height: h as u32 };
    Some((plane, area))
}

fn invert(m: [f32; 6]) -> Option<[f32; 6]> {
    let i = affine(m).inverse()?;
    Some([i.a, i.b, i.c, i.d, i.e, i.f])
}

/// The view from the plane `plane` to the target.
pub(crate) fn view_in(view: ViewMap, plane: [f32; 6]) -> ViewMap {
    invert(plane).map_or(view, |back| then(back, view))
}

/// The id of `s`'s texture, `layer`'s sharp picture: one for each picture, so that the next one
/// is sent while this one shows.
pub(crate) fn texture_id(layer: u64, s: &SharpLayer) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (layer, s.pixels.stamp(), s.at, s.pixels.width(), s.pixels.height()).hash(&mut h);
    h.finish() | (1 << 63)
}

/// `frame` in `plane`: every map carried into it, each vector layer with a sharp picture showing
/// that, and pictures shown pixel for pixel taking the nearest pixel (as the screen shows the
/// canvas's when zoomed in).
pub(crate) fn in_plane<'c>(frame: &Frame<'c>, sharp: &'c Sharp, plane: [f32; 6]) -> Frame<'c> {
    let back = invert(sharp.plane).unwrap_or(UNMOVED);
    let layers = frame
        .layers
        .iter()
        .map(|item| {
            item.map(&mut |l: &FrameLayer<'c>| match sharp.for_layer(l) {
                Some(s) => {
                    let at = [1.0, 0.0, 0.0, 1.0, s.at.0 as f32, s.at.1 as f32];
                    let transform = if plane == sharp.plane { at } else { then(then(at, back), plane) };
                    FrameLayer {
                        id: texture_id(l.id, s),
                        pixels: &s.pixels,
                        transform,
                        nearest: false,
                        nested: None,
                        ..*l
                    }
                }
                None => FrameLayer {
                    transform: then(l.transform, plane),
                    nearest: l.nearest || l.transform == UNMOVED,
                    ..*l
                },
            })
        })
        .collect();
    let selection = frame.selection.map(|s| FrameSelection { transform: then(s.transform, plane), ..s });
    let k = plane[0];
    let scaled = |v: u32| ((v as f32 * k).ceil() as u32).max(1);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (frame.revision, sharp.generation, plane.map(f32::to_bits)).hash(&mut h);
    Frame {
        canvas: (scaled(frame.canvas.0), scaled(frame.canvas.1)),
        paper: frame.paper,
        paper_infinite: frame.paper_infinite,
        layers,
        selection,
        revision: h.finish(),
    }
}

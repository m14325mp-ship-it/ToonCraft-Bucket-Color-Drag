//! Vector layers kept sharp on the canvas past 100 %: each vector layer the frame shows as drawn
//! has its shapes drawn again at the view's scale over the part in sight (see
//! `tooncraft_gpu::Sharp`), away from the frames on a worker of its own, so that no frame waits
//! for them. A batch is begun for the view as it is, and when it is done the next one for the view
//! as it is then: while the view moves (a pinch) they follow it as fast as they are drawn, and the
//! last ones show meanwhile (scaled, while they hold what shows; else the canvas's pictures show).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use tooncraft_engine::vector::VectorArt;
use tooncraft_gpu as gpu;
use tooncraft_gpu::{Sharp, SharpLayer};

use crate::editor::Editor;

/// A layer the frame shows: its id, its picture's stamp and its map to the canvas.
pub(crate) type Shown = (u64, u64, [f32; 6]);

struct Job {
    id: u64,
    art: VectorArt,
    stamp: u64,
    transform: [f32; 6],
}

/// A batch being drawn on the worker.
struct Making {
    plane: [f32; 6],
    holds: [f32; 4],
    /// Told to the worker when the batch is no longer wanted.
    stop: Arc<AtomicBool>,
    drawn: mpsc::Receiver<(u64, SharpLayer)>,
    left: usize,
    done: HashMap<u64, SharpLayer>,
}

impl Drop for Making {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(crate) struct SharpVectors {
    shown: Option<Arc<Sharp>>,
    making: Option<Making>,
    target: (u32, u32),
    /// Whether the renderer was still sending the last ones (see `Renderer::sharp_sending`).
    sending: bool,
}

/// The open clip's vector layers: their shapes and their pictures' stamps, by id.
fn vector_layers(editor: &Editor) -> HashMap<u64, (&VectorArt, u64)> {
    let mut out = HashMap::new();
    for row in editor.clip().map_or(&[][..], |c| &c.layers[..]) {
        for l in row.drawings.iter().flat_map(|d| &d.layers) {
            if let Some(art) = l.vector.as_ref() {
                out.insert(l.id, (art, l.pixels.stamp()));
            }
        }
    }
    out
}

/// `jobs` drawn in `plane` over `holds` on a worker, each sent when drawn, until `stop`.
fn draw_away(
    jobs: Vec<Job>,
    plane: [f32; 6],
    holds: [f32; 4],
    stop: Arc<AtomicBool>,
) -> Option<mpsc::Receiver<(u64, SharpLayer)>> {
    let (send, drawn) = mpsc::channel();
    std::thread::Builder::new()
        .name("sharp vectors".into())
        .spawn(move || {
            for job in jobs {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let s = gpu::draw_sharp(&job.art, job.transform, job.stamp, plane, holds);
                if send.send((job.id, s)).is_err() {
                    return;
                }
            }
        })
        .ok()?;
    Some(drawn)
}

impl SharpVectors {
    /// The target's size in pixels, and whether the renderer is still sending sharp pictures.
    pub(crate) fn set_target(&mut self, size: (u32, u32), sending: bool) {
        self.target = size;
        self.sending = sending;
    }

    /// Whether frames are wanted to finish them: a batch being drawn, or pictures being sent.
    pub(crate) fn busy(&self) -> bool {
        self.making.is_some() || self.sending
    }

    /// One frame's step at `view` (canvas to target pixels), the frame showing `shown`: the
    /// pictures to show it with. Never waits for them to be drawn.
    pub(crate) fn step(&mut self, editor: &Editor, shown: &[Shown], view: [f32; 6]) -> Option<Arc<Sharp>> {
        let plane = gpu::plane_for(view).filter(|_| !editor.playing());
        let (Some(plane), Some(holds), Some(sight)) =
            (plane, gpu::holds_for(view, self.target), gpu::in_sight(view, self.target))
        else {
            // (the pictures let go of away from the frame)
            gpu::let_go((self.shown.take(), self.making.take()));
            return None;
        };
        if let Some(m) = self.making.as_mut() {
            while let Ok((id, s)) = m.drawn.try_recv() {
                m.done.insert(id, s);
                m.left = m.left.saturating_sub(1);
            }
            let ended = m.left > 0 && matches!(m.drawn.try_recv(), Err(mpsc::TryRecvError::Disconnected));
            if m.left == 0 || ended {
                let (plane, holds, done) = (m.plane, m.holds, std::mem::take(&mut m.done));
                self.making = None;
                gpu::let_go(self.shown.replace(Arc::new(Sharp::new(plane, holds, done))));
            } else {
                return self.shown.clone();
            }
        }
        let arts = vector_layers(editor);
        let wanted: Vec<Shown> =
            shown.iter().copied().filter(|(id, stamp, _)| arts.get(id).is_some_and(|a| a.1 == *stamp)).collect();
        if wanted.is_empty() {
            gpu::let_go(self.shown.take());
            return None;
        }
        // at the view's scale and holding what shows: only the layers changed since; else all again
        let kept = self.shown.as_ref().filter(|s| s.plane[0] == plane[0] && gpu::holds(s.holds, sight));
        let (plane, holds, mut done) = match kept {
            Some(s) => (s.plane, s.holds, s.layers.clone()),
            None => (plane, holds, HashMap::new()),
        };
        let before = done.len();
        done.retain(|id, _| wanted.iter().any(|w| w.0 == *id));
        let jobs: Vec<Job> = wanted
            .iter()
            .filter(|(id, stamp, t)| done.get(id).is_none_or(|s| s.stamp != *stamp || s.transform != *t))
            .filter_map(|&(id, stamp, transform)| Some(Job { id, art: arts.get(&id)?.0.clone(), stamp, transform }))
            .collect();
        if jobs.is_empty() {
            if kept.is_some() && done.len() != before {
                // (a layer no longer shown: its picture goes)
                gpu::let_go(self.shown.replace(Arc::new(Sharp::new(plane, holds, done))));
            }
            return self.shown.clone();
        }
        let stop = Arc::new(AtomicBool::new(false));
        let left = jobs.len();
        if let Some(drawn) = draw_away(jobs, plane, holds, stop.clone()) {
            self.making = Some(Making { plane, holds, stop, drawn, left, done });
        }
        self.shown.clone()
    }
}

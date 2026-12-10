//! A touch screen's fingers on the canvas, as egui-winit hands them on: two move, zoom and turn the
//! canvas, a quick tap of two undoes and of three redoes, and one draws (with Finger Drawing on),
//! once.

use egui::{Event, TouchPhase};
use tooncraft_core::{Pref, Session, SettingsControl, Tool};

use crate::ui::{self, UiState};

const SCREEN: (f32, f32) = (1440.0, 900.0);
/// A frame's time: 50 ms (a tap of a frame is quick, a stroke of a few frames long enough).
const FRAME: f64 = 0.05;
const MID: (f32, f32) = (720.0, 450.0);

thread_local! {
    static CLOCK: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

struct Desk {
    ctx: egui::Context,
    session: std::sync::Arc<Session>,
    state: UiState,
}

impl Desk {
    fn new() -> Desk {
        let ctx = egui::Context::default();
        ui::prepare(&ctx);
        let mut desk = Desk { ctx, session: Session::new(), state: UiState::default() };
        desk.session.tap_tool(Tool::Brush);
        for _ in 0..3 {
            desk.frame(Vec::new());
        }
        desk
    }

    /// One frame with `events`.
    fn frame(&mut self, events: Vec<Event>) {
        let time = CLOCK.with(|c| {
            c.set(c.get() + FRAME);
            c.get()
        });
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SCREEN.0, SCREEN.1))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let (session, state) = (&self.session, &mut self.state);
        self.ctx.run_ui(raw, |ui| ui::editor(ui, session, state)).textures_delta.clear();
    }

    /// Fingers `paths` (each its places, one a frame; all of one length) touching with `force`:
    /// down at the first place, moved through the rest and lifted at the last. Each frame's touches
    /// come as egui-winit gives them: the first finger's also as egui's pointer (the mouse).
    fn fingers(&mut self, paths: &[Vec<(f32, f32)>], force: Option<f32>) {
        self.fingers_from(1, paths, force);
    }

    fn fingers_from(&mut self, first: u64, paths: &[Vec<(f32, f32)>], force: Option<f32>) {
        self.fingers_held(first, paths, force);
        let ends: Vec<(f32, f32)> = paths.iter().map(|p| *p.last().unwrap()).collect();
        self.frame(touches(first, &ends, TouchPhase::End, force));
    }

    /// As [`Desk::fingers_from`], the fingers left down.
    fn fingers_held(&mut self, first: u64, paths: &[Vec<(f32, f32)>], force: Option<f32>) {
        for k in 0..paths[0].len() {
            let at: Vec<(f32, f32)> = paths.iter().map(|p| p[k]).collect();
            let phase = if k == 0 { TouchPhase::Start } else { TouchPhase::Move };
            self.frame(touches(first, &at, phase, force));
        }
    }

    /// The canvas-to-screen map: its scale, its turn (degrees) and where it puts canvas point `p`.
    fn view(&self) -> View {
        let m = self.session.view_map();
        View { m: [m[0], m[1], m[2], m[3], m[4], m[5]] }
    }

    fn can_undo(&self) -> bool {
        self.session.tool_state().can_undo
    }

    fn can_redo(&self) -> bool {
        self.session.tool_state().can_redo
    }
}

#[derive(Clone, Copy, Debug)]
struct View {
    m: [f32; 6],
}

impl View {
    fn scale(&self) -> f32 {
        self.m[0].hypot(self.m[1])
    }

    fn degrees(&self) -> f32 {
        self.m[1].atan2(self.m[0]).to_degrees()
    }

    fn on_screen(&self, p: (f32, f32)) -> (f32, f32) {
        let m = self.m;
        (m[0] * p.0 + m[2] * p.1 + m[4], m[1] * p.0 + m[3] * p.1 + m[5])
    }

    fn on_canvas(&self, s: (f32, f32)) -> (f32, f32) {
        let m = self.m;
        let det = m[0] * m[3] - m[2] * m[1];
        let (x, y) = (s.0 - m[4], s.1 - m[5]);
        ((m[3] * x - m[2] * y) / det, (m[0] * y - m[1] * x) / det)
    }
}

/// One frame's touches of fingers `first`, `first + 1`, … at `at`, in `phase`, as egui-winit hands
/// them on: each touch, and the first finger's as egui's pointer as well.
fn touches(first: u64, at: &[(f32, f32)], phase: TouchPhase, force: Option<f32>) -> Vec<Event> {
    let mut events = Vec::new();
    for (k, &(x, y)) in at.iter().enumerate() {
        let pos = egui::pos2(x, y);
        events.push(Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(first + k as u64),
            phase,
            pos,
            force,
        });
        if k == 0 {
            let button = |pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            match phase {
                TouchPhase::Start => events.extend([Event::PointerMoved(pos), button(true)]),
                TouchPhase::Move => events.push(Event::PointerMoved(pos)),
                TouchPhase::End | TouchPhase::Cancel => events.extend([button(false), Event::PointerGone]),
            }
        }
    }
    events
}

/// Two fingers' paths over `n` frames, each at `spread` from `centre` turned by `turn` degrees,
/// all three going from their first value to their second.
fn pair(n: usize, centre: [(f32, f32); 2], spread: [f32; 2], turn: [f32; 2]) -> Vec<Vec<(f32, f32)>> {
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let mut paths = vec![Vec::new(), Vec::new()];
    for k in 0..=n {
        let t = k as f32 / n as f32;
        let c = (lerp(centre[0].0, centre[1].0, t), lerp(centre[0].1, centre[1].1, t));
        let r = lerp(spread[0], spread[1], t);
        let a = lerp(turn[0], turn[1], t).to_radians();
        let (dx, dy) = (r * a.cos(), r * a.sin());
        paths[0].push((c.0 - dx, c.1 - dy));
        paths[1].push((c.0 + dx, c.1 + dy));
    }
    paths
}

fn near(a: (f32, f32), b: (f32, f32), within: f32) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) <= within
}

/// One finger's path across the canvas over `n` frames.
fn line(n: usize) -> Vec<Vec<(f32, f32)>> {
    vec![(0..=n).map(|k| (600.0 + 20.0 * k as f32, 400.0 + 8.0 * k as f32)).collect()]
}

#[test]
fn two_fingers_spreading_zoom_the_canvas_about_their_midpoint() {
    let mut d = Desk::new();
    let before = d.view();
    let under = before.on_canvas(MID);
    d.fingers_held(1, &pair(10, [MID, MID], [100.0, 200.0], [0.0, 0.0]), None);
    let after = d.view();
    let zoom = after.scale() / before.scale();
    assert!((zoom - 2.0).abs() < 0.05, "spread twice as wide: zoomed {zoom}");
    assert!(near(after.on_screen(under), MID, 1.0), "the midpoint's canvas point stays: {:?}", after.on_screen(under));
    assert!((after.degrees() - before.degrees()).abs() < 0.5, "not turned");
    d.frame(touches(1, &[(520.0, 450.0), (920.0, 450.0)], TouchPhase::End, None));
    assert!(!d.can_undo(), "no stroke laid");
}

#[test]
fn two_fingers_turning_turn_the_canvas() {
    let mut d = Desk::new();
    let before = d.view();
    let under = before.on_canvas(MID);
    d.fingers_held(1, &pair(12, [MID, MID], [150.0, 150.0], [0.0, 60.0]), None);
    let after = d.view();
    let turned = after.degrees() - before.degrees();
    assert!((turned - 60.0).abs() < 1.0, "turned with the fingers: {turned}°");
    assert!((after.scale() / before.scale() - 1.0).abs() < 0.02, "not zoomed");
    assert!(near(after.on_screen(under), MID, 1.0), "about their midpoint");
    assert!(!d.can_undo());
}

#[test]
fn two_fingers_moving_together_move_the_canvas() {
    let mut d = Desk::new();
    let before = d.view();
    let to = (MID.0 + 120.0, MID.1 + 80.0);
    d.fingers_held(1, &pair(8, [MID, to], [120.0, 120.0], [30.0, 30.0]), None);
    let after = d.view();
    let corner = before.on_screen((0.0, 0.0));
    assert!(near(after.on_screen((0.0, 0.0)), (corner.0 + 120.0, corner.1 + 80.0), 1.0), "moved with the fingers");
    assert!((after.scale() / before.scale() - 1.0).abs() < 0.01 && (after.degrees() - before.degrees()).abs() < 0.5);
}

#[test]
fn a_quick_tap_of_two_fingers_undoes_and_of_three_redoes() {
    let mut d = Desk::new();
    d.fingers(&line(6), None);
    assert!(d.can_undo(), "a finger's stroke");
    // two fingers down in one frame, up in the next
    d.fingers(&[vec![(500.0, 400.0)], vec![(600.0, 420.0)]], None);
    assert!(!d.can_undo() && d.can_redo(), "two fingers' tap undid the stroke");
    d.frame(Vec::new());
    d.fingers(&[vec![(500.0, 400.0)], vec![(600.0, 420.0)], vec![(700.0, 400.0)]], None);
    assert!(d.can_undo() && !d.can_redo(), "three fingers' tap redid it");
}

#[test]
fn one_finger_draws_with_finger_drawing_on_and_not_with_it_off() {
    let mut d = Desk::new();
    d.fingers(&line(6), None);
    assert!(d.can_undo(), "Finger Drawing on (as it starts): a stroke");
    let mut d = Desk::new();
    d.session.settings_toggle(SettingsControl::Pref { pref: Pref::FingerDrawing }, false);
    d.fingers(&line(6), None);
    assert!(!d.can_undo(), "Finger Drawing off: no stroke");
}

#[test]
fn one_finger_lays_one_stroke_not_a_second_from_the_pointer_egui_makes_of_it() {
    let mut d = Desk::new();
    d.fingers(&line(6), None);
    assert!(d.session.undo(), "a stroke to undo");
    assert!(!d.can_undo(), "only the one: the finger's pointer drew nothing more");
}

/// A touch screen's fingers may press with a pressure: the system says they are fingers, so they
/// still zoom and draw no stroke; a pen's touch, with its pressure, draws as ever.
#[cfg(windows)]
#[test]
fn a_touch_screens_fingers_with_a_pressure_still_move_the_canvas_and_a_pen_draws() {
    let mut d = Desk::new();
    crate::pen::note_fingers([901, 902]);
    let before = d.view();
    d.fingers_from(901, &pair(10, [MID, MID], [100.0, 150.0], [0.0, 0.0]), Some(0.4));
    let zoom = d.view().scale() / before.scale();
    assert!(zoom > 1.4, "the fingers zoomed: {zoom}");
    assert!(!d.can_undo(), "and drew nothing");
    // a pen the system has said nothing of: its pressure makes it a pen
    d.fingers_from(903, &line(6), Some(0.5));
    assert!(d.can_undo(), "the pen drew");
}

//! The mouse wheel moves things smoothly, as in a browser. GPUI scrolls by a
//! whole notch from one frame to the next; here a notch is spread over the
//! frames that follow. Trackpads already report small steps and pass through.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::*;

/// Three lines, the usual setting for a notch, are 100px in a browser.
const LINE: f32 = 100. / 3.;
/// After this time a third of the way is left, after three times as much 5%.
const PACE: Duration = Duration::from_millis(40);

/// How far there still is to go.
#[derive(Default)]
struct Glide {
    left: Point<f32>,
    modifiers: Modifiers,
    /// When the last step was taken, while under way.
    last: Option<Instant>,
}

impl Glide {
    /// Turning the wheel back stops at once instead of finishing the old way.
    fn push(&mut self, lines: Point<f32>) {
        let add = |left: f32, lines: f32| {
            let more = lines * LINE;
            if left * more < 0. { more } else { left + more }
        };
        self.left = point(add(self.left.x, lines.x), add(self.left.y, lines.y));
    }

    /// The way for the next `time`, in whole pixels of the display: in between,
    /// lines of text and the boxes around them would round differently.
    fn step(&mut self, time: Duration, scale: f32) -> Point<f32> {
        let share = 1. - (-time.as_secs_f32() / PACE.as_secs_f32()).exp();
        let take = |left: &mut f32| {
            let whole = *left * scale;
            let step = (whole * share).round();
            let step = if step == 0. { whole.signum() } else { step };
            if whole.abs() <= 1. {
                return std::mem::take(left);
            }
            *left -= step / scale;
            step / scale
        };
        point(take(&mut self.left.x), take(&mut self.left.y))
    }

    fn is_done(&self) -> bool {
        self.left == Point::default()
    }
}

/// Put this first in the window: it sees the wheel before anything else.
pub fn smooth_wheel(window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
    let glide = window
        .use_keyed_state("smooth-wheel", cx, |_, _| {
            Rc::new(RefCell::new(Glide::default()))
        })
        .read(cx)
        .clone();
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                let ScrollDelta::Lines(lines) = event.delta else {
                    return;
                };
                if phase != DispatchPhase::Capture || cx.reduce_motion() {
                    return;
                }
                cx.stop_propagation();
                let mut state = glide.borrow_mut();
                state.push(lines);
                state.modifiers = event.modifiers;
                if state.last.is_none() {
                    state.last = Some(Instant::now());
                    follow(glide.clone(), window);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// Takes a step in every frame until the way is done.
fn follow(glide: Rc<RefCell<Glide>>, window: &mut Window) {
    window.on_next_frame(move |window, cx| {
        let (step, modifiers, done) = {
            let mut state = glide.borrow_mut();
            let now = Instant::now();
            let time = state
                .last
                .map_or(Duration::ZERO, |last| now.duration_since(last));
            let step = state.step(time, window.scale_factor());
            let done = state.is_done();
            state.last = (!done).then_some(now);
            (step, state.modifiers, done)
        };
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: window.mouse_position(),
                delta: ScrollDelta::Pixels(step.map(px)),
                modifiers,
                ..ScrollEvent::default()
            }),
            cx,
        );
        if !done {
            follow(glide, window);
        }
    });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui_kit::point;

    use super::Glide;

    const FRAME: Duration = Duration::from_micros(6061);

    fn glide(lines: f32) -> Glide {
        let mut glide = Glide::default();
        glide.push(point(0., lines));
        glide
    }

    #[test]
    fn a_notch_ends_where_the_browser_ends_within_a_quarter_second() {
        for scale in [1., 1.25, 1.5, 2.] {
            let mut glide = glide(-3.);
            let (mut way, mut frames, mut longest) = (0., 0, 0f32);
            while !glide.is_done() {
                let step = glide.step(FRAME, scale).y;
                assert!(step < 0., "never stands still or turns back");
                longest = longest.max(-step);
                way += step;
                frames += 1;
            }
            assert!((way + 100.).abs() < 0.01, "{way}");
            assert!((15..41).contains(&frames), "{frames}");
            assert!(longest < 20., "{longest}");
        }
    }

    #[test]
    fn notches_add_up_and_a_turn_starts_over() {
        let mut glide = glide(3.);
        glide.push(point(0., 3.));
        assert!((glide.left.y - 200.).abs() < 0.01);
        glide.push(point(0., -3.));
        assert!((glide.left.y + 100.).abs() < 0.01);
    }

    #[test]
    fn a_slow_display_gets_there_as_fast() {
        let after = |frame: Duration, frames: u32| {
            let mut glide = glide(-3.);
            (0..frames).map(|_| glide.step(frame, 1.).y).sum::<f32>()
        };
        let fast = after(FRAME, 8);
        let slow = after(FRAME * 2, 4);
        assert!((fast - slow).abs() < 5., "{fast} {slow}");
    }
}

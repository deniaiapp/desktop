//! The web app's motion: menus and hints fade and slide, disclosures unfold.
//! Everything stands still when the system asks for reduced motion; gpui-kit
//! checks that for each transition here.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::ElementExt as _;
use gpui_kit::base::animation::cubic_bezier;
use gpui_kit::base::motion::{Presence, Transition, transition};
use gpui_kit::component::Icon;
use gpui_kit::component::popover::Popover;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::palette::Palette;
use crate::ui::Closer;

/// `duration-100`, of everything that floats.
const FLOAT: u64 = 100;
/// Tailwind's default, of what changes in place.
const CHANGE: u64 = 150;
/// `slide-in-from-*-2`. The web also scales to 95%; GPUI cannot scale a tree.
const TRAVEL: f32 = 8.;

/// Debug builds only: `DENI_AI_DEV_SLOW_MOTION=10` makes everything here take
/// ten times as long, to look at what happens on the way.
fn time(millis: u64) -> Duration {
    #[cfg(debug_assertions)]
    let millis = millis
        * std::env::var("DENI_AI_DEV_SLOW_MOTION")
            .ok()
            .and_then(|factor| factor.parse().ok())
            .unwrap_or(1);
    Duration::from_millis(millis)
}

/// CSS `ease`.
fn ease() -> impl Fn(f32) -> f32 {
    cubic_bezier(0.25, 0.1, 0.25, 1.)
}

/// Tailwind's `ease-in-out`, which its `transition-*` use by default.
fn ease_in_out() -> impl Fn(f32) -> f32 {
    cubic_bezier(0.4, 0., 0.2, 1.)
}

/// CSS `ease-out`.
fn ease_out() -> impl Fn(f32) -> f32 {
    cubic_bezier(0., 0., 0.58, 1.)
}

/// How far a switch between two states has come: 0 is off, 1 is on. What was
/// not on screen before starts where it belongs.
pub fn toggled(id: impl Into<ElementId>, on: bool, window: &mut Window, cx: &mut App) -> f32 {
    let policy = Transition::new(time(CHANGE)).ease(ease_in_out());
    transition(id.into(), f32::from(u8::from(on)), policy, window, cx)
}

/// The sidebar's `transition-[width] duration-200 ease-linear`.
pub fn sidebar(open: bool, window: &mut Window, cx: &mut App) -> f32 {
    let policy = Transition::new(time(200));
    transition(
        "sidebar-shown",
        f32::from(u8::from(open)),
        policy,
        window,
        cx,
    )
}

/// `animate-fade-in-up`, once, when `element` appears.
pub fn fade_in_up<E>(id: impl Into<ElementId>, element: E) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    let animation = Animation::new(time(250));
    rise(id, element, 8., animation.with_easing(ease_out()))
}

/// `animate-announcement-in`: the next announcement takes the place.
pub fn announce<E>(id: impl Into<ElementId>, element: E) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    let animation = Animation::new(time(240));
    rise(
        id,
        element,
        4.,
        animation.with_easing(cubic_bezier(0.2, 0., 0., 1.)),
    )
}

fn rise<E>(id: impl Into<ElementId>, element: E, from: f32, animation: Animation) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    element
        .relative()
        .with_animation(id, animation, move |element, shown| {
            element.top(px(from * (1. - shown))).opacity(shown)
        })
        .into_any_element()
}

/// A hint or card that appears next to what the pointer is on.
pub fn float_in(id: impl Into<ElementId>, content: impl IntoElement) -> AnyElement {
    let animation = Animation::new(time(FLOAT)).with_easing(ease());
    rise(id, div().child(content), -TRAVEL, animation)
}

/// A tooltip, which GPUI wants as a view of its own.
pub struct Hint(pub AnyView);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        float_in("hint", self.0.clone())
    }
}

type Content = Rc<dyn Fn(Closer, &mut Window, &mut App) -> AnyElement>;

type OpenChanged = Box<dyn Fn(&bool, &mut Window, &mut App)>;

/// A popover that fades and slides in, and out again. gpui-kit takes a closed
/// popover away at once, so its last picture is drawn here until it is gone.
#[derive(IntoElement)]
pub struct Floating {
    id: ElementId,
    popover: Popover,
    content: Content,
    /// Where it slides in from: the side of its trigger.
    from: Point<Pixels>,
    open: Option<bool>,
    on_open_change: Option<OpenChanged>,
    full: bool,
}

impl Floating {
    pub fn new(
        id: impl Into<ElementId>,
        anchor: Anchor,
        trigger: gpui_kit::component::button::Button,
        content: impl Fn(Closer, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        let id = id.into();
        let from = match anchor {
            Anchor::TopLeft | Anchor::TopCenter | Anchor::TopRight => point(px(0.), px(-TRAVEL)),
            Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight => {
                point(px(0.), px(TRAVEL))
            }
            Anchor::LeftCenter => point(px(-TRAVEL), px(0.)),
            Anchor::RightCenter => point(px(TRAVEL), px(0.)),
        };
        Self {
            popover: Popover::new(id.clone())
                .appearance(false)
                .anchor(anchor)
                .trigger(trigger),
            id,
            content: Rc::new(content),
            from,
            open: None,
            on_open_change: None,
            full: false,
        }
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    pub fn on_open_change(
        mut self,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Box::new(handler));
        self
    }

    /// As wide as the parent.
    pub fn w_full(mut self) -> Self {
        self.full = true;
        self
    }
}

impl RenderOnce for Floating {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // What the owner says, or else what the last click made of it.
        let own = window.use_keyed_state((self.id.clone(), "open"), cx, |_, _| false);
        let open = self.open.unwrap_or(*own.read(cx));
        let changed = self.on_open_change;
        let presence = Presence::new(self.id.clone(), open)
            .transition(Transition::new(time(FLOAT)).ease(ease()))
            .sample(window, cx);
        let place: Rc<Cell<Bounds<Pixels>>> = window
            .use_keyed_state((self.id.clone(), "place"), cx, |_, _| {
                Rc::new(Cell::new(Bounds::<Pixels>::default()))
            })
            .read(cx)
            .clone();
        let (shown, from) = (presence.progress, self.from);
        let moved = move |content: AnyElement| {
            div()
                .relative()
                .left(from.x * (1. - shown))
                .top(from.y * (1. - shown))
                .opacity(shown)
                .child(content)
        };

        let leaving =
            (!open && presence.should_render() && place.get().size.width > px(0.)).then(|| {
                let bounds = place.get();
                let closer = Closer::new(WeakEntity::new_invalid());
                deferred(
                    anchored().position(bounds.origin).child(
                        div()
                            .id("leaving")
                            .w(bounds.size.width)
                            .h(bounds.size.height)
                            .child(moved((self.content)(closer, window, cx)))
                            // Nothing in it can be clicked any more.
                            .child(div().absolute().inset_0().occlude()),
                    ),
                )
                .with_priority(1)
            });

        let content = self.content;
        let popover = self
            .popover
            .open(open)
            .on_open_change(move |open, window, cx| {
                own.update(cx, |own, cx| {
                    *own = *open;
                    cx.notify();
                });
                if let Some(changed) = &changed {
                    changed(open, window, cx);
                }
            })
            .when(self.full, |this| this.w_full())
            .content(move |_, window, cx| {
                let closer = Closer::new(cx.entity().downgrade());
                let place = place.clone();
                div()
                    .child(moved(content(closer, window, cx)))
                    .on_prepaint(move |bounds, _, _| place.set(bounds))
            });
        div()
            .when(self.full, |this| this.w_full())
            .child(popover)
            .children(leaving)
    }
}

/// A chevron that turns by `turn` of a circle while its section is open.
#[derive(IntoElement)]
pub struct Chevron {
    id: ElementId,
    open: bool,
    icon: Icon,
    turn: f32,
}

impl Chevron {
    /// Points down, and up when open.
    pub fn down(id: impl Into<ElementId>, open: bool) -> Self {
        Self::new(id, open, Icon::new(Lucide::ChevronDown).size_4(), 0.5)
    }

    pub fn new(id: impl Into<ElementId>, open: bool, icon: Icon, turn: f32) -> Self {
        Self {
            id: id.into(),
            open,
            icon,
            turn,
        }
    }

    pub fn text_color(mut self, color: Hsla) -> Self {
        self.icon = self.icon.text_color(color);
        self
    }
}

impl RenderOnce for Chevron {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let turned = toggled(self.id, self.open, window, cx);
        self.icon.rotate(percentage(self.turn * turned))
    }
}

/// What a disclosure shows: it slides in when the section opens. Keep it in
/// the tree while closed, or it cannot tell opening from being drawn again.
#[derive(IntoElement)]
pub struct Unfold {
    id: ElementId,
    content: Option<AnyElement>,
}

impl Unfold {
    pub fn new(id: impl Into<ElementId>, content: Option<AnyElement>) -> Self {
        Self {
            id: id.into(),
            content,
        }
    }
}

impl RenderOnce for Unfold {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shown = toggled(self.id, self.content.is_some(), window, cx);
        div().w_full().children(self.content.map(|content| {
            div()
                .relative()
                .top(px(-TRAVEL * (1. - shown)))
                .opacity(shown)
                .child(content)
        }))
    }
}

/// The track and thumb of a switch.
#[derive(IntoElement)]
pub struct SwitchFace {
    pub checked: bool,
    pub palette: Palette,
}

impl RenderOnce for SwitchFace {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let on = toggled("switched", self.checked, window, cx);
        let (off_thumb, on_thumb) = if p.is_dark() {
            (p.foreground, p.primary_foreground)
        } else {
            (p.background, p.background)
        };
        div()
            .size_full()
            .relative()
            .rounded_full()
            .bg(p.input.opacity(0.9 * (1. - on)))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_full()
                    .bg(p.primary.opacity(on)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(2.))
                    .left(px(2. + 16. * on))
                    .w(px(24.))
                    .h(px(16.))
                    .rounded_full()
                    .bg(off_thumb.blend(on_thumb.opacity(on)))
                    .shadow(p.shadow_sm()),
            )
    }
}

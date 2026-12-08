//! Menus that open from a trigger, styled like the web's popovers (menu
//! radius 12px, popover background, border, `shadow-md`). Drawn with
//! `anchored` + `deferred` so they float above the sheet, with a transparent
//! full-window layer underneath that closes them on any outside click.

use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::aizome::Palette;

/// Radius of menus and popovers (`rounded-menu`).
const MENU_RADIUS: Pixels = px(12.);

/// The floating layer: `panel` anchored by its bottom-left corner to where
/// this element is laid out (so it opens upward from a trigger below it),
/// and a click-catcher that calls `on_dismiss`.
pub fn popup(
    window: &Window,
    panel: impl IntoElement,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let viewport = window.viewport_size();
    div()
        .child(
            deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id("popup-dismiss")
                        .w(viewport.width)
                        .h(viewport.height)
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            on_dismiss(window, cx);
                        }),
                ),
            )
            .with_priority(1),
        )
        .child(
            deferred(
                anchored()
                    .anchor(Anchor::BottomLeft)
                    .snap_to_window_with_margin(px(8.))
                    .child(div().pb_1().child(panel)),
            )
            .with_priority(2),
        )
}

/// The panel chrome: popover background, border, menu radius, shadow.
pub fn panel(p: Palette, width: f32) -> Stateful<Div> {
    v_flex()
        .id("popup-panel")
        .w(px(width))
        .p_1()
        .rounded(MENU_RADIUS)
        .border_1()
        .border_color(p.border)
        .bg(if p.is_dark() {
            p.card
        } else {
            gpui_kit::white()
        })
        .shadow(p.shadow_md())
        // Clicks inside the panel must not reach the dismiss layer.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// A small muted heading inside a panel.
pub fn heading(label: impl Into<SharedString>, p: Palette) -> impl IntoElement {
    div()
        .px_2()
        .pt_2()
        .pb_1()
        .text_xs()
        .line_height(px(16.))
        .font_medium()
        .text_color(p.muted_foreground)
        .child(label.into())
}

/// One selectable row: label, optional trailing detail, a check when selected.
pub fn item(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    detail: Option<SharedString>,
    selected: bool,
    p: Palette,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .h_8()
        .px_2()
        .gap_2()
        .rounded(px(8.))
        .text_sm()
        .line_height(px(20.))
        .text_color(p.foreground)
        .cursor_pointer()
        .hover(|style| style.bg(p.accent))
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
        .children(detail.map(|detail| {
            div()
                .flex_shrink_0()
                .text_xs()
                .line_height(px(16.))
                .text_color(p.muted_foreground)
                .child(detail)
        }))
        .child(div().size_4().flex_shrink_0().when(selected, |this| {
            this.child(
                Icon::new(gpui_kit::assets::IconName::Check)
                    .size_4()
                    .text_color(p.primary),
            )
        }))
}

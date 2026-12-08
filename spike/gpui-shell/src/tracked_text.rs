//! A single line of text with letter spacing, which GPUI's text styles do not
//! offer. The line is shaped once with the inherited text style, then every
//! glyph is painted shifted by `tracking × font size × glyph index`, like CSS
//! `letter-spacing` (which also adds the space after the last glyph; it is
//! left out here so the box hugs the ink).
//!
//! Used for the home greeting (`tracking-[-0.035em]` on the web). Body text
//! keeps GPUI's text elements: the web's `-0.006em` there is under 0.1px.

use gpui_kit::*;

pub struct TrackedText {
    id: ElementId,
    text: SharedString,
    /// Letter spacing in em, e.g. `-0.035`.
    tracking: f32,
}

impl TrackedText {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>, tracking: f32) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            tracking,
        }
    }
}

pub struct TrackedLayout {
    line: ShapedLine,
    spacing: Pixels,
    line_height: Pixels,
    color: Hsla,
}

impl IntoElement for TrackedText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TrackedText {
    type RequestLayoutState = TrackedLayout;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = window.text_style();
        let rem = window.rem_size();
        let font_size = style.font_size.to_pixels(rem);
        let line_height = style.line_height_in_pixels(rem);
        let run = style.to_run(self.text.len());
        let line = window
            .text_system()
            .shape_line(self.text.clone(), font_size, &[run], None);
        let spacing = font_size * self.tracking;
        let glyphs: usize = line.runs.iter().map(|run| run.glyphs.len()).sum();
        let width = line.width + spacing * glyphs.saturating_sub(1) as f32;

        let mut layout_style = Style::default();
        layout_style.size.width = width.into();
        layout_style.size.height = line_height.into();
        let layout_id = window.request_layout(layout_style, [], _cx);
        (
            layout_id,
            TrackedLayout {
                line,
                spacing,
                line_height,
                color: style.color,
            },
        )
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let line = &layout.line;
        // Center the line box vertically like CSS: half-leading above the ascent.
        let baseline = bounds.origin.y
            + (layout.line_height - (line.ascent + line.descent)) / 2.
            + line.ascent;
        let mut index = 0usize;
        for run in &line.runs {
            for glyph in &run.glyphs {
                let origin = point(
                    bounds.origin.x + glyph.position.x + layout.spacing * index as f32,
                    baseline + glyph.position.y,
                );
                let painted = if glyph.is_emoji {
                    window.paint_emoji(origin, run.font_id, glyph.id, line.font_size)
                } else {
                    window.paint_glyph(origin, run.font_id, glyph.id, line.font_size, layout.color)
                };
                if let Err(error) = painted {
                    eprintln!("[spike] failed to paint a glyph: {error:#}");
                }
                index += 1;
            }
        }
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(Role::Heading)
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        node.set_label(self.text.to_string());
    }
}

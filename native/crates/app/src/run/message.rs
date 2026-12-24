//! One message of a conversation in Run (`run-message.tsx`): bubbles,
//! approvals and failed steps.

use std::time::Duration;

use deni_api::run::{self as api, Mark};
use deni_api::types::ChatMessage;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::SelectableText;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, text::TextViewState, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::rich;
use crate::run::avatar::{self, avatar};
use crate::ui::{self, ButtonExt as _, Kind, Scale, Tone, Type as _};

/// The user answered an approval.
pub struct Respond {
    pub approval: String,
    pub approved: bool,
}

/// Who wrote a message of a group.
#[derive(Clone, Debug, PartialEq)]
pub struct Writer {
    pub name: String,
    pub icon: Option<String>,
    pub accent: String,
}

struct Bubble {
    text: String,
    body: Entity<TextViewState>,
    /// Taller than a line: it gets more room around the text.
    tall: bool,
}

enum Block {
    /// An index into the bubbles.
    Bubble(usize),
    Approval(Approval),
    Takeover {
        failed: bool,
        detail: SharedString,
    },
    Failed(SharedString),
}

struct Approval {
    id: String,
    title: SharedString,
    detail: Option<String>,
    body: Option<String>,
    requested: bool,
    approved: Option<bool>,
    error: Option<String>,
}

pub struct RunMessage {
    pub message: ChatMessage,
    writer: Option<Writer>,
    streaming: bool,
    /// Approvals cannot be answered now.
    disabled: bool,
    bubbles: Vec<Bubble>,
    blocks: Vec<Block>,
    _bodies: Vec<Subscription>,
}

impl EventEmitter<Respond> for RunMessage {}

impl RunMessage {
    pub fn new(
        message: ChatMessage,
        writer: Option<Writer>,
        streaming: bool,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            message,
            writer,
            streaming,
            disabled,
            bubbles: Vec::new(),
            blocks: Vec::new(),
            _bodies: Vec::new(),
        };
        view.read(cx);
        view
    }

    pub fn set(
        &mut self,
        message: &ChatMessage,
        writer: Option<Writer>,
        streaming: bool,
        disabled: bool,
        cx: &mut Context<Self>,
    ) {
        let same_message = &self.message == message;
        if same_message
            && self.writer == writer
            && (self.streaming, self.disabled) == (streaming, disabled)
        {
            return;
        }
        self.writer = writer;
        self.streaming = streaming;
        self.disabled = disabled;
        if !same_message {
            self.message = message.clone();
            self.read(cx);
        }
        cx.notify();
    }

    /// Reads the blocks out of the message, keeping the bubbles there are.
    fn read(&mut self, cx: &mut Context<Self>) {
        self.blocks.clear();
        let mut used = 0;
        for part in std::mem::take(&mut self.message.parts) {
            let kind = part.get("type").and_then(Value::as_str).unwrap_or_default();
            if kind == "text" {
                let text = part.get("text").and_then(Value::as_str).unwrap_or_default();
                for text in api::bubbles(&self.message, text) {
                    self.put_bubble(used, text, cx);
                    self.blocks.push(Block::Bubble(used));
                    used += 1;
                }
            } else if let Some(name) = tool_name(kind, &part) {
                self.blocks.extend(tool_block(name, &part));
            }
            self.message.parts.push(part);
        }
        self.bubbles.truncate(used);
        self._bodies.truncate(used);
    }

    fn put_bubble(&mut self, index: usize, text: String, cx: &mut Context<Self>) {
        if let Some(bubble) = self.bubbles.get_mut(index) {
            if bubble.text != text {
                bubble.body.update(cx, |body, cx| body.set_text(&text, cx));
                bubble.text = text;
            }
            return;
        }
        let body = cx.new(|cx| TextViewState::markdown(&text, cx));
        // Markdown parses in the background, so the row grows after it.
        self._bodies.push(cx.observe(&body, |_, _, cx| cx.notify()));
        self.bubbles.push(Bubble {
            text,
            body,
            tall: false,
        });
    }

    fn render_bubble(
        &self,
        index: usize,
        user: bool,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let bubble = &self.bubbles[index];
        let weak = cx.weak_entity();
        let measured = div()
            .on_children_prepainted(move |bounds, _, cx| {
                let tall = bounds
                    .first()
                    .is_some_and(|bounds| bounds.size.height > px(30.));
                _ = weak.update(cx, |this, cx| {
                    if let Some(bubble) = this.bubbles.get_mut(index)
                        && bubble.tall != tall
                    {
                        bubble.tall = tall;
                        cx.notify();
                    }
                });
            })
            .child(if user {
                SelectableText::new(ui::id(&self.message.id, index), bubble.text.clone())
                    .into_any_element()
            } else {
                rich::text(&bubble.body, cx).into_any_element()
            });
        div()
            .max_w_full()
            .min_w_0()
            .text_14()
            .text_color(p.foreground)
            .map(|this| {
                if user {
                    this.rounded(px(24.)).bg(p.foreground.opacity(0.2))
                } else {
                    this.rounded(px(16.)).bg(p.muted)
                }
            })
            .map(|this| {
                if bubble.tall {
                    this.px(px(18.)).py(px(14.))
                } else {
                    this.px(px(14.)).py(px(10.))
                }
            })
            .child(measured)
            .into_any_element()
    }

    fn render_approval(&self, approval: &Approval, p: Palette, cx: &Context<Self>) -> AnyElement {
        let answer = |id: &str, kind: Kind, label: SharedString, approved: bool| {
            let key = approval.id.clone();
            ui::button(ui::id(id, &key), kind, Scale::Xs, None, label, cx)
                .off(self.disabled)
                .on_click(cx.listener(move |this, _, _, cx| {
                    // Once: the answer changes the message.
                    this.disabled = true;
                    cx.emit(Respond {
                        approval: key.clone(),
                        approved,
                    });
                    cx.notify();
                }))
        };
        let amber = component::oklch(0.769, 0.188, 70.08);
        v_flex()
            .w_full()
            .gap_2()
            .px_4()
            .py_3()
            .rounded(p.r_2xl())
            .border_1()
            .map(|this| {
                if approval.requested {
                    this.border_color(amber.opacity(0.4))
                        .bg(amber.opacity(0.05))
                } else {
                    this.border_color(p.border).bg(p.card)
                }
            })
            .text_14()
            .child(approval.title.clone())
            .children(approval.detail.clone().map(|detail| {
                div()
                    .font_family(crate::fonts::MONO)
                    .text_12()
                    .text_color(p.muted_foreground)
                    .child(detail)
            }))
            .children(approval.body.clone().map(|body| {
                div()
                    .id(ui::id("approval-body", &approval.id))
                    .max_h(px(160.))
                    .overflow_y_scroll()
                    .rounded(p.r_lg())
                    .bg(p.foreground.opacity(0.05))
                    .p_2()
                    .font_family(crate::fonts::MONO)
                    .text_12()
                    .child(body)
            }))
            .map(|this| {
                let outcome = |icon: Lucide, label: SharedString| {
                    h_flex()
                        .justify_end()
                        .gap_1p5()
                        .text_12()
                        .text_color(p.muted_foreground)
                        .child(Icon::new(icon).size_3p5())
                        .child(label)
                };
                match (approval.requested, approval.approved) {
                    (true, _) => this.child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(answer("approve", Kind::Primary, tr("Approve"), true))
                            .child(answer("deny", Kind::Outline, tr("Deny"), false)),
                    ),
                    (_, Some(true)) => this.child(outcome(Lucide::Check, tr("Approved"))),
                    (_, Some(false)) => this.child(outcome(Lucide::X, tr("Declined"))),
                    _ => this,
                }
            })
            .children(
                approval
                    .error
                    .clone()
                    .map(|error| div().text_12().text_color(p.destructive).child(error)),
            )
            .into_any_element()
    }
}

impl Render for RunMessage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        match api::mark(&self.message) {
            Some(Mark::Reset) => {
                return divider(tr("New conversation · earlier messages are not sent"), p);
            }
            Some(Mark::Compacted) => {
                return divider(tr("Earlier messages were summarized to save tokens"), p);
            }
            None => {}
        }
        if self.message.role == "system" {
            return div().into_any_element();
        }
        let user = self.message.role == "user";
        let files = api::file_names(&self.message);
        let worked = api::worked_ms(&self.message)
            .filter(|_| !user && !self.streaming && self.has_tools())
            .map(worked_label);
        let body = v_flex()
            .gap_1()
            .min_w_0()
            .max_w(px(640.))
            .map(|this| {
                if user {
                    this.items_end()
                } else {
                    this.w(relative(0.92)).items_start()
                }
            })
            .when(!files.is_empty(), |this| {
                this.child(
                    h_flex()
                        .flex_wrap()
                        .gap_1p5()
                        .when(user, |this| this.justify_end())
                        .children(files.into_iter().map(|name| file_chip(name, p))),
                )
            })
            .children(self.blocks.iter().map(|block| {
                match block {
                    Block::Bubble(index) => self.render_bubble(*index, user, p, cx),
                    Block::Approval(approval) => self.render_approval(approval, p, cx),
                    Block::Takeover { failed, detail } => div()
                        .w_full()
                        .child(ui::alert_with(
                            if *failed { Tone::Failed } else { Tone::Plain },
                            Some(Lucide::CircleAlert),
                            if *failed {
                                tr("Couldn't request your help")
                            } else {
                                tr("Requested your help")
                            },
                            detail.clone(),
                            p,
                        ))
                        .into_any_element(),
                    Block::Failed(label) => h_flex()
                        .items_start()
                        .gap_2()
                        .px_1()
                        .py_0p5()
                        .text_12()
                        .text_color(p.muted_foreground)
                        .child(Icon::new(Lucide::CircleAlert).size_3p5().mt(px(1.)))
                        .child(label.clone())
                        .into_any_element(),
                }
            }))
            .children(worked.map(|label| {
                div()
                    .px_1()
                    .text_12()
                    .text_color(p.muted_foreground)
                    .child(label)
            }));
        let author = self.writer.as_ref().filter(|_| !user).map(|writer| {
            h_flex()
                .mb_1()
                .gap_2()
                .child(avatar(
                    &writer.name,
                    writer.icon.as_deref(),
                    Some(&writer.accent),
                    avatar::Size::Small,
                    p,
                ))
                .child(
                    div()
                        .text_12()
                        .font_semibold()
                        .text_color(p.muted_foreground)
                        .child(writer.name.clone()),
                )
        });
        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .when(user, |this| this.items_end().pl(relative(0.1)))
            .children(author)
            .child(body)
            .into_any_element()
    }
}

impl RunMessage {
    fn has_tools(&self) -> bool {
        self.message.parts.iter().any(|part| {
            let kind = part.get("type").and_then(Value::as_str).unwrap_or_default();
            tool_name(kind, part).is_some()
        })
    }
}

fn file_chip(name: String, p: Palette) -> impl IntoElement {
    let name: SharedString = if name.is_empty() {
        tr("Attachment")
    } else {
        name.into()
    };
    h_flex()
        .max_w(px(240.))
        .gap_1p5()
        .px_2()
        .py_1()
        .rounded(p.r_lg())
        .border_1()
        .border_color(p.border)
        .text_12()
        .text_color(p.muted_foreground)
        .child(Icon::new(Lucide::Paperclip).size_3().flex_shrink_0())
        .child(div().truncate().child(name))
}

fn divider(text: SharedString, p: Palette) -> AnyElement {
    let line = || div().h(px(1.)).flex_1().bg(p.border);
    h_flex()
        .w_full()
        .gap_3()
        .text_12()
        .text_color(p.muted_foreground)
        .child(line())
        .child(text)
        .child(line())
        .into_any_element()
}

fn worked_label(ms: f64) -> SharedString {
    let seconds = (ms / 1000.).round().max(1.);
    let count = |value: f64| format!("{value:.0}");
    if seconds < 60. {
        return trf("Worked for {count}s", &[("count", &count(seconds))]);
    }
    let minutes = (seconds / 60.).round();
    if minutes < 60. {
        return trf("Worked for {count}m", &[("count", &count(minutes))]);
    }
    trf(
        "Worked for {count}h",
        &[("count", &count((minutes / 60.).round()))],
    )
}

// ---- Tools ---------------------------------------------------------------------------

fn tool_name<'a>(kind: &'a str, part: &'a Value) -> Option<&'a str> {
    match kind.strip_prefix("tool-") {
        Some(name) => Some(name),
        None if kind == "dynamic-tool" => part.get("toolName")?.as_str(),
        None => None,
    }
}

fn input<'a>(part: &'a Value, key: &str) -> Option<&'a str> {
    part.get("input")?.get(key)?.as_str()
}

/// `value` on one line, cut to `max` characters.
fn snippet(value: Option<&str>, max: usize) -> Option<String> {
    let text = value?.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return None;
    }
    Some(if text.chars().count() > max {
        let cut: String = text.chars().take(max - 1).collect();
        format!("{cut}…")
    } else {
        text
    })
}

/// What a tool is doing, and what to say when it failed.
fn labels(name: &str) -> (SharedString, SharedString) {
    if name.to_lowercase().contains("browser") {
        return (tr("Using the browser"), tr("Couldn't use the browser"));
    }
    match name {
        "workspace" => (tr("Updating files"), tr("Couldn't update files")),
        "runCommand" => (tr("Running a command"), tr("Couldn't run a command")),
        "stopSandbox" => (
            tr("Stopping the computer"),
            tr("Couldn't stop the computer"),
        ),
        "webSearch" => (tr("Searching the web"), tr("Couldn't search the web")),
        "remember" => (tr("Saving a memory"), tr("Couldn't save a memory")),
        "saveSkill" => (tr("Saving a skill"), tr("Couldn't save a skill")),
        "scheduleRoutine" => (
            tr("Scheduling a routine"),
            tr("Couldn't schedule a routine"),
        ),
        "pauseRoutine" => (tr("Updating a routine"), tr("Couldn't update a routine")),
        "builtInPlugin" => (
            tr("Using a connected service"),
            tr("Couldn't use a connected service"),
        ),
        "mcp" => (
            tr("Using a connected app"),
            tr("Couldn't use a connected app"),
        ),
        "messageBot" => (tr("Asking a teammate"), tr("Couldn't ask a teammate")),
        "requestTakeover" => (
            tr("Waiting for your help"),
            tr("Couldn't request your help"),
        ),
        _ => {
            let tool = humanize(name);
            (
                trf("Working on {tool}", &[("tool", &tool)]),
                trf("Couldn't finish {tool}", &[("tool", &tool)]),
            )
        }
    }
}

/// `readEmail_now` → `read email now`.
fn humanize(name: &str) -> String {
    let mut text = String::new();
    let mut lower = false;
    for c in name.chars() {
        if lower && c.is_ascii_uppercase() {
            text.push(' ');
        }
        lower = c.is_ascii_lowercase();
        text.push(if matches!(c, '-' | '_') { ' ' } else { c });
    }
    text.to_lowercase()
}

/// What an approval is about: the command, the file or the service's action.
fn approval_detail(name: &str, part: &Value) -> Option<String> {
    match name {
        "runCommand" => snippet(input(part, "command"), 72),
        "workspace" => snippet(input(part, "path"), 72),
        "mcp" => snippet(input(part, "name"), 72),
        "builtInPlugin" => {
            let fields = ["kind", "action", "repo", "to", "subject", "title"]
                .iter()
                .filter_map(|key| input(part, key).filter(|value| !value.is_empty()))
                .collect::<Vec<_>>()
                .join(" · ");
            snippet(Some(&fields), 220)
        }
        _ => None,
    }
}

/// Steps that went well stay hidden: the teammate's own lines tell what it does.
fn tool_block(name: &str, part: &Value) -> Option<Block> {
    let state = part
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let error = part
        .get("errorText")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let failed = state == "output-error";
    let approval = part
        .get("approval")
        .filter(|approval| approval.get("isAutomatic") != Some(&Value::Bool(true)));
    if let Some(approval) = approval {
        let approved = approval.get("approved").and_then(Value::as_bool);
        // Still being written.
        if approved.is_none() && matches!(state, "input-streaming" | "input-available") {
            return None;
        }
        return Some(Block::Approval(Approval {
            id: approval.get("id")?.as_str()?.to_string(),
            title: labels(name).0,
            detail: approval_detail(name, part),
            body: (name == "builtInPlugin")
                .then(|| input(part, "body").map(str::to_string))
                .flatten(),
            requested: state == "approval-requested",
            approved,
            error: error.filter(|_| failed).map(str::to_string),
        }));
    }
    match name {
        "requestTakeover" => Some(Block::Takeover {
            failed,
            detail: match (failed, error, input(part, "reason")) {
                (true, Some(error), _) => error.to_string().into(),
                (true, None, _) => tr("The computer could not be handed over."),
                (false, _, reason) => {
                    let ask = tr("Take control of the computer to continue.");
                    match reason.filter(|reason| !reason.is_empty()) {
                        Some(reason) => format!("{reason} {ask}").into(),
                        None => ask,
                    }
                }
            },
        }),
        "messageBot" | "handoffStatus" => None,
        _ if failed => Some(Block::Failed(labels(name).1)),
        _ => None,
    }
}

// ---- Around the messages -------------------------------------------------------------

/// Three dots in a bubble while the teammate has not said anything yet.
pub fn typing(p: Palette) -> AnyElement {
    h_flex()
        .id("typing")
        .role(Role::Status)
        .aria_label(tr("Working"))
        .gap_1()
        .px(px(14.))
        .py_3()
        .rounded(px(16.))
        .bg(p.muted)
        .children((0..3).map(|index| {
            div()
                .size(px(6.))
                .rounded_full()
                .bg(p.foreground.opacity(0.6))
                .with_animation(
                    ("dot", index as usize),
                    Animation::new(Duration::from_secs(2)).repeat(),
                    move |dot, delta| {
                        // `animate-pulse`, each dot 150 ms after the one before.
                        let at = (delta - index as f32 * 0.075).rem_euclid(1.);
                        let pulse = (at * std::f32::consts::TAU).cos() * 0.25 + 0.75;
                        dot.opacity(pulse)
                    },
                )
        }))
        .into_any_element()
}

/// A conversation without messages: who the teammate is and how to talk to it.
pub fn introduction(name: &str, job: &str, p: Palette) -> AnyElement {
    let text = if job.is_empty() {
        tr(
            "No workflow is required. Write as if you were asking a colleague. I will research on the computer, leave artifacts in files, and ask for approval only when needed.",
        )
    } else {
        trf(
            "{job}. No workflow is required. Write as if you were asking a colleague. I will research on the computer, leave artifacts in files, and ask for approval only when needed.",
            &[("job", job)],
        )
    };
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_3()
        .p_8()
        .text_center()
        .child(
            Icon::new(Lucide::Bot)
                .size_12()
                .text_color(p.muted_foreground),
        )
        .child(
            v_flex()
                .max_w(px(448.))
                .items_center()
                .gap_1()
                .text_14()
                .child(div().medium().child(name.to_string()))
                .child(div().text_color(p.muted_foreground).child(text)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Block, humanize, snippet, tool_block, tool_name};

    #[test]
    fn only_approvals_help_and_failures_show() {
        let block = |part: Value| {
            let kind = part["type"].as_str().unwrap().to_string();
            tool_name(&kind, &part).and_then(|name| tool_block(name, &part))
        };
        assert!(block(json!({ "type": "tool-webSearch", "state": "output-available" })).is_none());
        assert!(matches!(
            block(json!({ "type": "tool-webSearch", "state": "output-error" })),
            Some(Block::Failed(_))
        ));
        let approval = json!({
            "type": "tool-runCommand", "state": "approval-requested",
            "input": { "command": "ls\n  -la" }, "approval": { "id": "a" }
        });
        let Some(Block::Approval(shown)) = block(approval.clone()) else {
            panic!("an approval");
        };
        assert_eq!(shown.detail.as_deref(), Some("ls -la"));
        assert!(shown.requested);
        let mut automatic = approval;
        automatic["approval"]["isAutomatic"] = true.into();
        assert!(block(automatic).is_none());
    }

    #[test]
    fn tool_names_read_as_words() {
        assert_eq!(humanize("readEmail_now"), "read email now");
        assert_eq!(
            snippet(Some(&"a".repeat(80)), 72).unwrap().chars().count(),
            72
        );
    }
}

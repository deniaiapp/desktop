//! The computer beside a conversation (`run-computer-panel.tsx`): the
//! teammate's screen, its files, terminal and log, and its routines.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use deni_api::run::{
    Bot, Computer, ComputerSnapshot, Routine, Schedule, Shell, WorkspaceFile, WorkspaceNode,
};
use deni_api::{Method, encode};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::run::data::run;
use crate::run::error_text;
use crate::store::{self, Route, RunRoute, navigate, request};
use crate::ui::{self, ButtonExt as _, Kind, Scale, Tone, Type as _};

/// How often the screen is read while something moves on it, and otherwise.
const LIVE: Duration = Duration::from_millis(1200);
const CALM: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Screen,
    Files,
    Terminal,
    Log,
}

/// The screen as it was last seen.
struct Shot {
    /// When the server took it.
    stamp: String,
    image: Option<Arc<Image>>,
}

/// Turns of the wheel are sent together this often.
const WHEEL_BATCH: Duration = Duration::from_millis(100);

pub struct ComputerPanel {
    computer: Computer,
    files: Vec<WorkspaceNode>,
    shells: Vec<Shell>,
    /// The teammate whose routines and screen these are.
    teammate: Option<Bot>,
    /// The task that holds the computer.
    job: Option<String>,
    busy: bool,
    /// The panel is on screen.
    active: bool,
    tab: Tab,
    /// The files or shells of the tab are on their way.
    loading: bool,
    /// The user has the computer.
    control: bool,
    controlling: bool,
    closing: bool,
    enlarged: bool,
    shot: Option<Shot>,
    /// The stamp of the screenshot being read.
    fetching: Option<String>,
    /// Where the picture of the screen is drawn.
    screen: Rc<Cell<Bounds<Pixels>>>,
    open_file: Option<WorkspaceFile>,
    opening: Option<String>,
    picked: BTreeSet<String>,
    files_busy: bool,
    focus: FocusHandle,
    /// Input goes to the computer in order.
    inputs: Option<tokio::sync::mpsc::UnboundedSender<Value>>,
    /// How far the wheel has turned since the last input was sent.
    wheel: Option<(f32, Task<()>)>,
    poll: Option<Task<()>>,
    _data: Subscription,
}

impl ComputerPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let data = run(cx);
        let computer = data
            .read(cx)
            .state
            .as_ref()
            .map(|state| state.computer.clone())
            .unwrap_or_default();
        Self {
            computer,
            files: Vec::new(),
            shells: Vec::new(),
            teammate: None,
            job: None,
            busy: false,
            active: false,
            tab: Tab::Screen,
            loading: false,
            control: false,
            controlling: false,
            closing: false,
            enlarged: false,
            shot: None,
            fetching: None,
            screen: Rc::default(),
            open_file: None,
            opening: None,
            picked: BTreeSet::new(),
            files_busy: false,
            focus: cx.focus_handle(),
            inputs: None,
            wheel: None,
            poll: None,
            _data: cx.observe(&data, |_, _, cx| cx.notify()),
        }
    }

    pub fn set_teammate(&mut self, teammate: Option<Bot>, cx: &mut Context<Self>) {
        if self.teammate != teammate {
            self.teammate = teammate;
            cx.notify();
        }
    }

    /// The task to follow, and whether a teammate works on it now.
    pub fn set_work(&mut self, job: Option<String>, busy: bool, cx: &mut Context<Self>) {
        if self.job == job && self.busy == busy {
            return;
        }
        self.job = job;
        self.busy = busy;
        self.inputs = None;
        self.watch(cx);
    }

    /// The panel comes on screen, or leaves it.
    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active != active {
            self.active = active;
            self.enlarged &= active;
            self.watch(cx);
        }
    }

    // ---- Reading ------------------------------------------------------------------------

    fn browser_live(&self) -> bool {
        self.computer.browser_live || self.computer.steel_debug_url.is_some()
    }

    fn in_control(&self) -> bool {
        self.control && self.computer.status == "takeover"
    }

    /// Reads the computer now, and again while something happens on it.
    fn watch(&mut self, cx: &mut Context<Self>) {
        self.poll = None;
        if !self.active {
            return;
        }
        self.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(read) = this.update(cx, |this, cx| {
                    let capture = this.browser_live() && this.computer.steel_debug_url.is_none();
                    this.read(capture, false, cx)
                }) else {
                    return;
                };
                read.await;
                let Ok(Some(wait)) = this.update(cx, |this, _| this.pace()) else {
                    return;
                };
                cx.background_executor().timer(wait).await;
            }
        }));
    }

    /// When to read again; not at all while nothing runs.
    fn pace(&self) -> Option<Duration> {
        let browser = self.browser_live();
        if self.busy || (browser && self.computer.steel_debug_url.is_none()) {
            Some(LIVE)
        } else if browser
            || self.computer.sandbox_live
            || matches!(self.computer.status.as_str(), "working" | "takeover")
        {
            Some(CALM)
        } else {
            None
        }
    }

    /// Reads the computer; `capture` takes a new screenshot.
    fn read(&mut self, capture: bool, files: bool, cx: &mut Context<Self>) -> Task<()> {
        let mut query = Vec::new();
        if capture {
            query.push("refresh=1".to_string());
        }
        if files {
            query.push("files=1".to_string());
        }
        if let Some(job) = &self.job {
            query.push(format!("jobId={}", encode(job)));
        }
        let path = format!("computer?{}", query.join("&"));
        let api = store::api(cx);
        let load = crate::runtime::io(
            cx,
            async move { api.run_get::<ComputerSnapshot>(&path).await },
        );
        cx.spawn(async move |this, cx| {
            let Some(Ok(snapshot)) = load.await else {
                return;
            };
            _ = this.update(cx, |this, cx| {
                this.computer = snapshot.computer;
                this.shells = snapshot.shells;
                if files {
                    this.files = snapshot.files;
                    let paths: BTreeSet<&str> = WorkspaceNode::flatten(&this.files)
                        .into_iter()
                        .map(|node| node.path.as_str())
                        .collect();
                    this.picked.retain(|path| paths.contains(path.as_str()));
                }
                this.read_screen(cx);
                cx.notify();
            });
        })
    }

    /// Fetches the screenshot when there is a newer one.
    fn read_screen(&mut self, cx: &mut Context<Self>) {
        let stamp = self
            .computer
            .screenshot_at
            .clone()
            .unwrap_or_else(|| "none".into());
        if !self.has_screen()
            || self.computer.steel_debug_url.is_some()
            || self.fetching.is_some()
            || self.shot.as_ref().is_some_and(|shot| shot.stamp == stamp)
        {
            return;
        }
        self.fetching = Some(stamp.clone());
        let mut path = format!("computer/screenshot?t={}", encode(&stamp));
        if let Some(job) = &self.job {
            path.push_str(&format!("&jobId={}", encode(job)));
        }
        let api = store::api(cx);
        let load = crate::runtime::io(cx, async move { api.run_bytes(&path).await });
        cx.spawn(async move |this, cx| {
            let bytes = load.await.and_then(Result::ok);
            _ = this.update(cx, |this, cx| {
                this.fetching = None;
                let image = bytes
                    .and_then(|bytes| Some(Arc::new(Image::from_bytes(format_of(&bytes)?, bytes))));
                let old = this.shot.take().and_then(|shot| shot.image);
                if let (Some(old), Some(_)) = (&old, &image) {
                    // Each picture is a new one; the old would stay in memory.
                    old.clone().remove_asset(cx);
                }
                this.shot = Some(Shot {
                    stamp,
                    image: image.or(old),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn has_screen(&self) -> bool {
        self.browser_live() || self.computer.steel_session_id.is_some()
    }

    fn show(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        if matches!(tab, Tab::Files | Tab::Terminal) {
            self.loading = true;
            let read = self.read(false, tab == Tab::Files, cx);
            cx.spawn(async move |this, cx| {
                read.await;
                _ = this.update(cx, |this, cx| {
                    if this.tab == tab {
                        this.loading = false;
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    // ---- Control ------------------------------------------------------------------------

    /// `body` with the task that holds the computer.
    fn for_job(&self, mut body: Value) -> Value {
        if let Some(job) = &self.job {
            body["jobId"] = job.clone().into();
        }
        body
    }

    fn toggle_control(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let take = !self.in_control();
        self.control = take;
        self.controlling = true;
        if take {
            self.focus.focus(window, cx);
        }
        cx.notify();
        let api = store::api(cx);
        let body = self.for_job(json!({ "type": if take { "takeover" } else { "release" } }));
        request(
            window,
            cx,
            async move {
                api.run_send::<Value>(Method::POST, "computer/input", &body)
                    .await
            },
            move |this, result, window, cx| {
                this.controlling = false;
                if let Err(error) = result {
                    this.control = !take;
                    ui::error(error_text(&error), window, cx);
                }
                this.watch(cx);
                cx.notify();
            },
        );
    }

    /// Sends a click, key or scroll, after the ones before it.
    fn input(&mut self, input: Value, window: &mut Window, cx: &mut Context<Self>) {
        if !self.in_control() {
            return;
        }
        let input = self.for_job(input);
        let sent = self
            .inputs
            .as_ref()
            .is_some_and(|tx| tx.send(input.clone()).is_ok());
        if sent {
            return;
        }
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        _ = tx.send(input);
        self.inputs = Some(tx);
        let api = store::api(cx);
        let mut results = crate::runtime::io_stream(move |done| async move {
            while let Some(input) = rx.recv().await {
                let click = input["type"] == "click";
                let result = api
                    .run_send::<Value>(Method::POST, "computer/input", &input)
                    .await;
                if done.unbounded_send((click, result.err())).is_err() {
                    return;
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            use futures::StreamExt as _;
            while let Some((click, error)) = results.next().await {
                let updated = this.update_in(cx, |this, window, cx| {
                    match error {
                        // Only a click that did nothing is worth a message.
                        Some(error) if click => ui::error(error_text(&error), window, cx),
                        _ => {}
                    }
                    this.read(false, false, cx).detach();
                });
                if updated.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn on_screen_click(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.in_control() {
            self.enlarge(window, cx);
            return;
        }
        self.focus.focus(window, cx);
        let bounds = self.screen.get();
        if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
            return;
        }
        let x = (at.x - bounds.left()) / bounds.size.width;
        let y = (at.y - bounds.top()) / bounds.size.height;
        if (0. ..=1.).contains(&x) && (0. ..=1.).contains(&y) {
            self.input(json!({ "type": "click", "x": x, "y": y }), window, cx);
        }
    }

    fn on_wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_control() {
            // Browsers count down as positive.
            let dy = -f32::from(event.delta.pixel_delta(px(20.)).y);
            cx.stop_propagation();
            // The wheel comes in small steps, each input is a request.
            if let Some((wheel, _)) = &mut self.wheel {
                *wheel += dy;
                return;
            }
            let send = cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(WHEEL_BATCH).await;
                _ = this.update_in(cx, |this, window, cx| {
                    if let Some((dy, task)) = this.wheel.take() {
                        task.detach();
                        this.input(json!({ "type": "scroll", "dy": dy }), window, cx);
                    }
                });
            });
            self.wheel = Some((dy, send));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if self.enlarged && keystroke.key == "escape" {
            self.enlarged = false;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if !self.in_control() {
            return;
        }
        cx.stop_propagation();
        if keystroke.modifiers.secondary(cx) && keystroke.key == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                self.input(json!({ "type": "type", "text": text }), window, cx);
            }
            return;
        }
        if let Some(input) = key_input(keystroke) {
            self.input(input, window, cx);
        }
    }

    fn enlarge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.enlarged = true;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn close_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.closing = true;
        cx.notify();
        let api = store::api(cx);
        let body = self.for_job(json!({ "action": "release" }));
        request(
            window,
            cx,
            async move { api.run_send::<Value>(Method::POST, "computer", &body).await },
            |this, result, window, cx| {
                this.closing = false;
                match result {
                    Ok(_) => {
                        this.control = false;
                        this.enlarged = false;
                        this.shot = None;
                        this.read(false, true, cx).detach();
                    }
                    Err(error) => ui::error(error_text(&error), window, cx),
                }
                cx.notify();
            },
        );
    }

    // ---- Files --------------------------------------------------------------------------

    fn open(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.opening = Some(path.clone());
        cx.notify();
        let api = store::api(cx);
        let path = format!("computer/files?mode=read&path={}", encode(&path));
        request(
            window,
            cx,
            async move { api.run_get::<WorkspaceFile>(&path).await },
            |this, result, window, cx| {
                this.opening = None;
                match result {
                    Ok(file) => this.open_file = Some(file),
                    Err(error) => ui::error(error_text(&error), window, cx),
                }
                cx.notify();
            },
        );
    }

    /// Saves one file as it is, or several (none means all) as a zip.
    fn download(&self, paths: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let api = store::api(cx);
        let nodes = WorkspaceNode::flatten(&self.files);
        if let [path] = &paths[..]
            && !nodes.iter().any(|node| &node.path == path && node.is_dir())
        {
            let name = file_label(path).to_string();
            let path = format!("computer/files?mode=download&path={}", encode(path));
            crate::export::download(&name, async move { api.run_bytes(&path).await }, window, cx);
            return;
        }
        let name = match &paths[..] {
            [path] => format!("{}.zip", file_label(path)),
            _ => "workspace.zip".into(),
        };
        let body = json!({ "action": "zip", "paths": paths });
        crate::export::download(
            &name,
            async move { api.run_post_bytes("computer/files", &body).await },
            window,
            cx,
        );
    }

    /// Deletes `paths` after asking; none means everything.
    fn ask_delete(&self, paths: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let count = paths.len();
        let text = match count {
            0 => tr("Delete every file in this workspace? This cannot be undone."),
            1 => tr("Delete 1 item? This cannot be undone."),
            _ => trf(
                "Delete {count} items? This cannot be undone.",
                &[("count", &count.to_string())],
            ),
        };
        let weak = cx.weak_entity();
        ui::confirm(
            tr("Delete files"),
            text,
            tr("Delete"),
            move |window, cx| {
                _ = weak.update(cx, |this, cx| this.delete(paths.clone(), window, cx));
            },
            window,
            cx,
        );
    }

    fn delete(&mut self, paths: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.files_busy = true;
        cx.notify();
        let api = store::api(cx);
        let body = if paths.is_empty() {
            json!({ "all": true })
        } else {
            json!({ "paths": paths })
        };
        request(
            window,
            cx,
            async move {
                api.run_send::<Value>(Method::DELETE, "computer/files", &body)
                    .await
            },
            move |this, result, window, cx| {
                this.files_busy = false;
                match result {
                    Ok(_) => {
                        let gone = |path: &str| {
                            paths.is_empty()
                                || paths.iter().any(|deleted| {
                                    path.strip_prefix(deleted.as_str()).is_some_and(|rest| {
                                        rest.is_empty() || rest.starts_with('/')
                                    })
                                })
                        };
                        if this.open_file.as_ref().is_some_and(|file| gone(&file.path)) {
                            this.open_file = None;
                        }
                        this.picked.clear();
                        this.read(false, true, cx).detach();
                    }
                    Err(error) => ui::error(error_text(&error), window, cx),
                }
                cx.notify();
            },
        );
    }

    // ---- Rendering ----------------------------------------------------------------------

    fn render_status(&self, p: Palette) -> impl IntoElement {
        let (label, dot) = match self.computer.status.as_str() {
            "working" => (tr("Working"), p.amber()),
            "takeover" => (tr("Your help is needed"), p.amber()),
            "error" => (tr("Error"), p.destructive),
            _ => (tr("Idle"), p.muted_foreground.opacity(0.5)),
        };
        h_flex()
            .h_5()
            .px_2()
            .gap_1p5()
            .rounded(p.r_badge())
            .border_1()
            .border_color(p.border)
            .text_12()
            .medium()
            .child(div().size(px(6.)).rounded_full().bg(dot))
            .child(label)
    }

    fn render_tabs(&self, p: Palette, cx: &Context<Self>) -> impl IntoElement {
        let tab = |id: &'static str, tab: Tab, label: SharedString| {
            let picked = self.tab == tab;
            h_flex()
                .id(id)
                .role(Role::Tab)
                .aria_label(label.clone())
                .aria_selected(picked)
                .tab_stop(true)
                .flex_1()
                .h(px(27.))
                .justify_center()
                .gap_2()
                .px_1p5()
                .rounded_full()
                .whitespace_nowrap()
                .text_14()
                .medium()
                .map(|this| {
                    if picked {
                        this.bg(if p.is_dark() {
                            p.input.opacity(0.3)
                        } else {
                            p.background
                        })
                        .text_color(p.foreground)
                    } else {
                        this.text_color(p.foreground.opacity(0.6))
                            .hover(|style| style.text_color(p.foreground))
                    }
                })
                .focus_visible(|style| style.shadow(ui::focus_ring(p)))
                .when(picked && self.loading, |this| this.child(ui::spinner(14.)))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.show(tab, cx)))
        };
        h_flex()
            .id("computer-tabs")
            .role(Role::TabList)
            .w_full()
            .h_9()
            .p_1()
            .rounded_full()
            .bg(p.muted)
            .child(tab("tab-screen", Tab::Screen, tr("Screen")))
            .child(tab("tab-files", Tab::Files, tr("Files")))
            .child(tab("tab-terminal", Tab::Terminal, tr("Terminal")))
            .child(tab("tab-log", Tab::Log, tr("Log")))
    }

    fn screen_name(&self) -> SharedString {
        match &self.teammate {
            Some(bot) => trf("{name}'s screen", &[("name", &bot.name)]),
            None => tr("Computer screen"),
        }
    }

    fn render_error(&self, p: Palette) -> Option<Div> {
        let error = self
            .computer
            .last_error
            .clone()
            .filter(|text| !text.is_empty())?;
        Some(ui::alert_with(
            Tone::Failed,
            None,
            tr("Computer error"),
            error,
            p,
        ))
    }

    fn render_screen(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let data = run(cx).read(cx);
        let capabilities = data.state.as_ref().and_then(|state| state.capabilities);
        if capabilities.is_some_and(|has| !has.browser && !has.sandbox) {
            return div()
                .p_4()
                .child(ui::alert_with(
                    Tone::Plain,
                    Some(Lucide::MonitorOff),
                    tr("The computer is not available"),
                    div().text_color(p.muted_foreground).child(tr(
                        "No browser or sandbox provider is configured for Run on this server, so teammates work without a computer.",
                    )),
                    p,
                ))
                .into_any_element();
        }
        if !self.has_screen() {
            return v_flex()
                .gap_3()
                .p_4()
                .text_12()
                .text_center()
                .text_color(p.muted_foreground)
                .child(
                    v_flex()
                        .w_full()
                        .aspect_ratio(16. / 9.)
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .px_5()
                        .rounded(p.r_lg())
                        .border_1()
                        .border_color(p.border)
                        .bg(p.muted.opacity(0.4))
                        .child(Icon::new(Lucide::Terminal).size_6())
                        .child(tr("No browser open")),
                )
                .child(self.screen_name())
                .child(
                    div()
                        .px_2()
                        .line_height(px(19.5))
                        .text_color(p.muted_foreground.opacity(0.8))
                        .child(tr(
                            "The screen appears here when your teammate opens the browser.",
                        )),
                )
                .children(self.render_error(p))
                .into_any_element();
        }
        let live = self.computer.steel_debug_url.clone();
        let control = self.in_control();
        let url = self
            .computer
            .url
            .clone()
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| "about:blank".into());
        let first = match &live {
            // A web page: the browser shows it.
            Some(url) => {
                let url = url.clone();
                ui::button("expand", Kind::Outline, Scale::Xs, None, tr("Expand"), cx)
                    .on_click(move |_, _, cx| cx.open_url(&url))
            }
            None => ui::button(
                "control",
                if control {
                    Kind::Primary
                } else {
                    Kind::Outline
                },
                Scale::Xs,
                None,
                if control {
                    tr("In control")
                } else {
                    tr("Take control")
                },
                cx,
            )
            .off(self.controlling)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_control(window, cx))),
        };
        v_flex()
            .gap_4()
            .p_3()
            .child(
                h_flex()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(div().text_14().font_semibold().child(tr("Screen")))
                            .child(
                                div()
                                    .truncate()
                                    .font_family(crate::fonts::MONO)
                                    .text_12()
                                    .text_color(p.muted_foreground)
                                    .child(url),
                            ),
                    )
                    .child(
                        h_flex().flex_shrink_0().gap_1().child(first).child(
                            ui::button("close", Kind::Outline, Scale::Xs, None, tr("Close"), cx)
                                .text_color(p.destructive)
                                .off(self.closing)
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.close_browser(window, cx)
                                    }),
                                ),
                        ),
                    ),
            )
            .child(match live {
                Some(url) => v_flex()
                    .id("live")
                    .w_full()
                    .aspect_ratio(8. / 5.)
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .rounded(p.r_lg())
                    .border_1()
                    .border_color(p.border)
                    .bg(p.muted)
                    .child(
                        Icon::new(Lucide::Globe)
                            .size_6()
                            .text_color(p.muted_foreground),
                    )
                    .child(
                        ui::button(
                            "open-live",
                            Kind::Outline,
                            Scale::Xs,
                            Some(Lucide::ExternalLink),
                            tr("Open in browser"),
                            cx,
                        )
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                    .into_any_element(),
                None => self.render_shot(control, p, cx),
            })
            .child(
                v_flex()
                    .child(div().text_14().font_semibold().child(self.screen_name()))
                    .child(div().text_12().text_color(p.muted_foreground).child(
                        if self.computer.steel_debug_url.is_some() {
                            tr("The live browser opens in your browser, where you can click, type, and scroll.")
                        } else if control {
                            tr("Click the screen, type, paste, or scroll to control the browser directly.")
                        } else {
                            tr("The bot's clicks and input appear here. Click the preview to enlarge it.")
                        },
                    )),
            )
            .children(self.render_error(p))
            .into_any_element()
    }

    fn render_shot(&self, control: bool, p: Palette, cx: &Context<Self>) -> AnyElement {
        let image = self.shot.as_ref().and_then(|shot| shot.image.clone());
        let label = if control {
            tr("Control computer screen")
        } else {
            tr("Enlarge computer screen")
        };
        div()
            .relative()
            .w_full()
            .child(
                self.surface("screen", label, control, cx)
                    .w_full()
                    .min_h(px(160.))
                    .rounded(p.r_lg())
                    .overflow_hidden()
                    .border_1()
                    .border_color(p.border)
                    .bg(p.muted)
                    .flex()
                    .items_center()
                    .justify_center()
                    .map(|this| match image {
                        Some(image) => this.child(
                            self.measured(!self.enlarged)
                                .w_full()
                                .child(img(image).w_full()),
                        ),
                        None => this.child(ui::spinner(20.)),
                    }),
            )
            .child(
                div().absolute().top_2().right_2().child(
                    ui::icon_button(
                        "enlarge",
                        Kind::Secondary,
                        Scale::Xs,
                        Lucide::Maximize2,
                        tr("Enlarge computer screen"),
                        cx,
                    )
                    .shadow(p.shadow_lg())
                    .on_click(cx.listener(|this, _, window, cx| this.enlarge(window, cx))),
                ),
            )
            .into_any_element()
    }

    /// Something that takes the clicks, keys and scrolling of the screen.
    fn surface(
        &self,
        id: &'static str,
        label: SharedString,
        control: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .track_focus(&self.focus)
            .cursor(if control {
                CursorStyle::Crosshair
            } else {
                CursorStyle::PointingHand
            })
            .on_key_down(cx.listener(Self::on_key))
            .on_scroll(cx.listener(Self::on_wheel))
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                this.on_screen_click(event.position(), window, cx);
                cx.stop_propagation();
            }))
    }

    /// Remembers where the picture is drawn, to place clicks on it.
    fn measured(&self, current: bool) -> Div {
        let screen = self.screen.clone();
        div().on_children_prepainted(move |bounds, _, _| {
            if let Some(bounds) = bounds.first().filter(|_| current) {
                screen.set(*bounds);
            }
        })
    }

    /// The screen over the whole window.
    fn render_enlarged(&self, window: &Window, p: Palette, cx: &Context<Self>) -> AnyElement {
        let size = window.viewport_size();
        let control = self.in_control();
        let image = self.shot.as_ref().and_then(|shot| shot.image.clone());
        let picture = self
            .surface("screen-large", tr("Enlarged computer screen"), control, cx)
            .children(image.map(|image| {
                self.measured(true).child(
                    img(image)
                        .max_w(size.width - px(32.))
                        .max_h(size.height - px(32.))
                        .object_fit(ObjectFit::Contain)
                        .rounded(p.r_lg()),
                )
            }));
        deferred(
            anchored().position(point(px(0.), px(0.))).child(
                h_flex()
                    .id("screen-backdrop")
                    .role(Role::Dialog)
                    .aria_label(tr("Enlarged computer screen"))
                    .occlude()
                    .w(size.width)
                    .h(size.height)
                    .justify_center()
                    .bg(black().opacity(0.8))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.enlarged = false;
                        cx.notify();
                    }))
                    .child(picture)
                    .child(
                        div().absolute().top_3().right_3().child(
                            ui::icon_button(
                                "screen-close",
                                Kind::Secondary,
                                Scale::Sm,
                                Lucide::X,
                                tr("Close enlarged screen"),
                                cx,
                            )
                            .shadow(p.shadow_lg())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.enlarged = false;
                                cx.notify();
                            })),
                        ),
                    ),
            ),
        )
        .with_priority(1)
        .into_any_element()
    }

    fn render_files(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        if let Some(file) = &self.open_file {
            return self.render_file(file, p, cx);
        }
        if self.loading {
            return waiting(tr("Loading files…"), p);
        }
        if self.opening.is_some() {
            return waiting(tr("Opening file…"), p);
        }
        let paths: Vec<String> = WorkspaceNode::flatten(&self.files)
            .into_iter()
            .map(|node| node.path.clone())
            .collect();
        let picked = self.picked.len();
        let all = !paths.is_empty() && picked == paths.len();
        let off = paths.is_empty() || self.files_busy;
        v_flex()
            .p_3()
            .gap_2()
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        div()
                            .id("select-all")
                            .role(Role::CheckBox)
                            .aria_label(tr("Select all files"))
                            .aria_selected(all)
                            .when(off, |this| this.opacity(0.5))
                            .child(if picked > 0 && !all {
                                partial_mark(p).into_any_element()
                            } else {
                                ui::check_mark(all, false, p).into_any_element()
                            })
                            .when(!off, |this| {
                                this.tab_stop(true)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.picked = if all {
                                            BTreeSet::new()
                                        } else {
                                            paths.iter().cloned().collect()
                                        };
                                        cx.notify();
                                    }))
                            }),
                    )
                    .child(
                        ui::button(
                            "download-files",
                            Kind::Ghost,
                            Scale::Xs,
                            Some(Lucide::Download),
                            if picked > 0 {
                                tr("Download selected")
                            } else {
                                tr("Download all")
                            },
                            cx,
                        )
                        .off(off)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.download(this.picked.iter().cloned().collect(), window, cx)
                        })),
                    )
                    .child(
                        ui::button(
                            "delete-files",
                            Kind::Ghost,
                            Scale::Xs,
                            Some(Lucide::Trash),
                            if picked > 0 {
                                tr("Delete selected")
                            } else {
                                tr("Delete all")
                            },
                            cx,
                        )
                        .off(off)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.ask_delete(this.picked.iter().cloned().collect(), window, cx)
                        })),
                    ),
            )
            .map(|this| {
                if self.files.is_empty() {
                    return this.child(nothing(Some(Lucide::Folder), tr("No files yet"), p));
                }
                let mut rows = Vec::new();
                self.render_nodes(&self.files, 0, &mut rows, p, cx);
                this.child(v_flex().gap_0p5().children(rows))
            })
            .into_any_element()
    }

    fn render_nodes(
        &self,
        nodes: &[WorkspaceNode],
        depth: usize,
        rows: &mut Vec<AnyElement>,
        p: Palette,
        cx: &Context<Self>,
    ) {
        for node in nodes {
            rows.push(self.render_node(node, depth, p, cx));
            self.render_nodes(&node.children, depth + 1, rows, p, cx);
        }
    }

    fn render_node(
        &self,
        node: &WorkspaceNode,
        depth: usize,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let path = node.path.clone();
        let name = [("name", node.name.as_str())];
        let picked = self.picked.contains(&path);
        let group: SharedString = format!("file-{path}").into();
        let (toggled, opened, downloaded, deleted) =
            (path.clone(), path.clone(), path.clone(), path.clone());
        let hidden = |button: AnyElement| {
            div()
                .opacity(0.)
                .group_hover(group.clone(), |style| style.opacity(1.))
                .child(button)
        };
        h_flex()
            .group(group.clone())
            .gap_1p5()
            .pl(px(4. + depth as f32 * 12.))
            .pr_1()
            .py_0p5()
            .rounded(p.r_md())
            .hover(|style| style.bg(p.foreground.opacity(0.05)))
            .child(
                div()
                    .id(ui::id("pick", &path))
                    .role(Role::CheckBox)
                    .aria_label(trf("Select {name}", &name))
                    .aria_selected(picked)
                    .tab_stop(true)
                    .child(ui::check_mark(picked, false, p))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.picked.remove(&toggled) {
                            this.picked.insert(toggled.clone());
                        }
                        cx.notify();
                    })),
            )
            .child(if node.is_dir() {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_14()
                    .text_color(p.muted_foreground)
                    .child(format!("{}/", node.name))
                    .into_any_element()
            } else {
                div()
                    .id(ui::id("open", &path))
                    .role(Role::Button)
                    .aria_label(node.name.clone())
                    .tab_stop(true)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(crate::fonts::MONO)
                    .text_12()
                    .cursor_pointer()
                    .hover(|style| style.underline())
                    .child(node.name.clone())
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.open(opened.clone(), window, cx)
                        }),
                    )
                    .into_any_element()
            })
            .child(hidden(
                ui::icon_button(
                    ui::id("download", &path),
                    Kind::Ghost,
                    Scale::Xs,
                    Lucide::Download,
                    trf("Download {name}", &name),
                    cx,
                )
                .off(self.files_busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.download(vec![downloaded.clone()], window, cx)
                }))
                .into_any_element(),
            ))
            .child(hidden(
                ui::icon_button(
                    ui::id("delete", &path),
                    Kind::Ghost,
                    Scale::Xs,
                    Lucide::Trash,
                    trf("Delete {name}", &name),
                    cx,
                )
                .off(self.files_busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.ask_delete(vec![deleted.clone()], window, cx)
                }))
                .into_any_element(),
            ))
            .into_any_element()
    }

    fn render_file(&self, file: &WorkspaceFile, p: Palette, cx: &Context<Self>) -> AnyElement {
        let (saved, deleted) = (file.path.clone(), file.path.clone());
        v_flex()
            .p_3()
            .gap_2()
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        ui::button(
                            "back",
                            Kind::Ghost,
                            Scale::Xs,
                            Some(Lucide::ArrowLeft),
                            tr("Back"),
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_file = None;
                            cx.notify();
                        })),
                    )
                    .child(
                        ui::button(
                            "download-file",
                            Kind::Ghost,
                            Scale::Xs,
                            Some(Lucide::Download),
                            tr("Download"),
                            cx,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.download(vec![saved.clone()], window, cx)
                            },
                        )),
                    )
                    .child(
                        ui::button(
                            "delete-file",
                            Kind::Ghost,
                            Scale::Xs,
                            Some(Lucide::Trash),
                            tr("Delete"),
                            cx,
                        )
                        .off(self.files_busy)
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.ask_delete(vec![deleted.clone()], window, cx)
                            },
                        )),
                    ),
            )
            .child(
                div()
                    .font_family(crate::fonts::MONO)
                    .text_14()
                    .text_color(p.muted_foreground)
                    .child(file.path.clone()),
            )
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(p.r_lg())
                    .border_1()
                    .border_color(p.border)
                    .bg(p.background)
                    .font_family(crate::fonts::MONO)
                    .text_12()
                    .line_height(px(20.))
                    .child(gpui_kit::base::SelectableText::new(
                        "file-text",
                        file.content.clone(),
                    )),
            )
            .into_any_element()
    }

    fn render_terminal(&self, p: Palette) -> AnyElement {
        if self.loading {
            return waiting(tr("Loading terminal…"), p);
        }
        if self.shells.is_empty() {
            return nothing(Some(Lucide::Terminal), tr("No commands yet"), p);
        }
        let output = |text: &str, color: Hsla| {
            (!text.is_empty()).then(|| {
                div()
                    .mt_1()
                    .text_12()
                    .text_color(color)
                    .child(text.to_string())
            })
        };
        v_flex()
            .gap_3()
            .p_3()
            .children(self.shells.iter().map(|shell| {
                div()
                    .p_2()
                    .rounded(p.r_lg())
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .font_family(crate::fonts::MONO)
                    .child(div().text_14().child(format!("$ {}", shell.command)))
                    .children(output(&shell.stdout, p.muted_foreground))
                    .children(output(&shell.stderr, p.destructive))
            }))
            .into_any_element()
    }

    fn render_log(&self, p: Palette) -> AnyElement {
        if self.computer.activity.is_empty() {
            return nothing(None, tr("No activity yet"), p);
        }
        v_flex()
            .gap_2()
            .p_3()
            .children(self.computer.activity.iter().map(|item| {
                v_flex()
                    .pb_2()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div().text_12().text_color(p.muted_foreground).child(
                            item.at
                                .replacen('T', " ", 1)
                                .chars()
                                .take(19)
                                .collect::<String>(),
                        ),
                    )
                    .child(div().text_14().child(item.title.clone()))
                    .when(!item.detail.is_empty(), |this| {
                        this.child(
                            div()
                                .text_12()
                                .text_color(p.muted_foreground)
                                .child(item.detail.clone()),
                        )
                    })
            }))
            .into_any_element()
    }

    fn render_routines(&self, p: Palette, cx: &Context<Self>) -> impl IntoElement {
        let data = run(cx).read(cx);
        let routines: Vec<&Routine> = match (&data.state, &self.teammate) {
            (Some(state), Some(bot)) => state
                .routines
                .iter()
                .filter(|routine| routine.bot_id == bot.id)
                .collect(),
            _ => Vec::new(),
        };
        let open = |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            navigate(Route::Run(RunRoute::Routines), cx)
        };
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(div().text_14().font_semibold().child(tr("Routines")))
                    .child(
                        ui::button("manage", Kind::Ghost, Scale::Xs, None, tr("Manage"), cx)
                            .on_click(open),
                    ),
            )
            .map(|this| {
                if routines.is_empty() {
                    return this.child(
                        v_flex()
                            .items_center()
                            .gap_3()
                            .py_8()
                            .text_center()
                            .child(
                                div()
                                    .max_w(px(240.))
                                    .text_12()
                                    .line_height(px(19.5))
                                    .text_color(p.muted_foreground)
                                    .child(tr(
                                        "Routines are recurring tasks this teammate runs on a schedule.",
                                    )),
                            )
                            .child(
                                ui::button(
                                    "create-routine",
                                    Kind::Outline,
                                    Scale::Sm,
                                    None,
                                    tr("Create routine"),
                                    cx,
                                )
                                .on_click(open),
                            ),
                    );
                }
                this.child(
                    v_flex()
                        .gap_2()
                        .children(routines.into_iter().map(|routine| {
                            routine_card(routine, p).on_click(open)
                        }))
                        .child(
                            h_flex().child(
                                ui::button(
                                    "new-routine",
                                    Kind::Ghost,
                                    Scale::Xs,
                                    None,
                                    tr("+ New routine"),
                                    cx,
                                )
                                .on_click(open),
                            ),
                        ),
                )
            })
    }
}

impl Render for ComputerPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let size = window.viewport_size();
        // `2xl`.
        let width = if size.width >= px(1536.) { 320. } else { 304. };
        v_flex()
            .id("computer-panel")
            .role(Role::Complementary)
            .aria_label(tr("Computer and routines"))
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(p.border)
            .bg(p.sidebar)
            .text_color(p.sidebar_foreground)
            .child(
                h_flex()
                    .h(px(54.))
                    .flex_shrink_0()
                    .justify_between()
                    .px_4()
                    .border_b_1()
                    .border_color(p.border)
                    .child(div().text_14().font_semibold().child(tr("Computer")))
                    .child(self.render_status(p)),
            )
            .child(div().px_3().py_2().child(self.render_tabs(p, cx)))
            .child(
                div()
                    .id("computer-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(match self.tab {
                        Tab::Screen => self.render_screen(p, cx),
                        Tab::Files => self.render_files(p, cx),
                        Tab::Terminal => self.render_terminal(p),
                        Tab::Log => self.render_log(p),
                    }),
            )
            .child(
                div()
                    .id("computer-routines")
                    .h(relative(0.42))
                    .max_h(px(440.))
                    .flex_shrink_0()
                    .overflow_y_scroll()
                    .border_t_1()
                    .border_color(p.border)
                    .px_4()
                    .py_6()
                    .child(self.render_routines(p, cx)),
            )
            .when(self.enlarged && self.has_screen(), |this| {
                this.child(self.render_enlarged(window, p, cx))
            })
    }
}

fn routine_card(routine: &Routine, p: Palette) -> Stateful<Div> {
    let next = if routine.enabled {
        trf(
            "Next {time}",
            &[(
                "time",
                &crate::dates::moment_in(routine.next_run_at.as_deref(), &routine.timezone),
            )],
        )
    } else {
        tr("Off")
    };
    v_flex()
        .id(ui::id("routine", &routine.id))
        .role(Role::Link)
        .aria_label(trf("Edit {name}", &[("name", &routine.name)]))
        .tab_stop(true)
        .gap_1()
        .px_2p5()
        .py_2()
        .rounded(p.r_lg())
        .border_1()
        .border_color(p.border)
        .bg(p.card)
        .text_12()
        .text_color(p.muted_foreground)
        .hover(|style| style.bg(p.accent))
        .focus_visible(|style| style.shadow(ui::focus_ring(p)))
        .child(
            h_flex()
                .items_start()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_semibold()
                        .text_color(p.card_foreground)
                        .child(routine.name.clone()),
                )
                .child(if routine.enabled {
                    div()
                        .flex_shrink_0()
                        .text_color(p.emerald())
                        .child(tr("Active"))
                } else {
                    div().flex_shrink_0().child(tr("Paused"))
                }),
        )
        .child(describe(&routine.cron))
        .child(
            div()
                .text_size(px(11.))
                .text_color(p.muted_foreground.opacity(0.8))
                .child(format!("{} · {next}", routine.timezone)),
        )
}

/// A cron line in words.
fn describe(cron: &str) -> SharedString {
    match Schedule::read(cron) {
        Schedule::Custom => trf("Custom: {cron}", &[("cron", cron)]),
        Schedule::Daily { time } => trf("Every day at {time}", &[("time", &time)]),
        Schedule::Weekdays { time } => trf("Weekdays at {time}", &[("time", &time)]),
        Schedule::Weekly { weekday, time } => {
            let weekday = match weekday {
                0 => tr("Sunday"),
                1 => tr("Monday"),
                2 => tr("Tuesday"),
                3 => tr("Wednesday"),
                4 => tr("Thursday"),
                5 => tr("Friday"),
                _ => tr("Saturday"),
            };
            trf(
                "Every {weekday} at {time}",
                &[("weekday", &weekday), ("time", &time)],
            )
        }
        Schedule::Monthly { day, time } => trf(
            "Day {day} of each month at {time}",
            &[("day", &day.to_string()), ("time", &time)],
        ),
    }
}

fn waiting(label: SharedString, p: Palette) -> AnyElement {
    v_flex()
        .items_center()
        .gap_2()
        .py_10()
        .text_12()
        .text_color(p.muted_foreground)
        .child(ui::spinner(16.))
        .child(label)
        .into_any_element()
}

fn nothing(icon: Option<Lucide>, label: SharedString, p: Palette) -> AnyElement {
    v_flex()
        .items_center()
        .gap_2()
        .py_10()
        .text_12()
        .text_color(p.muted_foreground)
        .children(icon.map(|icon| Icon::new(icon).size_8()))
        .child(label)
        .into_any_element()
}

/// The box of a checkbox when only some of its files are picked.
fn partial_mark(p: Palette) -> Div {
    h_flex()
        .size_4()
        .flex_shrink_0()
        .justify_center()
        .rounded(px(5.))
        .bg(p.input.opacity(0.9))
        .child(div().w(px(8.)).h(px(2.)).rounded_full().bg(p.foreground))
}

fn file_label(path: &str) -> &str {
    path.rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or("file")
}

fn format_of(bytes: &[u8]) -> Option<ImageFormat> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some(ImageFormat::Png),
        [0xff, 0xd8, ..] => Some(ImageFormat::Jpeg),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some(ImageFormat::Webp),
        // The placeholder of a computer without a screen.
        _ if bytes.trim_ascii_start().starts_with(b"<") => Some(ImageFormat::Svg),
        _ => None,
    }
}

/// A key press for the remote browser: text, or a key by the name browsers use.
fn key_input(keystroke: &Keystroke) -> Option<Value> {
    let modifiers = keystroke.modifiers;
    let chord = modifiers.control || modifiers.alt || modifiers.platform;
    if !chord
        && let Some(text) = keystroke
            .key_char
            .as_deref()
            .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
    {
        return Some(json!({ "type": "type", "text": text }));
    }
    let key = match keystroke.key.as_str() {
        "enter" => "Enter".to_string(),
        "tab" => "Tab".into(),
        "backspace" => "Backspace".into(),
        "delete" => "Delete".into(),
        "escape" => "Escape".into(),
        "space" => "Space".into(),
        "up" => "ArrowUp".into(),
        "down" => "ArrowDown".into(),
        "left" => "ArrowLeft".into(),
        "right" => "ArrowRight".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        "insert" => "Insert".into(),
        "control" | "alt" | "shift" | "platform" | "function" | "" => return None,
        key if key.len() > 1 && key.starts_with('f') && key[1..].parse::<u8>().is_ok() => {
            key.to_uppercase()
        }
        key => key.to_string(),
    };
    let mut parts = Vec::new();
    for (held, name) in [
        (modifiers.control, "Control"),
        (modifiers.alt, "Alt"),
        (modifiers.shift, "Shift"),
        (modifiers.platform, "Meta"),
    ] {
        if held {
            parts.push(name.to_string());
        }
    }
    parts.push(key);
    Some(json!({ "type": "key", "key": parts.join("+") }))
}

#[cfg(test)]
mod tests {
    use gpui_kit::Keystroke;
    use serde_json::json;

    use super::{file_label, key_input};

    #[test]
    fn keys_reach_the_browser_by_their_names() {
        let input = |text: &'static str, char: Option<&str>| {
            let mut keystroke = Keystroke::parse(text).expect("a keystroke");
            keystroke.key_char = char.map(|char| char.to_string());
            key_input(&keystroke)
        };
        assert_eq!(
            input("a", Some("a")),
            Some(json!({ "type": "type", "text": "a" }))
        );
        assert_eq!(
            input("enter", None),
            Some(json!({ "type": "key", "key": "Enter" }))
        );
        assert_eq!(
            input("ctrl-shift-left", None),
            Some(json!({ "type": "key", "key": "Control+Shift+ArrowLeft" }))
        );
        assert_eq!(
            input("ctrl-a", Some("a")),
            Some(json!({ "type": "key", "key": "Control+a" }))
        );
        assert_eq!(
            input("f5", None),
            Some(json!({ "type": "key", "key": "F5" }))
        );
    }

    #[test]
    fn files_go_by_their_last_name() {
        assert_eq!(file_label("/docs/a.md"), "a.md");
        assert_eq!(file_label(""), "file");
    }
}

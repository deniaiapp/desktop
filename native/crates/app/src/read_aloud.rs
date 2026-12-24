//! Reads an answer aloud with the system's voice, one answer at a time
//! (`hooks/use-speech-synthesis.ts`). Nothing leaves the computer: Windows
//! speaks with its built-in voices, macOS with `say`, Linux with `spd-say`.

use futures::channel::oneshot;
use gpui_kit::{App, Global, Task};

use crate::i18n::is_japanese;

/// Ends the speech when it is dropped.
struct Stop(Option<Box<dyn FnOnce()>>);

impl Drop for Stop {
    fn drop(&mut self) {
        if let Some(stop) = self.0.take() {
            stop();
        }
    }
}

#[derive(Default)]
struct Speaking(Option<Current>);

struct Current {
    id: String,
    _stop: Stop,
    _finished: Task<()>,
}

impl Global for Speaking {}

pub fn is_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *FOUND.get_or_init(|| {
            std::env::var_os("PATH").is_some_and(|paths| {
                std::env::split_paths(&paths).any(|path| path.join("spd-say").is_file())
            })
        })
    }
    #[cfg(not(target_os = "linux"))]
    true
}

/// The message being read.
pub fn speaking(cx: &App) -> Option<&str> {
    let current = cx.try_global::<Speaking>()?.0.as_ref()?;
    Some(&current.id)
}

/// Starts reading `markdown`, or stops when `id` is already being read.
pub fn toggle(id: &str, markdown: &str, cx: &mut App) {
    let was_reading = speaking(cx) == Some(id);
    cx.set_global(Speaking::default());
    let text = spoken(markdown);
    if was_reading || text.is_empty() {
        return;
    }
    let (done, finished) = oneshot::channel();
    let stop = system::speak(text, is_japanese(), done);
    let finished = cx.spawn(async move |cx| {
        // An error means the speaker went away, which is the same to us.
        _ = finished.await;
        cx.update(|cx| {
            cx.set_global(Speaking::default());
            cx.refresh_windows();
        });
    });
    cx.set_global(Speaking(Some(Current {
        id: id.into(),
        _stop: Stop(Some(stop)),
        _finished: finished,
    })));
}

/// The words of `markdown` without its syntax and code blocks.
fn spoken(markdown: &str) -> String {
    let mut words = String::new();
    let mut in_code = false;
    for line in markdown.lines() {
        let line = line.trim_start();
        if line.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if !in_code {
            words.push_str(&spoken_line(without_marker(line)));
            words.push(' ');
        }
    }
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `line` without what makes it a heading or a list item.
fn without_marker(line: &str) -> &str {
    let marks = line.len() - line.trim_start_matches('#').len();
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let end = if (1..=6).contains(&marks) {
        marks
    } else if line.starts_with(['-', '*', '+']) {
        1
    } else if digits > 0 && line[digits..].starts_with('.') {
        digits + 1
    } else {
        return line;
    };
    if line[end..].starts_with(char::is_whitespace) {
        &line[end..]
    } else {
        line
    }
}

fn spoken_line(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        let image = rest.starts_with("![");
        if (image || c == '[')
            && let Some((label, after)) = link(&rest[if image { 1 } else { 0 }..])
        {
            out.push_str(if image { " " } else { label });
            rest = after;
            continue;
        }
        if !matches!(c, '`' | '*' | '_' | '~') {
            out.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The label of the `[label](address)` that `text` starts with, and what
/// follows it.
fn link(text: &str) -> Option<(&str, &str)> {
    let (label, rest) = text.strip_prefix('[')?.split_once(']')?;
    let (_, after) = rest.strip_prefix('(')?.split_once(')')?;
    Some((label, after))
}

#[cfg(windows)]
mod system {
    use std::sync::mpsc;

    use futures::channel::oneshot;
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Core::MediaSource;
    use windows::Media::Playback::MediaPlayer;
    use windows::Media::SpeechSynthesis::SpeechSynthesizer;
    use windows::core::HSTRING;

    /// Speaks on a thread of its own, which lives as long as the speech.
    pub fn speak(text: String, japanese: bool, done: oneshot::Sender<()>) -> Box<dyn FnOnce()> {
        let (end, ended) = mpsc::channel();
        let stop = end.clone();
        let speaker = std::thread::Builder::new()
            .name("read-aloud".into())
            .spawn(move || {
                if let Err(error) = play(&text, japanese, end, &ended) {
                    eprintln!("[deni-ai] read aloud: {error}");
                }
                _ = done.send(());
            });
        if let Err(error) = speaker {
            eprintln!("[deni-ai] read aloud: {error}");
        }
        Box::new(move || _ = stop.send(()))
    }

    fn play(
        text: &str,
        japanese: bool,
        end: mpsc::Sender<()>,
        ended: &mpsc::Receiver<()>,
    ) -> windows::core::Result<()> {
        let synthesizer = SpeechSynthesizer::new()?;
        // A voice of the app's language, like the web picks one. The system's
        // default voice speaks when there is none.
        let (exact, prefix) = if japanese {
            ("ja-JP", "ja")
        } else {
            ("en-US", "en")
        };
        let voices = SpeechSynthesizer::AllVoices()?;
        let find = |matches: &dyn Fn(&str) -> bool| {
            (&voices).into_iter().find(|voice| {
                voice
                    .Language()
                    .is_ok_and(|language| matches(&language.to_string()))
            })
        };
        let voice = find(&|language| language.eq_ignore_ascii_case(exact))
            .or_else(|| find(&|language| language.starts_with(prefix)));
        if let Some(voice) = voice {
            synthesizer.SetVoice(&voice)?;
        }
        let stream = synthesizer
            .SynthesizeTextToStreamAsync(&HSTRING::from(text))?
            .join()?;
        let source = MediaSource::CreateFromStream(&stream, &stream.ContentType()?)?;
        let player = MediaPlayer::new()?;
        // The media keys belong to music players.
        player.CommandManager()?.SetIsEnabled(false)?;
        player.SetSource(&source)?;
        // Test runs of a debug build play to nobody.
        if cfg!(debug_assertions) && std::env::var_os("DENI_AI_DEV_BACKGROUND").is_some() {
            player.SetIsMuted(true)?;
        }
        let failed = end.clone();
        player.MediaEnded(&TypedEventHandler::new(move |_, _| {
            _ = end.send(());
            Ok(())
        }))?;
        player.MediaFailed(&TypedEventHandler::new(move |_, _| {
            _ = failed.send(());
            Ok(())
        }))?;
        player.Play()?;
        _ = ended.recv();
        player.Close()
    }
}

#[cfg(not(windows))]
mod system {
    use std::io::Write as _;
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use futures::channel::oneshot;

    /// Hands the text to the system's speech command and waits for it.
    pub fn speak(text: String, japanese: bool, done: oneshot::Sender<()>) -> Box<dyn FnOnce()> {
        let child = match start(&text, japanese) {
            Ok(child) => Arc::new(Mutex::new(child)),
            Err(error) => {
                eprintln!("[deni-ai] read aloud: {error}");
                return Box::new(|| {});
            }
        };
        let speaker = child.clone();
        std::thread::spawn(move || {
            // Polled, so that stopping can reach the process meanwhile.
            loop {
                match speaker.lock().map(|mut child| child.try_wait()) {
                    Ok(Ok(None)) => std::thread::sleep(Duration::from_millis(100)),
                    _ => break,
                }
            }
            _ = done.send(());
        });
        Box::new(move || {
            if let Ok(mut child) = child.lock() {
                _ = child.kill();
            }
            // spd-say only asks the speech service, which would read on.
            #[cfg(target_os = "linux")]
            {
                _ = Command::new("spd-say").arg("--cancel").status();
            }
        })
    }

    #[cfg(target_os = "macos")]
    fn start(text: &str, japanese: bool) -> std::io::Result<Child> {
        let mut command = Command::new("/usr/bin/say");
        if japanese {
            command.args(["-v", "Kyoko"]);
        }
        with_text(&mut command, text)
    }

    #[cfg(not(target_os = "macos"))]
    fn start(text: &str, japanese: bool) -> std::io::Result<Child> {
        let mut command = Command::new("spd-say");
        command.args(["--wait", "--language", if japanese { "ja" } else { "en" }]);
        // One message, not one per line: the text has none.
        command.args(["--", text]).stdin(Stdio::null()).spawn()
    }

    /// Runs `command` with `text` as its input.
    #[cfg_attr(not(target_os = "macos"), expect(dead_code))]
    fn with_text(command: &mut Command, text: &str) -> std::io::Result<Child> {
        let mut child = command.stdin(Stdio::piped()).spawn()?;
        if let Some(mut input) = child.stdin.take() {
            input.write_all(text.as_bytes())?;
        }
        Ok(child)
    }
}

#[cfg(test)]
mod tests {
    use super::spoken;

    #[test]
    fn markdown_is_not_read_as_symbols() {
        let markdown = "## Plan\n\n1. **Pack** the `bag`\n- see [the map](https://example.com)\n\
                        ![photo](a.png) then go\n\n```js\nlet a = 1;\n```\n\n3.5 km, #1";
        assert_eq!(
            spoken(markdown),
            "Plan Pack the bag see the map then go 3.5 km, #1"
        );
        assert_eq!(spoken("```\ncode\n```"), "");
        assert_eq!(spoken("[1] and ["), "[1] and [");
    }
}

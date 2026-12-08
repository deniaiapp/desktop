# GPUI spike (stage 0)

A throwaway prototype for stage 0 of [the native design](../../docs/native-gpui-design.md).
It is not the 1.0 app and is not part of the Tauri build or the release workflows.
Replies are scripted; nothing talks to the network.

The layout copies the web app's signed-in screen (deni-ai-new `app-shell.tsx`,
`app-sidebar.tsx`, `chat/home.tsx`, `chat/composer.tsx`, `ai-elements/message.tsx`):
an indigo window with a full-height sidebar and a rounded paper sheet inset by
8px, whose 48px header holds the window controls. Colors come from the web's
`globals.css` (`src/aizome.rs` and `assets/aizome.json`); copy is the web's
Japanese catalog. Fonts are bundled like the web: Inter, Inter Display (large
headings) and JetBrains Mono, static TTFs from the official releases (Inter 4.1,
JetBrains Mono 2.304) under SIL OFL 1.1 in `assets/fonts/`; Japanese falls back to
the platform font. Text is drawn in grayscale and without the `cv11`/`ss01`
alternates, which is what the web actually renders (see `src/fonts.rs`). The TTFs
have grid fitting turned off in their `gasp` table (`node tools/patch-gasp.mjs
assets/fonts/*.ttf` after replacing them), so they render unhinted like the web;
the glyphs are unchanged (allowed by the OFL, no Reserved Font Names).
GPUI has no letter spacing; `src/tracked_text.rs` paints a single line glyph by
glyph with the web's tracking for the home greeting. `screenshots/` has a side-by-side with the web app.

It covers the UI risks from chapter 8 of the design: the Aizome theme in light and
dark, the custom title bar, the sidebar and paper sheet layout, a virtualized message
list, streaming Markdown (code, tables, quotes, links, `[cite:N]` citations), and a
multi-line composer that sends on Enter and inserts a newline on Shift+Enter.

## Run

```bash
cargo run --release
```

Run it from this directory. The first build compiles GPUI and takes several minutes.

| Variable | Effect |
| --- | --- |
| `DENI_SPIKE_MESSAGES=<n>` | Preload n scripted messages (default 6) |
| `DENI_SPIKE_CHUNK_MS=<ms>` | Streaming interval per chunk (default 30) |
| `DENI_SPIKE_THEME=light\|dark` | Override the OS appearance |
| `DENI_SPIKE_AUTOSEND=1` | Send the first scripted prompt at startup |

With an empty composer, Enter sends the next scripted prompt. The app prints the
preload time and per-chunk update timings to stderr.

## Regenerating the theme

`assets/aizome.json` is generated from the OKLCH tokens in
`deni-ai-new/docs/design-system.md`, because gpui-kit theme files accept only hex:

```bash
node tools/gen-theme.mjs
```

## Manual checks still open

These need a person at the keyboard. Record results in chapter 10 of the design.

- Japanese IME (MS-IME): the candidate window follows the caret, Enter while
  converting commits instead of sending, Shift+Enter inserts a newline.
- NVDA / Narrator: what is read in the sidebar, the composer, and the conversation.
- Scrolling 1,000 messages (`DENI_SPIKE_MESSAGES=1000`) with a wheel and a trackpad.
- Snap layouts when hovering the maximize button.
- macOS and Linux builds.

# Deni AI Desktop (native)

The GPUI rewrite of Deni AI Desktop described in
[`docs/native-gpui-design.md`](../docs/native-gpui-design.md). It talks to the
v8 web app over HTTP; there is no WebView. The Tauri app in `src-tauri/` keeps
shipping until this one replaces it, and `spike/gpui-shell/` is the stage 0
prototype.

| Crate | What it is |
| --- | --- |
| `crates/deni-api` | HTTP client: `/api/client/v1` types and calls, the `/api/chat` UI message stream (SSE decoder, chunk types, `AssistantDraft`), stored message parts and `[cite:N]` citations. No GPUI |
| `crates/deni-auth` | Sign-in: OAuth 2.1 + PKCE with a loopback redirect, token exchange and refresh, tokens in the OS keychain. No GPUI |
| `crates/desktop-shell` | OS integration: tray, global shortcut, launch at login, single instance, notifications, updater (minisign-verified feed), settings file. No GPUI |
| `crates/app` | The `deni-ai` binary: GPUI views (sign-in, sidebar, home, conversation, composer, settings), Aizome theme, bundled fonts |

## What works (stage 2)

Sign in through the system browser, restore the session on launch, load the
account, models and chat list, open a chat (older messages load on scroll),
send a message and read the streamed answer (text, reasoning, search and
browse steps, citations, sources), stop it, and sign out. Model and effort
pickers, attachments (picker and drag and drop), chat search (Ctrl+K), pin,
rename and delete, a settings dialog (Ctrl+,), tray, global shortcut, launch
at login, single instance, reply notifications and auto-update. See chapter 11
of the design doc for what has been checked.

## What works (stage 3: the web app's screens)

The app follows `apps/web` of `deni-ai-new` screen by screen: the sidebar with
folders and the chat / Run switch, home with its project select, the model
picker, the whole composer (modes, voice input), messages (tables, highlighted
code, the interactive `ui` blocks, forms, citations, read aloud, retry,
export), Compare, projects, the Appearance (six colour themes), Personalize
and Projects settings, and Run (teammates, groups, their computer, skills,
routines, notifications). English and Japanese.

Deni Run is being retired: read-only since 2026-12-14, closed on 2026-12-31.
While the server says `features.runReadOnly` (`RUN_READ_ONLY=true` in the web
app), Run's message box takes nothing, its pages carry the notice of the end,
and the server refuses other changes with 403 `run_read_only`. Without
`features.run` (`RUN_ENABLED=false`) Run is not in the app at all.

These open the browser: account, security, API keys, billing, team, import and
ads settings, Run's connected apps and Discord link, and the preview of HTML
answers. Mermaid, KaTeX and React previews are not drawn. Deni One is not in
the app.

## Development

Requires Rust 1.90+ and the v8 web app (`deni-ai-new`). Against a local server:

1. Start the web app on port 3000 (`pnpm dev` in `deni-ai-new`).
2. Register a public desktop client once, in `deni-ai-new/apps/web`:

   ```bash
   pnpm run tools:register-oauth-client --native --name="Deni AI Desktop (local)" --redirect-uri=http://127.0.0.1/callback
   ```

3. Run the app with that client id:

   ```bash
   DENI_AI_BASE_URL=http://localhost:3000 DENI_AI_CLIENT_ID=<client id> cargo run -p deni-ai
   ```

   On Windows PowerShell: `$env:DENI_AI_BASE_URL='http://localhost:3000'; $env:DENI_AI_CLIENT_ID='<client id>'; cargo run -p deni-ai`.

| Variable | Effect |
| --- | --- |
| `DENI_AI_BASE_URL` | Server origin (default `https://deniai.app`) |
| `DENI_AI_CLIENT_ID` | OAuth client id; release builds take it at compile time |
| `DENI_AI_PROFILE=<name>` | A second test account: its own keychain entry, running next to the first |
| `DENI_AI_CHANNEL=canary` | Build time: the canary flavor (own settings folder, single-instance pipe, login item) |
| `DENI_AI_THEME=light\|dark` | Override the theme setting and the OS appearance |
| `DENI_AI_LANGUAGE=en\|ja` | Override the language setting and the OS language |
| `DENI_AI_DEV_OPEN_LATEST=1` | Debug builds: open the newest chat at startup |
| `DENI_AI_DEV_AUTOSEND=<text>` | Debug builds: send one message at startup |
| `DENI_AI_DEV_SHOW=<screen>` | Debug builds: start at `model`, `search`, `account`, `compare`, `appearance`, `personalize`, `projects`, `desktop`, `chat:<id>`, `project:<id>` or `run:<page>` |
| `DENI_AI_DEV_EXPAND=1` | Debug builds: open thoughts and sources of loaded messages |
| `DENI_AI_DEV_SLOW_MOTION=<n>` | Debug builds: menus, disclosures and the sidebar move `n` times slower (`src/motion.rs`) |
| `DENI_AI_DEV_BACKGROUND=1` | Debug builds: open the window without activating it, and mute read aloud |

To run a test build next to an installed or running app without the
single-instance handoff, build the canary flavor into its own target folder:
`DENI_AI_CHANNEL=canary CARGO_TARGET_DIR=target-canary cargo build -p deni-ai`.

## Packaging and releases

Windows x64 only so far. The installer is NSIS, for the current user, made with
[cargo-packager](https://github.com/crabnebula-dev/cargo-packager):

```bash
cargo install cargo-packager --version 0.11.8 --locked
DENI_AI_CLIENT_ID=<client id> node packaging/package.mjs --channel canary
```

It lands in `target/packages`. Canary installs as "Deni AI Canary" next to
"Deni AI", with its own settings, login item, shortcuts and updates.

To release a canary:

1. Raise `version` in `Cargo.toml` (`1.0.0-canary.N`), run a build so that
   `Cargo.lock` follows, commit and push.
2. Run the `release-native-canary` workflow by hand. It tests, builds, signs the
   installer for updates and creates a **draft** pre-release with `latest.json`.
3. Install the draft's installer, check it, and publish the draft. The update
   feed serves it from then on.

The workflow needs the repository variable `DENI_AI_CLIENT_ID` (the desktop
OAuth client registered on `https://deniai.app`) and the two
`TAURI_SIGNING_PRIVATE_KEY*` secrets. Canary installers have no Authenticode
signature, so SmartScreen warns about them.

An installed app checks the feed of its own channel. Canary artifacts are listed
as `canary-windows-x86_64`, a key the Tauri app does not know: it reads the
same feed and would otherwise install the canary next to itself.

## Tokens and examples

Tokens are stored in the OS keychain under `app.deniai.desktop`, one entry per
server origin (`<origin>#<profile>` with `DENI_AI_PROFILE`). Two examples help when working on the API:

- `cargo run -p deni-auth --example sign_in`: prints the authorize URL instead
  of opening a browser, saves the tokens, and checks `bootstrap` and refresh.
- `cargo run -p deni-api --example stream_timing -- "question"`: sends a message
  with the saved token and prints when each stream chunk arrives
  (`CHAT_ID=<id>` continues an existing chat).

## Frame times

Every frame on a 165 Hz display has 6 ms. `--features frames` prints how long
they take (`crates/app/src/frames.rs`); measure a release build with a long
history and a long chat:

```bash
cargo run --release -p deni-ai --features frames
```

GPUI draws the whole window again whenever anything in it moves. So long lists
draw only the rows in view (`list`), and the sidebar and header are `.cached()`:
they are drawn again only after their own `cx.notify()` or
`cx.refresh_windows()`, and must observe whatever they show.

Checks: `cargo fmt`, `cargo clippy --workspace --all-targets`,
`cargo test --workspace`.

Build time: a clean debug build takes about 2.5 minutes, an app-only rebuild
about 6 seconds. To keep it there, `reqwest` uses `rustls-no-provider` with
rustls' `ring` provider (installed in code before the first client) instead
of aws-lc, whose C build alone took 1.5 minutes; `.cargo/config.toml` links
with rustc's bundled `rust-lld` on Windows; and dependencies keep only line
tables in debug builds. The remaining critical path is gpui's `windows` crate.

Files made from the web app; run these in `crates/app` after it changes, with
the path of `deni-ai-new` when it is not next to this repository, and
`cargo fmt` afterwards:

- `node tools/gen-theme.mjs`: the colour, radius and shadow tokens of every
  theme (`src/tokens.rs`).
- `node tools/gen-i18n.mjs`: the Japanese texts (`src/i18n/messages.rs`) of the
  strings the app uses. Strings only the app has are in
  `tools/desktop-messages.json`.
- `node tools/gen-brand-icons.mjs`: the logos of the model makers.
- `node tools/patch-fonts.mjs`: after replacing `assets/fonts`, turns off grid
  fitting and builds the web's letter spacing into the official static TTFs
  (GPUI has no letter spacing of its own).

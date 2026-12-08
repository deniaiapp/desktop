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
| `DENI_AI_BASE_URL` | Server origin (default `https://beta.deniai.app`) |
| `DENI_AI_CLIENT_ID` | OAuth client id; release builds take it at compile time |
| `DENI_AI_PROFILE=<name>` | Keep tokens in a separate keychain entry (a second test account) |
| `DENI_AI_CHANNEL=canary` | Build time: the canary flavor (own settings folder, single-instance pipe, login item) |
| `DENI_AI_THEME=light\|dark` | Override the theme setting and the OS appearance |
| `DENI_AI_DEV_OPEN_LATEST=1` | Debug builds: open the newest chat at startup |
| `DENI_AI_DEV_AUTOSEND=<text>` | Debug builds: send one message at startup |
| `DENI_AI_DEV_SHOW=model\|effort\|search\|settings` | Debug builds: open a menu or dialog at startup |
| `DENI_AI_DEV_EXPAND=1` | Debug builds: open thoughts and sources of loaded messages |
| `DENI_AI_DEV_BACKGROUND=1` | Debug builds: open the window without activating it |

To run a test build next to an installed or running app without the
single-instance handoff, build the canary flavor into its own target folder:
`DENI_AI_CHANNEL=canary CARGO_TARGET_DIR=target-canary cargo build -p deni-ai`.

Tokens are stored in the OS keychain under `app.deniai.desktop`, one entry per
server origin (`<origin>#<profile>` with `DENI_AI_PROFILE`). Two examples help when working on the API:

- `cargo run -p deni-auth --example sign_in`: prints the authorize URL instead
  of opening a browser, saves the tokens, and checks `bootstrap` and refresh.
- `cargo run -p deni-api --example stream_timing -- "question"`: sends a message
  with the saved token and prints when each stream chunk arrives
  (`CHAT_ID=<id>` continues an existing chat).

Checks: `cargo fmt`, `cargo clippy --workspace --all-targets`,
`cargo test --workspace`.

Build time: a clean debug build takes about 2.5 minutes, an app-only rebuild
about 6 seconds. To keep it there, `reqwest` uses `rustls-no-provider` with
rustls' `ring` provider (installed in code before the first client) instead
of aws-lc, whose C build alone took 1.5 minutes; `.cargo/config.toml` links
with rustc's bundled `rust-lld` on Windows; and dependencies keep only line
tables in debug builds. The remaining critical path is gpui's `windows` crate.

Fonts in `crates/app/assets/fonts` are the official static TTFs with grid
fitting turned off in `gasp` (`node crates/app/tools/patch-gasp.mjs` after
replacing them); `crates/app/tools/gen-theme.mjs` regenerates the gpui-kit
theme from the web's OKLCH tokens.

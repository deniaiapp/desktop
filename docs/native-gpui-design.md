# Deni AI Desktop ネイティブ化設計（GPUI）

- 状態: 段階 0（スパイク）、段階 1（バックエンド）、段階 2（クライアント）の縦切りと 1.0 の主な機能まで実施。スパイクの結果は第 10 章、バックエンドは 4.4、クライアントは第 11 章
- 対象: Deni AI v8（`deni-ai-new`）のリリースに合わせて出す Deni AI Desktop 1.0
- 作成日: 2026-11-11

## 1. 背景と目的

現行の Deni AI Desktop（v0.4.0）は Tauri 2 のシェルで、`https://deniai.app/chat` を
WebView に読み込んでいるだけである。Rust 側（約 2,800 行）が持つのは
トレイ、閉じるとトレイに格納、グローバルショートカット、ログイン時起動、
単一インスタンス、ウィンドウ位置の復元、アップデーター、About、
カスタムタイトルバーとスナップレイアウト、URL ガードくらいである。

1.0 では WebView をやめ、UI を GPUI でネイティブ描画する。
バックエンドとは HTTP で直接やり取りする。

### 目標

- 起動が速く、メモリ使用量が少なく、OS に馴染む操作感（IME、ショートカット、通知、トレイ）
- v8 のチャット体験（ストリーミング、推論表示、検索ソースと引用、モデル選択、添付）をネイティブで提供する
- 既存ユーザーを自動更新で 1.0 に移行する（バンドル ID、更新フィード、署名鍵を引き継ぐ）
- 配布は現状と同じ Windows / macOS / Linux × x64 / arm64

### 非目標（1.0 ではブラウザに任せる）

課金、チーム、API キー、2FA 設定、サインアップ、データの取り込み、広告、Run の
外部アプリ連携と Discord 連携、アーティファクトのプレビュー。どれも
「ブラウザで開く」導線にする。サインインもシステムブラウザで行い、
アプリ内に WebView は一切持たない。

当初は Compare、Run モード、プロジェクト管理もここに入れていたが、Web と同じ見た目と機能に
そろえる方針に変え、段階 3（第 12 章）でアプリに入れた。

## 2. 現状の v8 バックエンドとネイティブクライアントの相性

`deni-ai-new` の調査結果。ネイティブクライアントを作るうえで問題になる点に絞る。

| 項目 | 現状 | ネイティブから見た問題 |
| --- | --- | --- |
| 認証 | Better Auth。全ハンドラーが `auth.api.getSession({headers})` で Cookie セッションだけを読む（`apps/web/src/server/api/trpc.ts:12`、`server/http/chat/route.ts:137` など）。`bearer` / `jwt` / `deviceAuthorization` プラグインは無い | ネイティブのサインイン経路が無い。email サインインは Turnstile が塞ぐ |
| device-auth | `POST /api/device-auth` が `deni_` API キーを発行する（Flixa CLI 用） | このキーは agent API（`/v1/agent/*`）専用で、チャットやデータのエンドポイントでは使えない |
| oauthProvider | `packages/auth/src/server.ts:588` で有効。不透明トークン（`disableJwtPlugin: true`）。クライアントは運用者が登録する | 発行したアクセストークンを受け付けるアプリのルートが無い |
| CSRF / Origin | `guardMutationRequest` は Origin が無ければ通す。Better Auth は Cookie 付きで Origin 無しの POST を 403 にする | Bearer 方式なら Cookie を送らないので問題にならない |
| チャット送信 | `POST /api/chat`。AI SDK v7 の UI message stream（SSE）。チャット行は先に tRPC `chat.ensureChat` で作る必要がある | Rust で SSE パーサーとパート型を実装すればよい |
| 停止 / 再生成 | `POST /api/chat/stop`、再生成は `trigger: "regenerate-message"` | 問題なし |
| 再開 | 再開エンドポイントは無い。Web は `chat.getChatStatus` を 1 秒ごとにポーリングして完了後に再読込する | 同じ方式で実装する |
| 添付 | `POST /api/upload-attachment`（multipart、10 MB）→ `/api/attachments/<id>` | 問題なし |
| データ | tRPC（superjson）。`getChats`、`getChatPage`、`getOlderMessages`、`updateChat`、`deleteChat` など | 内部 API なので、Web 側の変更でネイティブが黙って壊れる |
| モデル一覧 | `packages/ai/src/models.ts` の静的 TS をクライアントに同梱し、ローカルでフィルタしている | HTTP のモデル一覧が無い |
| 機能フラグ | `getAuthStateFn`、`getPlatformCapabilitiesFn` は `createServerFn` だけで公開 | 安定した HTTP 契約ではないので、ネイティブからは呼ばない |
| ホスト | ベータ中の v8 は `beta.deniai.app`、v7 は `deniai.app`。Cookie はホスト単位 | クライアントの接続先を切り替えられる必要がある |
| リアルタイム | WebSocket は無い。チャット一覧は React Query（staleTime 60 秒）で取り直す | ポーリングとフォーカス時の再取得で足りる |

結論として、クライアント実装の前に v8 バックエンド側の追加作業が要る（第 4 章）。

## 3. 全体アーキテクチャ

```
┌──────────────────────── Deni AI Desktop (Rust) ────────────────────────┐
│ app (GPUI)          views: shell / sidebar / chat / composer / settings │
│   │                 theme: Aizome トークン, Inter + JetBrains Mono       │
│   ├── deni-api      HTTP クライアント, SSE パーサー, 型, リトライ          │
│   ├── deni-auth     OAuth 2.1 + PKCE (ループバック), OS キーチェーン      │
│   ├── deni-store    ローカルキャッシュ (SQLite) ※1.1 以降                 │
│   └── desktop-shell トレイ, グローバルショートカット, 自動起動,           │
│                     単一インスタンス, 通知, アップデーター               │
└────────────────────────────────────────────────────────────────────────┘
          │ HTTPS (Authorization: Bearer)
          ▼
   beta.deniai.app / deniai.app (v8, apps/web)
     /api/auth/oauth2/*       ← サインイン（既存 oauthProvider）
     /api/client/v1/*         ← 新設: 版付きのネイティブ向け API
     /api/chat, /api/chat/stop, /api/upload-attachment  ← 既存
```

### 3.1 リポジトリ構成

`deni-ai-desktop` リポジトリはそのまま使う。GitHub Releases（`deniaiapp/desktop`）、
`deni-ai-desktop-updater`、v8 の `/desktop` ページがこのリポジトリのリリースを
参照しているためである。`src-tauri/` を Cargo ワークスペースに置き換える。

```
Cargo.toml              (workspace)
crates/app/             GPUI バイナリ（views, theme, i18n）
crates/deni-api/        GPUI に依存しない API クライアント。単体テスト対象
crates/deni-auth/
crates/desktop-shell/
crates/deni-store/      (1.1)
assets/                 フォント, アイコン, ロケールファイル
packaging/              cargo-packager 設定, WiX / NSIS テンプレート
```

`deni-api` と `deni-auth` は GPUI に依存させない。モックサーバーでテストでき、
将来ほかのクライアント（CLI など）から再利用できる。

### 3.2 UI 基盤

- `gpui-kit`（Longbridge）を使う。GPUI のスナップショット（`gpui-pre`）、`gpui-base`、
  `gpui-component`、Lucide アイコンをまとめて再エクスポートするクレートで、crates.io に公開されている
  （2026-11 時点で 0.9.1、`gpui-pre` 0.3.12 を固定）。git 依存は要らない。
  1.0 前なので `=` で版を固定し、更新は専用の作業として行う。
- 使う部品: Textarea（コンポーザー。`auto_grow`、`submit_on_enter`）、TextView（Markdown と
  コードハイライト。ストリーミング用の増分パースとフェードを持つ）、MessageScroller（仮想化と末尾追従）、
  Sidebar、Popover、Dialog、Tooltip、Theme。WebView 部品（Wry）は使わない。
- Lucide の全アイコンは既定では同梱されない。使うものだけ `icon_assets!` で選んで既定の `Assets` と合成する。
- 非同期処理: GPUI は独自のエグゼキューターを持つ。`reqwest` 用に tokio ランタイムを
  バックグラウンドスレッドで 1 つ動かし、結果はチャネル経由で `cx.spawn` 側に渡す
  （Zed の `http_client` と同じ考え方）。
- カスタムタイトルバー: GPUI のクライアント側装飾を使う。Windows ではキャプションボタン領域を
  ヒットテストに返し、スナップレイアウトを維持する（現行 `snap_layout.rs` の代替）。

### 3.3 デザイン（Aizome）

v8 の `docs/design-system.md` に合わせる。

- 色: OKLCH のトークン（hue 272 の藍）をビルド時に GPUI の `Hsla` 定数へ変換する。
  ライトとダークの両方を持ち、OS のテーマに追従する。サイドバーは藍の反転領域として専用パレットを持つ。
- 文字: Inter Variable と JetBrains Mono を同梱する。日本語のフォールバックは
  Windows が Yu Gothic UI、macOS が Hiragino Sans、Linux が Noto Sans CJK JP。
  サイズは 12/16、14/20、15/24（本文）、18/28、24/32、36/40。
- 寸法: 4 px 基準、角丸は sheet 18 / card 14 / menu 12 / field・button 10 / composer 20。
  モーションは 120 / 180 / 240 ms、`cubic-bezier(0.2, 0, 0, 1)`。
- レイアウト: 8 px の藍フレームの中にサイドバー、左上 18 px 角丸の紙シート、
  幅 46rem の読み取りカラム、浮いたコンポーザー。
- アイコン: lucide の SVG を同梱する（16 px、stroke 1.75）。

### 3.4 i18n

Web の `messages/*.json` はキーが抽出ハッシュなので流用しない。ネイティブ用に
小さな en / ja カタログ（Fluent か `rust-i18n`）を持つ。OS のロケールで初期値を決め、
設定で変更できるようにする。

## 4. v8 バックエンドに必要な変更（`deni-ai-new`）

ネイティブクライアントの前提になる作業。v8 側の PR として先に入れる。

### 4.1 サインイン: 既存 oauthProvider + PKCE + ループバック

RFC 8252（ネイティブアプリ向け OAuth）に沿う。

1. `deni-ai-desktop` を公開クライアント（シークレット無し、PKCE 必須）として登録する。
   redirect URI は `http://127.0.0.1/callback`（ポートは任意、RFC 8252 §7.3）。
   stable と canary で別クライアントにする。
2. アプリは `127.0.0.1` の空きポートで待ち受け、`code_verifier` と `state` を作り、
   システムブラウザで `/api/auth/oauth2/authorize?...&code_challenge=...` を開く。
3. ユーザーはブラウザの既存セッション（パスキー、Google、magic link をそのまま使える）で承認する。
4. コールバックで受けた `code` を `/api/auth/oauth2/token` でアクセストークンとリフレッシュトークンに交換する。
5. トークンは OS のキーチェーン（`keyring` クレート: Windows Credential Manager、
   macOS Keychain、Linux Secret Service）に保存する。

サーバー側では `auth.api.getSession({headers})` を直接呼んでいる箇所を、共通の
`getRequestSession(request)` に置き換える（実装では tRPC を対象から外した。4.4 を参照）。この関数は Cookie セッションを試し、
無ければ `Authorization: Bearer` のアクセストークンを oauthProvider（`/oauth2/introspect` 相当の内部 API）で検証して
同じ形（`{ user, session }`）を返す。対象は tRPC コンテキスト、`/api/chat`、
`/api/chat/stop`、`/api/upload-attachment`、`/api/attachments/:id`。
ベータのゲート（`beta_access_required`）もこのセッションで判定する。

Bearer のリクエストは Cookie を持たないので、Better Auth の Origin チェックと
`guardMutationRequest` はそのまま通る。CSRF の前提も崩れない。

スコープは `chat`（読み書き）と `profile` から始め、課金や API キーの操作は許可しない。
Web の「設定 > セキュリティ」に、接続中のデスクトップクライアントの一覧と取り消しを追加する。

> 代替案: Better Auth の `bearer` プラグインと、device-auth を拡張したセッション発行。
> 実装は速いが、セッショントークンそのものを長期保存することになり、スコープも取り消しの単位も無い。
> oauthProvider が既に入っているので採らない。

### 4.2 版付きのネイティブ向け API `/api/client/v1/*`

tRPC は Web の内部 API で、superjson の形式も Rust から扱いにくい。ネイティブが使う範囲だけ、
REST の薄い層を用意する。中身は tRPC の `createCaller` を呼ぶだけにして、ロジックを二重に持たない。
入出力の zod スキーマは新パッケージ `@deniai/client-contract` に置き、
JSON Schema を出力して Rust 側の型を `typify` で生成する（`flixa-contract` と同じ運用）。

| メソッドとパス | 中身 |
| --- | --- |
| `GET /bootstrap` | ユーザー、プラン tier、ベータ可否、有効な機能（webSearch、memory など）、設定、使用量の概要、クライアントの最小対応版 |
| `GET /models` | プランで使えるモデル一覧（`getModelsForPlanTier` の結果）、既定モデル、能力フラグ、健全性 |
| `GET /chats?cursor=` | チャット一覧（ページング付き。今の `getChats` は全件） |
| `POST /chats` | `ensureChat` 相当 |
| `GET /chats/:id` | `getChatPage` 相当 |
| `GET /chats/:id/messages?before=` | `getOlderMessages` 相当 |
| `GET /chats/:id/status` | `getChatStatus` 相当 |
| `PATCH /chats/:id` | タイトル、ピン、モデル |
| `DELETE /chats/:id` | 削除 |
| `PUT /preferences/model` | `setPreferredModel` 相当 |

送信、停止、添付は既存の `/api/chat`、`/api/chat/stop`、`/api/upload-attachment` をそのまま使う。

全リクエストに `X-Deni-Client: desktop/<version> (<os>; <arch>)` を付ける。
サーバーは `bootstrap` で最小対応版を返し、それより古いクライアントには
更新を促す画面を出させる（必要なら 426 を返す）。

### 4.3 その他

- `/api/chat` の SSE パート型（`text`、`reasoning`、`source-url`、`step-start`、
  `tool-search`、`tool-browse`、`tool-questionnaire`、`message-metadata` の `pending`）と
  `[cite:N]` 引用記法を `client-contract` に文書化し、変えるときは契約側も更新する。
- 1.1 以降の候補: 生成の再開エンドポイント（SSE の再接続）、チャット一覧の差分取得（`updatedSince`）。

### 4.4 実装状況（段階 1、2026-11-12）

`deni-ai-new` の作業ツリーに実装した（未 commit）。4.1〜4.3 からの変更点も含めて記録する。

| 項目 | 実装 |
| --- | --- |
| スコープ | `@deniai/auth/oauth` の `CHAT_SCOPE`（`chat`）をプロバイダーのスコープに足した。既定の 4 つ（`openid` など）はそのまま |
| クライアント登録 | `pnpm --filter @deniai/web tools:register-oauth-client --native --name=... --redirect-uri=http://127.0.0.1/callback`。公開クライアント（`token_endpoint_auth_method: none`、`application_type: native`、PKCE 必須）で、スコープは `profile email offline_access chat` |
| `openid` を外した理由 | この構成の ID トークンはクライアントシークレットで HS256 署名するので、シークレットの無い公開クライアントには発行されない。ユーザー情報は `GET /bootstrap` から取る |
| Bearer の検証 | introspection ではなく、アプリ側で `oauth_access_token` を引く（`apps/web/src/lib/request-session.server.ts`）。トークンの保存形式（SHA-256 base64url）を `hashOAuthToken` として `@deniai/auth/oauth` に置き、プロバイダーの `storeTokens` にも同じ関数を渡しているので、プラグインの内部実装には依存しない。既定と同じ値なので発行済みトークンはそのまま使える |
| 受け付ける条件 | 未失効、未期限切れ、トークンに `chat` があり、かつ**クライアントの登録スコープにも `chat` がある**こと。登録スコープの無いクライアント（Deni Run）はどのスコープでも要求できてしまうため、後者で除外する。ゲストのトークンも拒否する |
| ブラウザのセッションとの関係 | トークンは発行時のブラウザのセッションに縛られない（セッションが消えると `session_id` が NULL になるだけ）。Web でサインアウトしてもデスクトップは使い続けられる |
| 対象のエンドポイント | `/api/client/v1/*`、`/api/chat`、`/api/chat/stop`、`/api/upload-attachment`、`/api/attachments/:id` とベータのゲート。**tRPC は対象外にした**（4.1 からの変更）。tRPC には課金や API キーの操作があり、Bearer を通すとスコープの意味が無くなるため。`/api/client/v1` が必要な tRPC の手続きだけを `createCaller` で呼ぶ |
| 合成するセッション | `{ session, user }` の形で、`session.id` は `oauth:<トークン行の id>`、セッショントークンは空、`activeOrganizationId` は null |
| `/api/client/v1` | 4.2 の表のとおり。catch-all ルート（`src/routes/api/client/v1/$.ts`）から `src/server/http/client-v1/router.ts` に振り分ける。エラーは常に `{ error, code, message }`。1 ユーザー毎分 300 リクエスト。チャット一覧のカーソルは前ページ最後のチャット id で、SQL 側でそのチャットの `updated_at` と比べる（マイクロ秒の精度を落とさないため） |
| 契約 | `packages/client-contract`（`@deniai/client-contract`）。zod スキーマと型、`schema/client-api-v1.json`（JSON Schema 2020-12）。オブジェクトは開いた形で出力するので、Rust 側は未知のフィールドを無視する型になる |
| 古いクライアント | `X-Deni-Client` が `DESKTOP_MIN_CLIENT_VERSION`（Web の環境変数、未設定なら無効）より古ければ 426 `client_update_required`。`GET /bootstrap` だけは `client.updateRequired: true` を付けて答える |
| トークンの寿命 | プラグインの既定のまま。アクセストークン 1 時間、リフレッシュトークン 30 日（使うたびに更新） |

ローカルの開発サーバー（ローカル DB）で、テスト用ユーザーとアクセストークンの行を作って確かめた。

- `bootstrap`、`models`、チャットの作成（2 回目も同じ結果）、一覧、更新（タイトル・ピン・モデル）、取得、状態、古いメッセージ、既定モデルの保存、削除（204）
- 認証情報なし、期限切れ、`chat` の無いトークン、登録スコープの無いクライアントのトークンは 401。存在しないチャットは 404、不正なモデルは 400
- `/api/chat`、`/api/chat/stop`、`/api/upload-attachment`、`/api/attachments/:id` は Bearer で認証を通る。tRPC は Bearer では 401 のまま
- authorize は任意ポートのループバックと PKCE で受け付けてログイン画面に進む。PKCE なし、外部のリダイレクト先は拒否される

まだ残っていること:

- ブラウザでログインしてからコードをトークンに交換する一連の流れは、人がサインインする必要があり未確認（トークンの発行はプラグインの処理）
- `beta.deniai.app` 用と本番用のクライアント登録（stable と canary で 1 つずつ）。本番 DB への書き込みなので、実施時に別途判断する
- Web の「設定 > セキュリティ」での接続中クライアントの一覧と取り消し（4.1 の最後の段落）
- `/api/chat` の SSE パート型と `[cite:N]` を `client-contract` に文書化する（4.3）

## 5. クライアントの機能（1.0）

### 5.1 画面

| 画面 | 内容 |
| --- | --- |
| サインイン | 「ブラウザでサインイン」ボタンと待機表示。ベータ未許可なら案内を出す |
| シェル | 藍フレームのサイドバー（New chat、検索、チャット一覧、ピン、アカウント）と紙シート |
| ホーム | 挨拶とコンポーザー |
| 会話 | 仮想化したメッセージリスト。ユーザーは右寄せの吹き出し、アシスタントは装飾なしの本文。推論は折りたたみ。検索・ブラウズのツールカード、ソース一覧、インライン引用。コードブロックはハイライトとコピー |
| コンポーザー | 複数行入力（IME 対応）、モデル選択、推論の強さ、Web 検索、添付（ドラッグ＆ドロップ、貼り付け）、送信と停止 |
| 検索 | ⌘K / Ctrl+K でチャット名を検索 |
| 設定 | 外観（テーマ、文字サイズ）、言語、デスクトップ（ログイン時起動、グローバルショートカット、閉じたらトレイ、通知）、更新チャネル、アカウント（サインアウト、Web の設定を開く） |
| About | 版、ビルド情報、チャネル |

### 5.2 Markdown と表示

- `gpui-component` の TextView で Markdown を描画する。ストリーミング中は差分ごとに全体を
  再パースせず、確定したブロックをキャッシュして末尾のブロックだけ更新する。
- 表、コード、リンクに対応する。数式（KaTeX）と Mermaid は 1.0 ではソースをコードとして表示し、
  「ブラウザで開く」を添える。
- リンクは常にシステムブラウザで開く。

### 5.3 デスクトップ機能（現行から移植）

| 機能 | 現行（Tauri） | 1.0 |
| --- | --- | --- |
| トレイ、閉じたらトレイ | `tray.rs` | `tray-icon` クレート |
| グローバルショートカット | `shortcut.rs` | `global-hotkey`。押すとクイック入力ウィンドウを出す |
| ログイン時起動 | `autostart.rs` | `auto-launch`（MSI アンインストール時の削除は継続） |
| 単一インスタンス | plugin | 名前付きパイプ / Unix ソケット。2 つ目の起動は既存ウィンドウを前面に出す |
| ウィンドウ位置の復元 | plugin | 設定ファイルに保存 |
| 通知 | plugin | 生成完了時、ウィンドウが非アクティブなら通知する（`/desktop` ページの「返信通知」） |
| アップデーター | plugin | 自前実装（第 6 章） |
| メニュー | `menu.rs` | macOS はネイティブメニュー、Windows / Linux はタイトルバーのメニュー |
| URL ガード | `url_guard.rs` | 不要（WebView が無い） |

### 5.4 状態と同期

- チャット一覧はウィンドウのフォーカス時、送信後、60 秒ごとに取り直す。
- 生成中に接続が切れたら `GET /chats/:id/status` を 1 秒ごとに見て、完了したら会話を取り直す。
- 1.0 ではローカルキャッシュを持たず、起動時に取得する。1.1 で SQLite に一覧と直近の会話を
  キャッシュし、オフラインでも閲覧できるようにする。

## 6. 配布と更新

### 6.1 既存ユーザーの移行

- バンドル ID（`app.deniai.desktop`、`app.deniai.desktop.canary`）、Windows のインストール先、
  MSI の UpgradeCode を引き継ぐ。Tauri が生成した UpgradeCode を確認し、新しい WiX
  テンプレートに固定値として書く。
- 最後の Tauri 版（0.5.x）を橋渡し版にする。その更新フィードが 1.0 のインストーラーを指すと、
  Tauri のアップデーターが 1.0 をインストールする。Tauri の更新は minisign 署名なので、
  1.0 の成果物も同じ鍵で署名する。
- v8 が `deniai.app` に切り替わっても、Tauri 版は v8 の Web を表示するだけで壊れない。
  そのため 1.0 の公開は v8 の切り替えと同時でなくてもよい。

### 6.2 1.0 以降の更新

- `deni-ai-desktop-updater` の `latest.json` 形式と minisign 公開鍵はそのまま使う。
- クライアントは `minisign-verify` で検証し、OS ごとに適用する（Windows は MSI / NSIS を起動、
  macOS は `.app.tar.gz` を展開して置き換え、Linux は AppImage を置き換える）。
- パッケージは `cargo-packager` で作る（MSI、NSIS、DMG、AppImage、deb、rpm）。
  コード署名の方針は `CODE_SIGNING_POLICY.md` のまま。
- 最初に作るのは Windows x64 の NSIS だけ（2026-12-24、`native/packaging/`、
  `release-native-canary.yml`）。残りの OS と MSI は 1.0 までに決める。Tauri 版の MSI で
  入れた人の移行（UpgradeCode）は、stable を出す前に要る。
- インストーラーは起動中のアプリを実行ファイル名で探して閉じる。canary と stable が互いを
  閉じないよう、名前を分ける（`deni-ai-desktop-canary.exe` と、Tauri 版と同じ
  `deni-ai-desktop.exe`）。

### 6.3 チャネルと接続先

| チャネル | バンドル ID | 既定の接続先 |
| --- | --- | --- |
| canary | `app.deniai.desktop.canary` | `https://deniai.app` |
| stable | `app.deniai.desktop` | `https://deniai.app` |

接続先はビルド時の既定値と、開発用の環境変数 `DENI_AI_BASE_URL` で決める（v8 が
`deniai.app` に移ったので、`beta.deniai.app` は使わない）。

更新のチャネルはアプリごとに決まり、設定では変えられない。canary と stable は別のアプリとして
並んで入るため、一方からもう一方へは更新できない。canary の成果物はフィードに
`canary-windows-x86_64` という専用のキーで載せる。同じ canary フィードを読む Tauri 版が、
自分の更新として取り込まないようにするため。

## 7. 進め方

| 段階 | 期間の目安 | 内容 | 完了条件 |
| --- | --- | --- | --- |
| 0. スパイク | 2 週 | GPUI + gpui-component の最小アプリを 3 OS で動かす。日本語 IME、ストリーミング Markdown の性能、スクリーンリーダー、`cargo-packager` の成果物、Tauri からの更新の受け渡し | 第 8 章のリスクに結論が出ている |
| 1. バックエンド | 2〜3 週 | 4.1 の OAuth と `getRequestSession`、4.2 の `/api/client/v1`、`@deniai/client-contract` | `beta.deniai.app` で Bearer による送信と一覧取得ができる |
| 2. クライアント MVP | 8〜10 週 | 第 5 章の画面、デスクトップ機能、更新 | 社内で日常利用できる |
| 3. canary | 2〜4 週 | v8 ベータ利用者に canary を配る | 致命的な不具合が無い |
| 4. 1.0 | v8 公開時 | 橋渡しの 0.5.x を出し、stable を 1.0 にする | 既存ユーザーが自動更新で移行する |

期間は 1 人で進める場合の目安。

## 8. リスクと確認事項

| リスク | 影響 | 対策 |
| --- | --- | --- |
| 日本語 IME（変換中の表示、候補ウィンドウの位置、確定） | 主要ユーザーの入力に直結する | スパイクで 3 OS（MS-IME、ことえり / 日本語入力、fcitx5 / ibus）を確認する |
| アクセシビリティ（GPUI のスクリーンリーダー対応） | Web 版より後退する可能性がある | スパイクで NVDA と VoiceOver を確認する。不足するなら 1.0 の既知の制限として明記する |
| GPUI と gpui-component の破壊的変更 | 更新のたびに改修が要る | リビジョン固定。更新は四半期ごとにまとめて行う |
| Linux（Wayland / X11、arm64）の差 | サポート負荷 | 1.0 は x64 の AppImage と deb を正式、arm64 はベータ扱いにするか決める |
| 長い会話の描画性能 | スクロールのもたつき | 仮想化リストと、確定ブロックのレイアウトのキャッシュ |
| 内部 API への依存 | Web の変更でクライアントが壊れる | `/api/client/v1` と契約パッケージ、版のヘッダーで分離する |
| 数式や Mermaid が描画できない | Web との差 | 1.0 ではソース表示とブラウザへの導線。需要を見て対応する |

## 9. 未決事項

1. Linux arm64 を 1.0 の正式対象に含めるか
2. クイック入力ウィンドウ（グローバルショートカットで出す小さなコンポーザー）を 1.0 に入れるか
3. プロジェクト（`projects.*`）の閲覧を 1.0 に入れるか
4. 1.1 のオフラインキャッシュをどこまで持つか（一覧だけか、会話本文までか）

## 10. スパイクの結果

`spike/gpui-shell/` に段階 0 のプロトタイプを置いた。返答は台本で、ネットワークには出ない。
以下は 2026-11-12 に Windows 11 x64 で確かめた結果。

### 10.1 確認できたこと

| 項目 | 結果 |
| --- | --- |
| 依存 | `gpui-kit = "=0.9.1"` の 1 つで足りる。Rust 1.99.1 で警告なしにビルドでき、clippy も通る。初回ビルドは約 5 分、以降の差分は 7 秒前後 |
| 実行ファイル | release で約 25 MB（Lucide は使う分だけ同梱） |
| 起動とメモリ | ウィンドウが出るまで 100 ms 未満。会話 6 件で working set 約 69 MB、1,000 件（Markdown の返答 500 件）で約 156 MB、読み込みは 310 ms |
| ストリーミング Markdown | パースは TextView がバックグラウンドで増分に行う。1 チャンクあたりの UI スレッド側の更新は平均 19 µs、最大 1.1 ms（158 チャンク） |
| 表示 | 見出し、リスト、インラインコード、コードブロック（言語ラベル付き）、表、引用、リンク、`[cite:N]` を変換したリンク、出典チップ、推論の折りたたみ |
| 日本語の表示 | フォントを指定しなくても、DirectWrite のフォールバックで日本語が Yu Gothic UI 系で描画される |
| テーマ | Aizome の OKLCH トークンをビルド時に hex に変換した gpui-kit テーマ（`tools/gen-theme.mjs`）で、ライトとダークの両方を再現できた。OS の外観にも追従する |
| レイアウト | 藍のフレーム、左上 18 px 角丸の紙シート、46rem の読み取りカラム、浮いたコンポーザー、右寄せのユーザー吹き出しを GPUI で組める |
| タイトルバー | gpui-kit の `TitleBar` が Windows のキャプションボタンを描き、最大化ボタンを `WindowControlArea::Max`（スナップレイアウトの対象）として返す。現行の `snap_layout.rs` は不要になる見込み |
| コンポーザー | Enter で送信、Shift+Enter で改行（gpui-kit の UI 統合テストで確かめられている挙動）。送信中は停止ボタンに切り替わる |
| アクセシビリティ | UI Automation のツリーが出ている。サイドバーのチャット（TreeItem）、コンポーザー（Edit）、ボタンは読める。アイコンだけのボタンは `accessibility_label` を付ければ名前が出る |

### 10.2 見つかった問題と対応

| 問題 | 対応 |
| --- | --- |
| 会話本文（TextView）が UI Automation のツリーに出ない。スクリーンリーダーで返答を読めない可能性が高い | NVDA で実際に確かめる。読めなければ、メッセージ行に本文をテキストとして持つ名前付き要素を足すか、gpui-kit に報告する。1.0 の阻害要因になりうる |
| 自前の `div` で作った行（サイドバーの「新しいチャット」など）はツリーに出ない | 既存のボタンやメニュー部品を使うか、役割と名前を明示する |
| Inter と JetBrains Mono はこのマシンに無かった | 公式リリース（Inter 4.1、JetBrains Mono 2.304、SIL OFL 1.1）の静的 TTF を同梱し、起動時に `add_fonts` で登録した（Inter 5 ウェイト、Inter Display SemiBold、JetBrains Mono 2 ウェイトで約 3 MB）。日本語は DirectWrite の代替フォント（Yu Gothic UI 系）で、Web 版の Windows での表示と同じになる |
| Inter の字形が Web と違って見えた | Web の CSS は `cv11`（一筆書きの a）と `ss01`（開いた数字）を指定しているが、Web が読み込む fontsource の Inter Variable では効いておらず、実際は二階建ての a と閉じた数字で表示されている。ネイティブ版も指定を外して合わせた。あわせて ClearType をやめ、Web と同じグレースケール描画にした（`set_text_rendering_mode`） |
| 文字が縦長に見えた | 3 つの原因が重なっていた。(1) gpui-kit はテーマの `font.size` を rem にするので、15 にしていたせいで `text_sm` が 13.1px になっていた。16 に戻し、チャット本文だけ 15px（行間 1.625）にした。(2) 日本語の代替を Windows 任せにすると、かなの細い Yu Gothic UI が選ばれる。Web と同じ順（Hiragino Sans → Noto Sans JP → Yu Gothic UI）を `FontFallbacks` で指定し、Windows 11 標準の Noto Sans JP で描くようにした。(3) 静的 TTF のヒンティングで、14px の大文字の高さ 10.2px が 11px に切り上げられていた。GPUI は DirectWrite の推奨モードに従うので、フォントの `gasp` 表を「格子合わせなし」に書き換えた（`tools/patch-gasp.mjs`）。これで大文字の高さ・行幅・日本語の行幅が Web と 1〜2px 以内で一致した |
| 字間と線の濃さ | GPUI（gpui-kit、gpui-fast を含む）には字間の指定が無い。1 行の文字列なら、整形したグリフを字間分ずらして 1 つずつ描く自前の要素（`src/tracked_text.rs`）で再現でき、ホームの見出し（`-0.035em`）に使った。本文（TextView、入力欄）には使えないが、Web の `-0.006em` は 14px で 0.1px 未満なので差は出ない。線は Chrome の方がわずかに濃い。グレースケールのコントラストは Windows の DirectWrite の設定から読まれ、アプリからは変えられない |
| 行の高さ | GPUI の `text_sm` などは文字サイズだけを変え、行の高さは既定（約 1.618 倍）のまま。Tailwind の `text-sm`（20px）・`text-xs`（16px）に合わせて行の高さも指定した。これでモデルと推論の強さのセレクターがどちらも Web と同じ 32px になった |
| 角丸の中身がはみ出す | GPUI の `overflow_hidden` は矩形で切り抜くだけで、角丸の形では切らない。シートのヘッダーが背景色で角まで塗り、上の角が四角く見えていた。背景を塗る子要素は自分でも同じ角丸を持つ必要がある。ヘッダーに 18px の角丸を付け、ウィンドウ操作ボタン（ホバーで塗りつぶす）は上 4px・右 8px 内側に寄せて角丸の内側に収めた |

### 10.3 まだ確かめていないこと

人の操作が要るものと、Windows 以外の OS。結果はここに追記する。

- 日本語 IME（MS-IME）: 候補ウィンドウの位置、変換中の Enter が送信にならないこと
- NVDA / ナレーター: サイドバー、コンポーザー、会話本文の読み上げ（10.2 の 1 行目）
- 1,000 件の会話をホイールとトラックパッドでスクロールしたときの滑らかさ
- 最大化ボタンにホバーしたときのスナップレイアウト
- macOS（ことえり / 日本語入力、VoiceOver）と Linux（fcitx5 / ibus、Wayland / X11）
- `cargo-packager` の成果物と、Tauri のアップデーターからの受け渡し

## 11. クライアントの実装状況（段階 2、2026-11-12）

本番用のコードは `native/` の Cargo ワークスペースに置いた（`src-tauri` とは別。Tauri 版はそのまま出し続けられる）。3.1 の構成のうち `deni-api`、`deni-auth`、`app`（バイナリ名 `deni-ai`）を作った。手順は `native/README.md`。

### 11.1 最初の縦切り

サインインから送信までの一本道を通した。

| 段階 | 実装 |
| --- | --- |
| サインイン | `deni-auth`。PKCE（S256）、`127.0.0.1` の空きポートで待ち受け、システムブラウザで `/api/auth/oauth2/authorize` を開く。コールバックで `state` を確かめ、`/api/auth/oauth2/token` で交換する。トークンは OS のキーチェーン（`app.deniai.desktop`、接続先ごとに 1 件）に保存し、期限の 60 秒前に更新する。401 が返ったら 1 回だけ更新して再送し、だめならサインイン画面に戻す |
| 起動時 | キーチェーンから復元し、`bootstrap`・`models`・`chats` を並行して読む。ベータ未招待（`beta_access_required`）は案内を出す |
| 一覧と会話 | サイドバーは `/api/client/v1/chats` を Web と同じ区分（ピン留め・今日・昨日・今週・今月・過去）で並べる。開くと `/chats/:id` の `UIMessage` を本文・推論・出典に分けて表示する |
| 送信 | 新しいチャットはクライアントで UUID を作り `POST /chats` してから、`/api/chat` に新しい 1 通だけを送る（サーバーが保存済みの会話に継ぎ足す）。返答は SSE を `deni-api` が読み、本文・推論・出典を組み立てて流し込む。`finish` で完了表示にし、ストリームの最後まで読んでから一覧を取り直す（タイトルはストリームが閉じる前に付く） |
| 停止 | `/api/chat/stop`。サーバーが `abort` でストリームを閉じる |
| 非同期 | ネットワークは tokio のランタイム（2 スレッド）で動かし、結果を GPUI のタスクに戻す |

### 11.2 確かめたこと

ローカルの v8（`localhost:3000`）と、シードしたテスト用アカウントで確かめた。

- サインイン: 確認用プログラム（`deni-auth` の `sign_in`、URL を表示するだけで処理はアプリと同じ）で、ブラウザでの承認 → ループバック → トークン交換 → `bootstrap` 200 → 更新（リフレッシュトークンもローテーションされる）まで通った
- アプリ: キーチェーンから復元して起動し、名前入りの挨拶と空の一覧を表示した。送信（Web 検索あり）で推論中の表示 → 本文のストリーミング → 完了 → タイトル付きで一覧に追加、まで通った。保存済みの会話を開いて表示できた
- 2 通目: 既存のチャットに新しい 1 通だけを送ると、保存件数が 2 から 4 に増えた（サーバーの継ぎ足し）
- ストリームの速さ: 一言の返答で、送信から `finish` まで 1.4 秒、ストリームの終わりまで 2.1 秒。Web 検索ありでは検索の分だけ `finish` が遅れる
- テスト: `deni-api` 7 件（SSE の分割・UTF-8 の切れ目・CRLF・未知のチャンク・組み立て・引用）、`deni-auth` 5 件（RFC 7636 の検証値・ループバック・URL・期限）

### 11.3 1.0 の主な機能

縦切りのあとに足した機能。`desktop-shell` クレート（トレイ、グローバルショートカット、自動起動、単一インスタンス、通知、更新、設定の保存）は GPUI に依存しない。

| 機能 | 実装 |
| --- | --- |
| モデルと推論の強さ | 入力欄の下のピッカー。モデルは提供元ごとに並べ、おすすめを示す。選ぶと `PUT /preferences/model` で既定モデルを保存し、開いているチャットのモデルも更新する。推論の強さはモデルが受け付ける値だけを出し、切り替えたモデルが受け付けない値は高 → 中 → 先頭の順で寄せる |
| 検索ツール | `tool-search` と `tool-browse` のパーツ（保存済みとストリームの両方）を思考プロセスの手順として出す（「検索中…」「n 件見つかりました」とクエリ・ホストのチップ、「ページを開きました」）。検索結果の `id` を `[cite:N]` の引用先とし、ソース一覧にも加える |
| 古いメッセージ | 一番上までスクロールすると `/chats/:id/messages?before=` で前のページを読み、位置を保ったまま先頭に足す |
| チャット検索 | Ctrl+K のダイアログ。読み込み済みの一覧をタイトルで絞り込む |
| チャットの操作 | サイドバーの右クリックメニューからピン留め・名前の変更（ダイアログ）・削除（確認ダイアログ）。`PATCH` / `DELETE /chats/:id` |
| 添付 | ＋ボタンのファイル選択とドラッグ＆ドロップ。`/api/upload-attachment` に multipart で送り、送信時に `file` パーツとして付ける。会話では添付をチップで出す |
| 設定 | Ctrl+, のダイアログ。テーマ（システム・ライト・ダーク）、ログイン時に起動、閉じたらトレイに格納、グローバルショートカット（既定 Ctrl+Shift+Space）、返信の通知、更新チャネルと手動確認、アカウント（Web の設定を開く・サインアウト）。プランや請求などは Web に任せる |
| トレイ | 開く・新しいチャット・ログイン時に起動・終了。閉じたらトレイに格納が有効なら、閉じるボタンでウィンドウを隠す |
| 単一インスタンス | 2 つ目の起動は既存のウィンドウを前に出して終わる。フレーバー（安定版・カナリア）ごとに別 |
| 通知 | ウィンドウが前面にないときに返信が終わったら通知する |
| 自動更新 | 起動 15 秒後と 6 時間ごとに `https://desktop-updater.deniai.app/{stable,canary}/latest.json` を確かめ、minisign の署名を検証してからインストーラーを起動する。1.0.0 未満のフィード（Tauri 版）は無視する |

### 11.4 確かめたこと

- カナリアのフレーバーで別の設定・パイプ・target にビルドし、安定版のインスタンスと並べて動かした（`DENI_AI_PROFILE=trial` でテスト用アカウントを別のキーチェーン項目に置いた）
- 画面: モデルメニュー、推論の強さメニュー、設定ダイアログ、チャット検索ダイアログを表示した
- 検索付きの送信: ツールの手順 → 本文のストリーミング → 引用チップ（ホスト名）→ タイトル生成 → 「ソース（10）」まで通った。保存済みの会話を開くと、検索ステップ・結果のホストのチップ・ソース一覧が出た
- ショートカットの競合: 安定版が Ctrl+Shift+Space を持っている状態で、カナリアの設定に「ほかのアプリが使用中です」と出た
- アプリの「ブラウザでサインイン」ボタンからのサインイン
- テスト: `deni-api` 10 件、`deni-auth` 5 件、`desktop-shell` 14 件（実際の MSI のダウンロードと HKCU の Run キーを書き換える 2 件は ignored）。clippy の警告なし

### 11.5 まだ確かめていないこと

- クリックが要る操作: 名前の変更・ピン留め・削除、添付（ファイル選択とドロップ）、古いメッセージの読み込み、停止ボタン、サインアウト
- トレイのメニュー、閉じたらトレイに格納、グローバルショートカットでの開閉、自動起動の登録、通知の表示、更新のダウンロードとインストール
- 長時間使ったときのトークン更新
- macOS と Linux でのビルドと動作、配布物（`cargo-packager`）、Tauri 版からの移行

## 12. Web と同じ画面にする（段階 3、2026-12-24）

画面の見た目と機能を `deni-ai-new` の `apps/web` にそろえた。Web のスクリーンショットと並べて位置・色・文字を合わせている。

### 12.1 そろえたもの

| 範囲 | 実装 |
| --- | --- |
| 見た目の元 | 色・角丸・影のトークン（6 種のカラーテーマ × ライト / ダーク）と日本語の文言は、Web のソースから生成する（`tools/gen-*.mjs`）。字間は GPUI にないため、フォント側に組み込む（`tools/patch-fonts.mjs`） |
| シェル | フォルダ、ピン留め、幅の変更、チャット / Run の切り替え、お知らせの帯、アカウントメニュー、チャット検索 |
| 会話 | 表（コピー・保存・拡大）、コードの色分け（`syntect`）、` ```ui ` の 12 種のブロック（グラフ、計算機、チェックリスト、フォーム、クイズなど）、質問フォーム、引用、再生成、読み上げ、書き出し |
| 画面 | Compare、プロジェクト、外観、パーソナライズ、プロジェクト設定、デスクトップアプリの設定 |
| Run | チームメイト、グループ、承認、コンピューター、スキル、ルーティン、通知、設定。いまは閲覧専用（12.4） |
| サーバー | `/api/client/v1` に、プロジェクト・パーソナライズ・Compare・使用量・Run（`NATIVE_RUN_RESOURCES`）を足した（`packages/client-contract`） |

### 12.2 Web と違うところ

- WebView を持たないため、React のプレビュー、Mermaid、KaTeX、コンピューターのライブ表示は出さない。HTML のプレビューはブラウザで開く。
- 読み上げは OS の音声を使う（Windows は WinRT、macOS は `say`、Linux は `spd-say`）。Windows の音声入力は Microsoft のオンライン音声認識を使う。
- Deni One は Web でも既定でオフの開発中の機能なので、入れていない。
- 回答の中のブロックは、文章が短くても列の幅いっぱいに広げる。
- 動きは `src/motion.rs` にまとめ、長さと曲線を Web にそろえた（メニュー・ダイアログ 100ms、開閉 150ms、サイドバー 200ms）。GPUI は要素のまとまりを拡大縮小できないため、Web の 95% からの拡大は省き、フェードと 8px の移動だけにする。ボタンにポインターを重ねたときの色は、移り変わらずすぐ変わる。OS で動きを減らす設定にしていれば動かさない。

### 12.3 まだ確かめていないこと

- macOS と Linux でのビルドと動作（読み上げ・音声入力を含む）
- 本番のサーバーと実際のモデル（確認はローカルのサーバーと模擬のモデル API で行った）
- 段階 2 の 11.5 に残っている項目のうち、トレイ、自動起動、更新のダウンロードとインストール

### 12.4 Run の提供終了

Deni Run は 2026-12-14 から読み取り専用で、2026-12-31 に終了する。アプリはサーバーの設定に従い、日付では切り替えない。

| サーバーの設定 | bootstrap | アプリ |
| --- | --- | --- |
| `RUN_READ_ONLY=true` | `features.runReadOnly` | 入力欄から送れない。Run のページの上に終了のお知らせを固定で出す。会話の閲覧とワークスペースの zip のダウンロードはできる。ほかの変更はサーバーが 403 `run_read_only` で断り、その旨を表示する（ボタンが残るのは Web と同じ） |
| `RUN_ENABLED=false` | `features.run` が `false` | 「チャット / Run」の切り替えを出さない。Run を開いていたらホームに戻す |

Run を開くたびに bootstrap を取り直すので、起動したままのアプリにも反映される。終了後は `crates/app/src/run/` と `deni-api/src/run.rs` を削除できる。

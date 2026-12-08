//! Scripted conversation data. The real client gets these from
//! `/api/client/v1` and the `/api/chat` UI message stream.

use gpui_kit::SharedString;

/// Sidebar sections, in the order the web app shows them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChatGroup {
    Pinned,
    Today,
    Yesterday,
    ThisWeek,
}

impl ChatGroup {
    pub const ALL: [ChatGroup; 4] = [Self::Pinned, Self::Today, Self::Yesterday, Self::ThisWeek];

    pub fn label(self) -> &'static str {
        match self {
            Self::Pinned => "ピン留め済み",
            Self::Today => "今日",
            Self::Yesterday => "昨日",
            Self::ThisWeek => "今週",
        }
    }
}

#[derive(Clone)]
pub struct ChatSummary {
    pub id: u64,
    pub title: SharedString,
    pub group: ChatGroup,
}

pub fn sample_chats() -> Vec<ChatSummary> {
    use ChatGroup::*;
    [
        ("ネイティブ版デスクトップの設計", Pinned),
        ("GPUI でチャットアプリを作るときの注意点", Today),
        ("Rust の非同期ランタイム比較", Today),
        ("週末の京都旅行プラン", Yesterday),
        ("Postgres のインデックス設計", Yesterday),
        ("Explain OAuth 2.1 with PKCE", ThisWeek),
        ("日本語 IME の確定タイミング", ThisWeek),
        ("Tailwind v4 migration notes", ThisWeek),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (title, group))| ChatSummary {
        id: index as u64 + 1,
        title: title.into(),
        group,
    })
    .collect()
}

pub const PROMPTS: &[&str] = &[
    "GPUI でチャットアプリを作るときの注意点を教えて",
    "Show me a Rust example of parsing an SSE stream",
    "IME の変換中に Enter を押したら送信されないようにしたい",
];

pub const REASONING: &str = "ユーザーはネイティブ UI でのチャット実装の注意点を知りたい。\
ストリーミング中の再描画、仮想化リスト、IME、アクセシビリティの 4 点に絞って答える。";

/// A reply that exercises the Markdown features the chat view needs:
/// headings, lists, inline code, a fenced code block, a table, a quote,
/// links, and the `[cite:N]` citation markers that the server emits.
pub const REPLY: &str = r#"## ストリーミング表示で気をつけること

GPUI はフレームごとに要素ツリーを組み立て直すので、**差分ごとに全文を再パースしない**ことが大事です[cite:1]。
確定したブロックはキャッシュし、末尾のブロックだけを更新します。

1. メッセージ一覧は仮想化する（`MessageScroller` / `ListState`）
2. 伸びている行だけ `remeasure_items` で測り直す
3. 末尾追従は、ユーザーが上にスクロールしたら止める

### SSE を読む最小の例

```rust
use futures::StreamExt;

async fn read_events(resp: reqwest::Response) -> anyhow::Result<()> {
    let mut buf = String::new();
    let mut body = resp.bytes_stream();
    while let Some(chunk) = body.next().await {
        buf.push_str(std::str::from_utf8(&chunk?)?);
        while let Some(end) = buf.find("\n\n") {
            let event: String = buf.drain(..end + 2).collect();
            if let Some(data) = event.strip_prefix("data: ") {
                println!("part: {}", data.trim_end());
            }
        }
    }
    Ok(())
}
```

| 項目 | Web (Tauri) | ネイティブ (GPUI) |
| --- | --- | --- |
| 起動 | WebView の初期化を待つ | ウィンドウを直接描画 |
| メモリ | WebView2 のプロセス群 | 単一プロセス |
| IME | ブラウザ任せ | プラットフォーム層で実装 |

> 日本語の入力では、変換中の Enter は**確定**であって送信ではありません。

English text mixes in naturally as well — for example, the
[RFC 8252](https://www.rfc-editor.org/rfc/rfc8252) loopback flow is what the
desktop sign-in will use[cite:2].
"#;

pub struct SourceLink {
    pub title: &'static str,
    pub host: &'static str,
    pub url: &'static str,
}

pub const SOURCES: &[SourceLink] = &[
    SourceLink {
        title: "GPUI Kit — MessageScroller",
        host: "gpui-kit.com",
        url: "https://gpui-kit.com/component/message-scroller",
    },
    SourceLink {
        title: "RFC 8252: OAuth 2.0 for Native Apps",
        host: "rfc-editor.org",
        url: "https://www.rfc-editor.org/rfc/rfc8252",
    },
];

/// Splits `text` into chunks of 3–14 characters, the way tokens arrive from
/// the model, without pulling in a random number generator.
pub fn chunks(text: &str) -> Vec<String> {
    const SIZES: [usize; 7] = [3, 9, 5, 14, 7, 4, 11];
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    let mut step = 0;
    while start < chars.len() {
        let end = (start + SIZES[step % SIZES.len()]).min(chars.len());
        out.push(chars[start..end].iter().collect());
        start = end;
        step += 1;
    }
    out
}

/// Rewrites `[cite:N]` markers as links whose text is the source's host in
/// inline code, which the chat view styles like the web app's citation pill.
pub fn render_citations(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut rest = markdown;
    while let Some(start) = rest.find("[cite:") {
        out.push_str(&rest[..start]);
        let after = &rest[start + "[cite:".len()..];
        match after.find(']') {
            Some(end) if after[..end].chars().all(|c| c.is_ascii_digit()) && end > 0 => {
                let n = &after[..end];
                let index: usize = n.parse().unwrap_or(0);
                let (host, url) = SOURCES
                    .get(index.wrapping_sub(1))
                    .map(|source| (source.host, source.url))
                    .unwrap_or((n, "#"));
                out.push_str(&format!(" [`{host}`]({url})"));
                rest = &after[end + 1..];
            }
            _ => {
                // An incomplete marker at the end of a streamed chunk: hold it back
                // until the closing bracket arrives.
                if after.find(']').is_none() {
                    return out;
                }
                out.push_str("[cite:");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_round_trip() {
        assert_eq!(chunks(REPLY).concat(), REPLY);
    }

    #[test]
    fn citations_become_links() {
        let out = render_citations("a[cite:2] b");
        assert_eq!(
            out,
            "a [`rfc-editor.org`](https://www.rfc-editor.org/rfc/rfc8252) b"
        );
    }

    #[test]
    fn partial_citation_is_held_back() {
        assert_eq!(render_citations("text [cite:1"), "text ");
    }
}

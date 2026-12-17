//! The one-line preview of a thread's latest reply shown under the thread
//! root. Agents reply in Markdown, and rendering that as HTML in a two-line
//! box can leave only a list bullet ("ann1-claude: •"), so text replies are
//! reduced to their first readable line of plain text. The rooms list's
//! latest-message preview uses the same reduction.

use std::borrow::Cow;
use matrix_sdk::ruma::{events::{room::message::MessageType, AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent}, serde::Raw, UserId};
use matrix_sdk_ui::timeline::{MsgLikeKind, TimelineItemContent};
use crate::{event_preview::{text_preview_of_message, text_preview_of_timeline_item}, utils};

/// Longest preview kept, in characters, before an ellipsis.
const MAX_PREVIEW_CHARS: usize = 120;

/// The HTML preview (`<b>sender</b>: text`) of a latest reply with `msgtype`.
pub fn preview_of_message(msgtype: &MessageType, sender_id: &UserId, sender_name: &str) -> String {
    match escaped_plain_line(msgtype, sender_id) {
        Some(line) => format!("<b>{}</b>: {}", htmlize::escape_text(sender_name), line),
        None => {
            let html = text_preview_of_message(msgtype, sender_id, sender_name).format_with(sender_name, true);
            match utils::replace_linebreaks_separators(&html, true) {
                Cow::Borrowed(_) => html,
                Cow::Owned(replaced) => replaced,
            }
        }
    }
}

/// The body of a text or notice message without an agent's usage footer;
/// `None` for other message types.
fn answer_body<'a>(msgtype: &'a MessageType, sender_id: &UserId) -> Option<&'a str> {
    let (body, formatted) = match msgtype {
        MessageType::Text(text) => (text.body.as_str(), text.formatted.is_some()),
        MessageType::Notice(notice) => (notice.body.as_str(), notice.formatted.is_some()),
        _ => return None,
    };
    let usage = crate::shared::agent_usage::parse_usage(sender_id.localpart(), body, formatted);
    Some(usage.map_or(body, |u| u.answer))
}

/// The first readable line of a text or notice message, HTML-escaped.
fn escaped_plain_line(msgtype: &MessageType, sender_id: &UserId) -> Option<String> {
    reply_quote_line(msgtype, sender_id).map(|line| htmlize::escape_text(&line).into_owned())
}

/// The one-line plain text of a quoted (replied-to) text or notice message,
/// without an agent's usage footer; `None` for other message types.
pub fn reply_quote_line(msgtype: &MessageType, sender_id: &UserId) -> Option<String> {
    let line = first_plain_line(answer_body(msgtype, sender_id)?);
    (!line.is_empty()).then_some(line)
}

/// The rooms-list preview of a room's latest event: the HTML text shown with
/// the sender, and the sender-less body used by the direct-chat list.
pub fn latest_event_preview(content: &TimelineItemContent, sender_id: &UserId, sender_name: &str) -> (String, Option<String>) {
    let line = match content {
        TimelineItemContent::MsgLike(msg_like) => match &msg_like.kind {
            MsgLikeKind::Message(msg) => escaped_plain_line(msg.msgtype(), sender_id),
            _ => None,
        },
        _ => None,
    };
    if let Some(line) = line {
        return (format!("<b>{}</b>: {}", htmlize::escape_text(sender_name), line), Some(line));
    }
    let preview = text_preview_of_timeline_item(content, sender_id, sender_name);
    let direct = preview.direct_message_body().map(str::to_owned);
    (preview.format_with(sender_name, true), direct)
}

/// The preview of a raw latest-reply event, if it is a room message.
pub fn preview_of_raw_event(raw: &Raw<AnySyncTimelineEvent>, sender_name: &str) -> Option<String> {
    match raw.deserialize().ok()? {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(SyncMessageLikeEvent::Original(ev))) =>
            Some(preview_of_message(&ev.content.msgtype, &ev.sender, sender_name)),
        _ => None,
    }
}

/// The first non-empty line of Markdown `body` as plain text, with block
/// markers (headings, quotes, list bullets, task boxes) and inline markup
/// removed, truncated with an ellipsis.
pub fn first_plain_line(body: &str) -> String {
    let line = body.lines()
        .map(|line| strip_inline(strip_block_markers(line.trim())))
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    truncate(&line)
}

fn strip_block_markers(mut line: &str) -> &str {
    if line.starts_with("```") || line.chars().all(|c| matches!(c, '-' | '*' | '_' | '=' | '•' | ' ')) {
        return "";
    }
    loop {
        let before = line;
        line = strip_heading_marker(line).trim_start_matches('>').trim_start();
        for bullet in ["- ", "* ", "+ ", "• "] {
            line = line.strip_prefix(bullet).unwrap_or(line);
        }
        line = strip_ordered_marker(line);
        for task in ["[ ] ", "[x] ", "[X] "] {
            line = line.strip_prefix(task).unwrap_or(line);
        }
        if line == before { return line.trim(); }
    }
}

/// Whether `rest`, the text after a block marker, starts a block: the marker
/// is followed by whitespace or ends the line.
fn ends_marker(rest: &str) -> bool {
    rest.chars().next().is_none_or(char::is_whitespace)
}

/// Removes an ATX heading marker: 1–6 `#` followed by whitespace or the end of
/// the line. `#424 fixed` and `#hashtag` are text, not headings.
fn strip_heading_marker(line: &str) -> &str {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && ends_marker(&line[hashes..]) { line[hashes..].trim_start() } else { line }
}

/// Removes an ordered-list marker: 1–9 digits, then `.` or `)`, then
/// whitespace or the end of the line. `3.14` and `2026.12` are text.
fn strip_ordered_marker(line: &str) -> &str {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) && line[digits..].starts_with(['.', ')']) && ends_marker(&line[digits + 1..]) {
        line[digits + 1..].trim_start()
    } else {
        line
    }
}

/// Renders one Markdown line as plain text with pulldown-cmark: emphasis,
/// code and strike markers go, backslash escapes are resolved (`\-` → `-`),
/// links and images keep only their text, code spans stay verbatim, and HTML
/// tags are dropped (a `<br>` becomes a space) instead of shown as text.
fn strip_inline(line: &str) -> String {
    use pulldown_cmark::{Event, Options, Parser};
    let mut out = String::new();
    for event in Parser::new_ext(line, Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS) {
        match event {
            Event::Text(t) | Event::Code(t) => out.push_str(&t),
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            Event::InlineHtml(tag) if tag.get(..3).is_some_and(|t| t.eq_ignore_ascii_case("<br")) => out.push(' '),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate(line: &str) -> String {
    if line.chars().count() <= MAX_PREVIEW_CHARS { return line.to_owned(); }
    let kept: String = line.chars().take(MAX_PREVIEW_CHARS - 1).collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::user_id;

    #[test]
    fn a_bullet_list_reply_previews_its_first_item_not_a_lone_bullet() {
        let body = "- **Checked** the `build` config\n- Fixed [two tests](https://x.test)\n";
        let msg = MessageType::text_markdown(body);
        let preview = preview_of_message(&msg, user_id!("@ann1-claude:s"), "ann1-claude");
        assert_eq!(preview, "<b>ann1-claude</b>: Checked the build config");
    }

    #[test]
    fn markdown_blocks_are_stripped_to_readable_text() {
        assert_eq!(first_plain_line("\n\n## Summary\n"), "Summary");
        assert_eq!(first_plain_line("```rust\nlet x = 1;\n```"), "let x = 1;");
        assert_eq!(first_plain_line("---\n> 1. [x] ~~done~~ ![logo](a.png) ok"), "done logo ok");
        assert_eq!(first_plain_line("-\n•\n* \nreal text"), "real text");
        assert_eq!(first_plain_line("snake_case_name stays"), "snake_case_name stays");
    }

    #[test]
    fn long_lines_end_in_an_ellipsis() {
        let line = first_plain_line(&"word ".repeat(60));
        assert!(line.ends_with('…'));
        assert!(line.chars().count() <= MAX_PREVIEW_CHARS);
    }

    #[test]
    fn rooms_list_and_reply_quote_lines_skip_a_lone_bullet() {
        let alice = user_id!("@alice:s");
        let msg = MessageType::text_markdown("- <b>Done</b> & checked\n- second\n");
        assert_eq!(escaped_plain_line(&msg, alice).as_deref(), Some("Done &amp; checked"));
        assert_eq!(escaped_plain_line(&MessageType::text_plain("-\n•\n"), alice), None);
    }

    #[test]
    fn decimals_years_and_issue_numbers_are_not_block_markers() {
        assert_eq!(first_plain_line("3.14 is pi"), "3.14 is pi");
        assert_eq!(first_plain_line("2026.12 release"), "2026.12 release");
        assert_eq!(first_plain_line("#424 fixed"), "#424 fixed");
        assert_eq!(first_plain_line("#hashtag first"), "#hashtag first");
        assert_eq!(first_plain_line("####### seven hashes"), "####### seven hashes");
        assert_eq!(first_plain_line("1234567890. too many digits"), "1234567890. too many digits");
        assert_eq!(first_plain_line("## Title"), "Title");
        assert_eq!(first_plain_line("#\nnext"), "next");
        assert_eq!(first_plain_line("1) ok"), "ok");
        assert_eq!(first_plain_line("10. tenth"), "tenth");
        assert_eq!(first_plain_line("2.\n3. third"), "third");
        assert_eq!(first_plain_line("> 2. 3.5 GB free"), "3.5 GB free");
    }

    #[test]
    fn html_tags_are_dropped_not_shown() {
        assert_eq!(first_plain_line("Line one<br>two"), "Line one two");
        assert_eq!(first_plain_line("<details>\nSummary text"), "Summary text");
        assert_eq!(first_plain_line("a <b>bold</b> word"), "a bold word");
        assert_eq!(first_plain_line("x < y & z"), "x < y & z");
    }

    #[test]
    fn previews_leave_out_an_agents_usage_footer() {
        let agent = user_id!("@_hagency_agt_01abc:s");
        let footer = "\n\n✅ 本轮处理已结束 · 已运行 3 秒\n本次用量 50 Token（输入 30 / 输出 20；缓存输入 10，推理输出 5）· 工具请求 2 次，已返回 1 次";
        // An answer with no readable line must not preview its usage footer instead.
        let msg = MessageType::text_plain(format!("```\n```{footer}"));
        assert_eq!(escaped_plain_line(&msg, agent), None);
        assert_eq!(reply_quote_line(&msg, agent), None);
        let msg = MessageType::text_plain(format!("Answer{footer}"));
        assert_eq!(preview_of_message(&msg, agent, "Agent"), "<b>Agent</b>: Answer");
        // Someone else's message keeps its text as written.
        assert_eq!(reply_quote_line(&msg, user_id!("@alice:s")).as_deref(), Some("Answer"));
    }

    #[test]
    fn a_long_multiline_request_quotes_as_one_truncated_line() {
        let request = format!("{}\n\nSecond paragraph\n- item", "Please review ".repeat(20));
        let line = reply_quote_line(&MessageType::text_plain(request), user_id!("@alice:s")).unwrap();
        assert!(!line.contains('\n') && line.ends_with('…'));
        assert!(line.chars().count() <= MAX_PREVIEW_CHARS);
        let image = MessageType::Image(matrix_sdk::ruma::events::room::message::ImageMessageEventContent::plain(
            "a.png".into(), matrix_sdk::ruma::mxc_uri!("mxc://s/a").to_owned()));
        assert_eq!(reply_quote_line(&image, user_id!("@alice:s")), None);
    }

    #[test]
    fn plain_text_is_escaped_and_non_text_messages_keep_the_old_preview() {
        let msg = MessageType::text_plain("a < b & c");
        assert_eq!(preview_of_message(&msg, user_id!("@a:s"), "A"), "<b>A</b>: a &lt; b &amp; c");
    }

    #[test]
    fn an_escaped_mention_link_quotes_as_its_display_name() {
        let body = "[@ann1\\-claude](https://matrix.to/#/@_hagency_agt_x:s) Summarize the discussion";
        let line = reply_quote_line(&MessageType::text_markdown(body), user_id!("@alice:s")).unwrap();
        assert_eq!(line, "@ann1-claude Summarize the discussion");
        assert_eq!(first_plain_line("snake\\_case \\*not em\\*"), "snake_case *not em*");
    }

    #[test]
    fn inline_code_keeps_its_backslashes() {
        assert_eq!(first_plain_line("Run `C:\\dir\\-x` now"), "Run C:\\dir\\-x now");
    }

    #[test]
    fn a_bullet_list_quotes_its_first_item() {
        let line = reply_quote_line(&MessageType::text_plain("- first \\- item\n- second"), user_id!("@a:s"));
        assert_eq!(line.as_deref(), Some("first - item"));
    }
}

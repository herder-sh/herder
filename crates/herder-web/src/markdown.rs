//! An agent's Markdown as HTML for the transcript. Agents write what they like, so the HTML is
//! safe to put in the page: raw HTML in the text shows as text, and a link or image goes only
//! to `http`, `https` or `mailto`.

use std::ops::Range;

use pulldown_cmark::{CowStr, Event, LinkType, Options, Parser, Tag, html};

/// `text`, Markdown, as safe HTML.
pub fn html(text: &str) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let events = Parser::new_ext(text, options).map(|event| match event {
        // Raw HTML is the agent's text, not markup.
        Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) => Event::Start(Tag::Link {
            link_type,
            dest_url: safe(dest_url),
            title,
            id,
        }),
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) => Event::Start(Tag::Image {
            link_type,
            dest_url: safe(dest_url),
            title,
            id,
        }),
        event => event,
    });
    let mut out = String::with_capacity(text.len() * 3 / 2);
    html::push_html(&mut out, events);
    out
}

/// `text`, a line of Markdown, without its inline marks: "Run `ls` **now**" says "Run ls now",
/// and a link says its text. Everything else stays as written: a list's number or a heading's
/// `#` at the start, and a `*` that is more likely a glob or a product than emphasis.
pub fn plain(text: &str) -> String {
    // Each edit replaces a range of `text`.
    let mut edits: Vec<(Range<usize>, &str)> = Vec::new();
    for (event, at) in Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH).into_offset_iter() {
        let span = &text[at.clone()];
        match event {
            Event::Code(_) => {
                let ticks = span.len() - span.trim_start_matches('`').len();
                edits.push((at.start..at.start + ticks, ""));
                edits.push((at.end - ticks..at.end, ""));
            }
            Event::Start(Tag::Emphasis) => mark(text, &at, 1, &mut edits),
            Event::Start(Tag::Strong) => mark(text, &at, 2, &mut edits),
            Event::Start(Tag::Strikethrough) => {
                let tildes = span.len() - span.trim_start_matches('~').len();
                mark(text, &at, tildes, &mut edits);
            }
            Event::Start(Tag::Link { link_type, .. }) => match link_type {
                LinkType::Inline if span.starts_with('[') => {
                    if let Some(close) = span.rfind("](") {
                        edits.push((at.start..at.start + 1, ""));
                        edits.push((at.start + close..at.end, ""));
                    }
                }
                LinkType::Autolink | LinkType::Email => {
                    edits.push((at.start..at.start + 1, ""));
                    edits.push((at.end - 1..at.end, ""));
                }
                _ => {}
            },
            _ => {}
        }
    }
    edits.sort_by_key(|(range, _)| range.start);
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (range, with) in edits {
        if range.start < from {
            continue;
        }
        out.push_str(&text[from..range.start]);
        out.push_str(with);
        from = range.end;
    }
    out.push_str(&text[from..]);
    out.trim().to_owned()
}

/// Drops the `n` delimiter characters at each end of the emphasis `at` spans, unless it reads as
/// something else: inside a word, as in `2*3*4`, or around punctuation, as in `build/*.o`.
fn mark(text: &str, at: &Range<usize>, n: usize, edits: &mut Vec<(Range<usize>, &str)>) {
    let Some(inner) = text.get(at.start + n..at.end.saturating_sub(n)) else {
        return;
    };
    let before = text[..at.start].chars().next_back();
    let after = text[at.end..].chars().next();
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let punct = |c: Option<char>| c.is_none_or(|c| c.is_ascii_punctuation());
    if word(before)
        || word(after)
        || punct(inner.chars().next())
        || punct(inner.chars().next_back())
    {
        return;
    }
    edits.push((at.start..at.start + n, ""));
    edits.push((at.end - n..at.end, ""));
}

/// `url` when it is `http`, `https`, `mailto` or relative without a scheme; else nothing.
fn safe(url: CowStr<'_>) -> CowStr<'_> {
    let scheme = url
        .split_once(':')
        .map(|(scheme, _)| scheme)
        .filter(|scheme| !scheme.contains(['/', '?', '#']));
    match scheme.map(str::to_ascii_lowercase).as_deref() {
        None | Some("http" | "https" | "mailto") => url,
        Some(_) => CowStr::Borrowed(""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_renders_with_its_code_and_links() {
        let out =
            html("# Done\n\nSee **[the PR](https://github.com/x/y/pull/1)** and `cargo test`.");
        assert!(out.contains("<h1>Done</h1>"), "{out}");
        assert!(
            out.contains(r#"<a href="https://github.com/x/y/pull/1">the PR</a>"#),
            "{out}"
        );
        assert!(out.contains("<code>cargo test</code>"), "{out}");
    }

    #[test]
    fn a_line_says_its_markdown_without_the_marks() {
        assert_eq!(
            plain("Run `kubectl rollout undo` on **staging**, see [the PR](https://x.y/1)"),
            "Run kubectl rollout undo on staging, see the PR"
        );
        assert_eq!(
            plain("_Keep_ ~~all~~ ``a`b`` <https://x.y>"),
            "Keep all a`b https://x.y"
        );
        // Only inline marks go: what reads as a glob, a product or a list's number stays.
        assert_eq!(
            plain("Delete build/*.o and tmp/*.o"),
            "Delete build/*.o and tmp/*.o"
        );
        assert_eq!(plain("Is 2*3*4 right?"), "Is 2*3*4 right?");
        assert_eq!(plain("1. Rebase first?"), "1. Rebase first?");
        assert_eq!(plain("# Ship it"), "# Ship it");
        assert_eq!(plain("```bash"), "```bash");
        assert_eq!(plain("Keep <b>2</b> pins?"), "Keep <b>2</b> pins?");
    }

    #[test]
    fn raw_html_and_script_links_never_reach_the_page() {
        let out = html(
            "<img src=x onerror=alert(1)>\n\nhi <b>there</b> [x](javascript:alert(1)) [y](JavaScript:alert(1))",
        );
        assert!(!out.contains("<img"), "{out}");
        assert!(!out.contains("<b>"), "{out}");
        assert!(out.contains("&lt;b&gt;"), "{out}");
        assert!(!out.to_lowercase().contains("javascript:"), "{out}");
    }
}

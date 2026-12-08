//! Preview documents for the artifact formats the web viewer can render.
//!
//! Every preview runs in an opaque-origin sandbox with network access blocked by CSP, so it
//! cannot use a signed-in viewer's authority or reach the hub or any other origin. CSP does
//! not cover WebRTC: Markdown and SVG run no scripts, and HTML and React get a guard script
//! first, which is defense in depth only. React
//! previews carry their bundled libraries inline: a sandboxed frame has an opaque origin, so
//! Chromium does not reuse cached hub assets across loads and an asset route saves nothing.
//! See `docs/artifact-previews.md` for the artifact contract.

/// Lets scripts run, but only in an opaque origin with no network, forms or navigation of
/// the viewer.
pub(super) const SCRIPTED_CSP: &str = "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; media-src data: blob:; font-src data:; form-action 'none'; base-uri 'none'";

/// Markdown and SVG render without scripts, so nothing in them can reach WebRTC either.
pub(super) const STATIC_CSP: &str = "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:; media-src data:; font-src data:; form-action 'none'; base-uri 'none'";

const REACT: &str = include_str!("../../vendor/preview/react.production.min.js");
const REACT_DOM: &str = include_str!("../../vendor/preview/react-dom.production.min.js");
const SUCRASE: &str = include_str!("../../vendor/preview/sucrase.min.js");
const REACT_BOOT: &str = include_str!("preview/react.js");
const GUARD: &str = include_str!("preview/guard.js");
const MARKDOWN_STYLE: &str = include_str!("preview/markdown.css");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    Html,
    Markdown,
    Svg,
    React { typescript: bool },
}

impl Format {
    /// The previewable format of a file named `name`, if any.
    pub(super) fn of(name: Option<&str>) -> Option<Self> {
        let extension = std::path::Path::new(name?)
            .extension()?
            .to_str()?
            .to_ascii_lowercase();
        Some(match extension.as_str() {
            "html" | "htm" => Self::Html,
            "md" | "markdown" => Self::Markdown,
            "svg" => Self::Svg,
            "jsx" => Self::React { typescript: false },
            "tsx" => Self::React { typescript: true },
            _ => return None,
        })
    }
}

pub(super) struct Preview {
    pub(super) content_type: &'static str,
    pub(super) csp: &'static str,
    pub(super) body: Vec<u8>,
}

/// The document the preview frame loads for `bytes` in `format`.
pub(super) fn render(format: Format, title: &str, bytes: Vec<u8>) -> Preview {
    match format {
        Format::Html => Preview {
            content_type: "text/html; charset=utf-8",
            csp: SCRIPTED_CSP,
            body: guarded(bytes),
        },
        Format::Svg => Preview {
            content_type: "image/svg+xml",
            csp: STATIC_CSP,
            body: bytes,
        },
        Format::Markdown => {
            let source = String::from_utf8_lossy(&bytes);
            let options = pulldown_cmark::Options::ENABLE_TABLES
                | pulldown_cmark::Options::ENABLE_FOOTNOTES
                | pulldown_cmark::Options::ENABLE_STRIKETHROUGH
                | pulldown_cmark::Options::ENABLE_TASKLISTS;
            let mut html = String::new();
            pulldown_cmark::html::push_html(
                &mut html,
                pulldown_cmark::Parser::new_ext(&source, options),
            );
            Preview {
                content_type: "text/html; charset=utf-8",
                csp: STATIC_CSP,
                body: document(
                    title,
                    &format!("<style>{MARKDOWN_STYLE}</style>"),
                    &format!("<main>{html}</main>"),
                ),
            }
        }
        Format::React { typescript } => {
            let artifact = serde_json::json!({
                "source": String::from_utf8_lossy(&bytes),
                "typescript": typescript,
            })
            // `<` only occurs inside JSON strings, so escaping it keeps the source from
            // closing the script element without changing the parsed value.
            .to_string()
            .replace('<', "\\u003c");
            Preview {
                content_type: "text/html; charset=utf-8",
                csp: SCRIPTED_CSP,
                body: document(
                    title,
                    "",
                    &format!(
                        "<script>{GUARD}</script><div id=\"root\"></div><script type=\"application/json\" id=\"herder-artifact\">{artifact}</script><script>{REACT}</script><script>{REACT_DOM}</script><script>{SUCRASE}</script><script>{REACT_BOOT}</script>"
                    ),
                ),
            }
        }
    }
}

/// `html` with the guard script placed first, after any doctype so the document keeps its mode.
fn guarded(mut html: Vec<u8>) -> Vec<u8> {
    let mut start = if html.starts_with(b"\xEF\xBB\xBF") {
        3
    } else {
        0
    };
    start += html[start..]
        .iter()
        .take_while(|byte| byte.is_ascii_whitespace())
        .count();
    if html[start..]
        .get(..9)
        .is_some_and(|tag| tag.eq_ignore_ascii_case(b"<!doctype"))
        && let Some(end) = html[start..].iter().position(|&byte| byte == b'>')
    {
        start += end + 1;
    }
    let script = format!("<script>{GUARD}</script>");
    html.splice(start..start, script.into_bytes());
    html
}

fn document(title: &str, head: &str, body: &str) -> Vec<u8> {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{}</title>{head}</head><body>{body}</body></html>",
        super::web::escape(title)
    )
    .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_follow_the_file_extension() {
        for (name, format) in [
            (Some("index.HTML"), Some(Format::Html)),
            (Some("page.htm"), Some(Format::Html)),
            (Some("notes.md"), Some(Format::Markdown)),
            (Some("notes.markdown"), Some(Format::Markdown)),
            (Some("logo.svg"), Some(Format::Svg)),
            (Some("App.jsx"), Some(Format::React { typescript: false })),
            (Some("App.tsx"), Some(Format::React { typescript: true })),
            (Some("data.json"), None),
            (Some("Makefile"), None),
            (None, None),
        ] {
            assert_eq!(Format::of(name), format, "{name:?}");
        }
    }

    #[test]
    fn inlined_code_cannot_end_its_script_element() {
        for code in [REACT, REACT_DOM, SUCRASE, REACT_BOOT, GUARD] {
            let code = code.to_ascii_lowercase();
            assert!(!code.contains("</script") && !code.contains("<!--"));
        }
        let preview = render(
            Format::React { typescript: false },
            "App",
            b"export default () => <p>{'</script><script>alert(1)</script>'}</p>".to_vec(),
        );
        let body = String::from_utf8(preview.body).unwrap();
        assert_eq!(body.matches("</script>").count(), 6);
        assert!(body.contains(&format!("<body><script>{GUARD}</script>")));
        assert!(body.contains(r"\u003c/script>\u003cscript>alert(1)\u003c/script>"));
    }

    #[test]
    fn the_guard_runs_before_any_html_script_and_keeps_the_doctype() {
        let guard = format!("<script>{GUARD}</script>");
        for (html, expected) in [
            (
                "<!DOCTYPE html><script>x()</script>".to_owned(),
                format!("<!DOCTYPE html>{guard}<script>x()</script>"),
            ),
            (
                "\u{feff}\n <!doctype html>\n<p>".to_owned(),
                format!("\u{feff}\n <!doctype html>{guard}\n<p>"),
            ),
            ("<p>hi".to_owned(), format!("{guard}<p>hi")),
            ("".to_owned(), guard.clone()),
            ("<!doc".to_owned(), format!("{guard}<!doc")),
        ] {
            let preview = render(Format::Html, "Page", html.into_bytes());
            assert_eq!(String::from_utf8(preview.body).unwrap(), expected);
        }
    }

    #[test]
    fn markdown_renders_without_scripts_or_network() {
        let preview = render(
            Format::Markdown,
            "<Notes>",
            b"# Plan\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n- [x] done\n\n<script>alert(1)</script>"
                .to_vec(),
        );
        let body = String::from_utf8(preview.body).unwrap();
        assert!(body.contains("<title>&lt;Notes&gt;</title>"));
        assert!(body.contains("<h1>Plan</h1>"));
        assert!(body.contains("<table>"));
        assert!(body.contains("type=\"checkbox\""));
        assert!(preview.csp.starts_with("sandbox;"));
        assert!(!preview.csp.contains("script-src"));
        assert!(preview.csp.contains("default-src 'none'"));
    }
}

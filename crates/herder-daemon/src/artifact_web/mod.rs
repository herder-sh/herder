//! What makes a web artifact look finished without the network: Tailwind CSS generated for
//! the classes it uses, lucide icons as inline SVG, and the guide agents read.
//!
//! A published page has no network, so [`prepare_file`] does at publish time what a CDN
//! would: an HTML page written with Tailwind classes gets a `<style>` with exactly the CSS
//! those classes need, and each `<i data-lucide="name">` becomes that icon's SVG. React
//! artifacts get the same CSS, the icons they import, and their libraries when the hub
//! renders them (`hub/preview.rs`).

use std::cell::RefCell;

use lol_html::html_content::ContentType;
use lol_html::{RewriteStrSettings, element, rewrite_str};

pub mod lucide;
pub mod tailwind;

/// What `herder artifact guide` prints: how to build a web artifact.
pub const GUIDE: &str = include_str!("guide.md");

/// The file `name` holding `data`, prepared by [`prepare_html`] when it is an HTML page.
pub fn prepare_file(name: &str, data: Vec<u8>) -> Result<Vec<u8>, String> {
    let html = std::path::Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm")
        });
    if !html {
        return Ok(data);
    }
    match String::from_utf8(data) {
        Ok(text) => prepare_html(&text).map(String::into_bytes),
        Err(err) => Ok(err.into_bytes()),
    }
}

/// `html` with its lucide placeholders replaced by SVG and, when it is written with Tailwind,
/// the CSS for its classes. Fails naming any icon lucide does not have.
///
/// A page counts as Tailwind when at least half of its distinct class names are Tailwind
/// utilities. A page with its own CSS and a stray `grid` or `hidden` class stays as written,
/// without Tailwind's preflight resetting its headings and lists.
pub fn prepare_html(html: &str) -> Result<String, String> {
    let classes = RefCell::new(Vec::<String>::new());
    let unknown = RefCell::new(Vec::<String>::new());
    let rewritten = rewrite_str(
        html,
        RewriteStrSettings::new()
            // A page the parser finds ambiguous is still rewritten, as a browser parses it.
            .with_strict(false)
            .append_element_content_handler(element!("[class]", |el| {
                if let Some(class) = el.get_attribute("class") {
                    classes.borrow_mut().push(class);
                }
                Ok(())
            }))
            .append_element_content_handler(element!("[data-lucide]", |el| {
                let name = el.get_attribute("data-lucide").unwrap_or_default();
                let Some(icon) = lucide::by_html_name(&name) else {
                    unknown.borrow_mut().push(name);
                    return Ok(());
                };
                let mut class = String::new();
                let mut attributes = String::new();
                for attribute in el.attributes() {
                    match attribute.name().as_str() {
                        "data-lucide" => {}
                        "class" => class = attribute.value(),
                        name => attributes
                            .push_str(&format!(" {name}=\"{}\"", escape(&attribute.value()))),
                    }
                }
                el.replace(
                    &lucide::svg(icon, &escape(&class), &attributes),
                    ContentType::Html,
                );
                Ok(())
            })),
    )
    .map_err(|err| format!("cannot read the HTML: {err}"))?;
    let unknown = unknown.into_inner();
    if !unknown.is_empty() {
        return Err(format!(
            "lucide {} has no icon named {}; see https://lucide.dev/icons",
            lucide::VERSION,
            unknown
                .iter()
                .map(|name| format!("`{name}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let classes = classes.into_inner();
    let mut names: Vec<&str> = classes
        .iter()
        .flat_map(|class| class.split_ascii_whitespace())
        .filter(|name| !name.starts_with("lucide"))
        .collect();
    names.sort_unstable();
    names.dedup();
    let utilities = names
        .iter()
        .filter(|name| tailwind::is_utility(name))
        .count();
    if utilities == 0 || utilities * 2 < names.len() {
        return Ok(rewritten);
    }
    let dark = names.iter().any(|name| name.contains("dark:"));
    let style = format!(
        "<style>\n{}</style>",
        tailwind::stylesheet([rewritten.as_str()], dark)
    );
    Ok(insert_in_head(&rewritten, &style))
}

/// `html` with `markup` at the end of its head: before `</head>`, else before `<body`, else
/// after the doctype. The parser puts a `<style>` before `<body>` in the head either way, and
/// a `<meta charset>` near the start stays within the bytes a browser scans for it.
fn insert_in_head(html: &str, markup: &str) -> String {
    let at = find_ascii_ci(html, "</head")
        .or_else(|| find_ascii_ci(html, "<body"))
        .unwrap_or_else(|| {
            let start = html.len() - html.trim_start().len();
            match html[start..].get(..9) {
                Some(tag) if tag.eq_ignore_ascii_case("<!doctype") => {
                    html[start..].find('>').map_or(start, |end| start + end + 1)
                }
                _ => start,
            }
        });
    let mut out = String::with_capacity(html.len() + markup.len());
    out.push_str(&html[..at]);
    out.push_str(markup);
    out.push_str(&html[at..]);
    out
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tailwind_page_gets_the_css_for_its_classes_in_its_head() {
        let html = "<!doctype html><html><head><meta charset=utf-8><title>T</title></head>\
                    <body class=\"bg-slate-50\"><main class=\"mx-auto max-w-3xl p-6\">\
                    <h1 class=\"text-2xl font-semibold\">Report</h1></main></body></html>";
        let out = prepare_html(html).unwrap();
        let (head, body) = out.split_once("</head>").unwrap();
        assert!(head.starts_with(
            "<!doctype html><html><head><meta charset=utf-8><title>T</title><style>\n@layer"
        ));
        assert!(head.contains(".max-w-3xl"));
        assert!(head.contains("@layer base"));
        assert!(!head.contains(".p-4 "));
        // No `dark:` class, so the page stays light whatever the system's appearance.
        assert!(!head.contains("prefers-color-scheme"));
        assert!(body.ends_with("</h1></main></body></html>"));
    }

    #[test]
    fn dark_classes_turn_on_the_dark_theme() {
        let out = prepare_html("<p class=\"text-slate-900 dark:text-slate-100\">x</p>").unwrap();
        assert!(out.starts_with("<style>"));
        assert!(out.contains("color-scheme: dark;"));
        assert!(out.ends_with("</style><p class=\"text-slate-900 dark:text-slate-100\">x</p>"));
    }

    #[test]
    fn a_page_with_its_own_css_is_left_as_written() {
        for html in [
            "",
            "<p>plain</p>",
            "<style>.card{padding:8px}</style><div class=\"card hidden\"><p class=\"stat-value\">",
            "<div class=\"grid\"><span class=\"x y z\">",
            "é<link",
        ] {
            assert_eq!(prepare_html(html).unwrap(), html);
        }
    }

    #[test]
    fn lucide_placeholders_become_inline_svg() {
        let out = prepare_html(
            "<p><i data-lucide=\"circle-check\" class=\"size-4 text-emerald-600\" \
             title='a \"b\"'></i> Passed <span data-lucide=alert-triangle></span></p>",
        )
        .unwrap();
        assert!(!out.contains("data-lucide"));
        assert!(out.contains(
            "class=\"lucide lucide-circle-check size-4 text-emerald-600\" aria-hidden=\"true\" \
             title=\"a &quot;b&quot;\"><circle"
        ));
        assert!(out.contains("class=\"lucide lucide-triangle-exclamation-point\""));
        assert!(out.contains("</svg> Passed <svg"));
        assert!(out.ends_with("</svg></p>"));
        // Two utilities among two names: Tailwind applies, for the icon's classes too.
        assert!(out.contains(".size-4"));
    }

    #[test]
    fn an_unknown_icon_fails_with_its_name() {
        let err =
            prepare_html("<i data-lucide=\"no-such\"></i><i data-lucide=check></i>").unwrap_err();
        assert!(err.contains("`no-such`"), "{err}");
        assert!(!err.contains("`check`"), "{err}");
    }

    #[test]
    fn only_html_files_are_prepared() {
        let page = b"<i data-lucide=check></i>".to_vec();
        assert!(
            prepare_file("a.HTM", page.clone())
                .unwrap()
                .starts_with(b"<svg")
        );
        assert_eq!(prepare_file("a.txt", page.clone()).unwrap(), page);
        assert_eq!(
            prepare_file("a.html", vec![0xff, 0x3c]).unwrap(),
            [0xff, 0x3c]
        );
    }
}

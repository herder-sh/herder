//! The artifact kit: optional CSS for self-contained HTML artifacts, and the guide agents read
//! before building one.
//!
//! A published page has no network, so an author asks for the kit with a placeholder,
//! `<link rel="stylesheet" href="herder:kit">`, and [`inline`] swaps it for the CSS when the
//! page is published or previewed. `href="herder:fonts"` embeds Inter and JetBrains Mono the
//! same way; without it the kit falls back to the system's own fonts.

use base64::Engine;

/// The kit's CSS.
pub const KIT_CSS: &str = include_str!("kit.css");

/// What `herder artifact guide` prints: how to build an artifact, with or without the kit.
pub const GUIDE: &str = include_str!("guide.md");

const INTER: &[u8] = include_bytes!("../../../../site/fonts/inter.woff2");
const JETBRAINS_MONO: &[u8] = include_bytes!("../../../../site/fonts/jetbrains-mono.woff2");

/// The `@font-face` rules for Inter and JetBrains Mono, with the fonts as data URLs.
pub fn fonts_css() -> String {
    let face = |family: &str, weight: &str, data: &[u8]| {
        format!(
            "@font-face{{font-family:\"{family}\";font-weight:{weight};font-display:swap;\
             src:url(data:font/woff2;base64,{}) format(\"woff2\")}}\n",
            base64::engine::general_purpose::STANDARD.encode(data)
        )
    };
    face("Inter", "100 900", INTER) + &face("JetBrains Mono", "100 800", JETBRAINS_MONO)
}

/// `html` with each `<link>` whose `href` is `herder:kit` or `herder:fonts` replaced by a
/// `<style>` holding that CSS. Any other markup is left as it is.
pub fn inline(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = find_ascii_ci(rest, "<link") {
        let Some(len) = rest[start..].find('>') else {
            break;
        };
        let tag = &rest[start..=start + len];
        let css = match href(tag) {
            Some("herder:kit") => Some(KIT_CSS.to_owned()),
            Some("herder:fonts") => Some(fonts_css()),
            _ => None,
        };
        out.push_str(&rest[..start]);
        match css {
            Some(css) => {
                out.push_str("<style>\n");
                out.push_str(&css);
                out.push_str("</style>");
            }
            None => out.push_str(tag),
        }
        rest = &rest[start + len + 1..];
    }
    out.push_str(rest);
    out
}

/// The file `name` holding `data`, with [`inline`] applied when it is an HTML page.
pub fn inline_file(name: &str, data: Vec<u8>) -> Vec<u8> {
    let html = std::path::Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm")
        });
    match String::from_utf8(data) {
        Ok(text) if html => inline(&text).into_bytes(),
        Ok(text) => text.into_bytes(),
        Err(err) => err.into_bytes(),
    }
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

/// The value of a tag's `href` attribute, quoted or not.
fn href(tag: &str) -> Option<&str> {
    let at = find_ascii_ci(tag, "href")?;
    let value = tag[at + 4..].trim_start().strip_prefix('=')?.trim_start();
    match value.chars().next()? {
        quote @ ('"' | '\'') => {
            let value = &value[1..];
            Some(&value[..value.find(quote)?])
        }
        _ => value
            .split(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
            .next(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_become_inline_styles_and_other_links_stay() {
        let html = "<head><LINK rel=stylesheet href=\"herder:kit\">\n\
                    <link href='herder:fonts' rel='stylesheet' />\
                    <link rel=icon href=data:,>\
                    <link rel=stylesheet href=herder:kit></head>";
        let out = inline(html);
        assert_eq!(out.matches(KIT_CSS).count(), 2);
        assert_eq!(out.matches("@font-face").count(), 2);
        assert!(out.contains("<link rel=icon href=data:,>"));
        assert!(!out.contains("herder:"));
        assert!(out.starts_with("<head><style>\n"));
        assert!(out.ends_with("</style></head>"));
    }

    #[test]
    fn a_page_without_placeholders_is_unchanged() {
        for html in ["", "<p>plain</p>", "<link", "<link rel=x href=", "é<link>"] {
            assert_eq!(inline(html), html);
        }
    }

    #[test]
    fn only_html_files_are_inlined() {
        let page = b"<link rel=stylesheet href=herder:kit>".to_vec();
        assert!(inline_file("a.HTM", page.clone()).len() > KIT_CSS.len());
        assert_eq!(inline_file("a.txt", page.clone()), page);
        assert_eq!(inline_file("a.html", vec![0xff, 0x3c]), [0xff, 0x3c]);
    }

    #[test]
    fn the_kit_stays_small_and_embedded_fonts_are_the_sites() {
        assert!(KIT_CSS.len() < 14 * 1024, "{} bytes", KIT_CSS.len());
        assert!(fonts_css().contains("font/woff2;base64,d09GMg"));
    }
}

//! lucide icons, inlined as SVG so an artifact carries only the icons it uses.
//!
//! `vendor/preview/lucide-icons.txt` has one line per icon: its file name, the names
//! lucide-react exports it under, and its SVG elements. See `vendor/preview/README.md`.

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

/// The lucide release the icons come from.
pub const VERSION: &str = "1.89.0";

const ICONS: &str = include_str!("../../vendor/preview/lucide-icons.txt");

pub struct Icon {
    /// lucide's file name for the icon, e.g. `circle-check`.
    pub name: &'static str,
    /// The SVG elements inside its `<svg>`.
    pub body: &'static str,
}

/// Every icon by each of its PascalCase names, e.g. `CircleCheck` and `CheckCircle2`.
static BY_NAME: LazyLock<HashMap<&'static str, Icon>> = LazyLock::new(|| {
    let mut icons = HashMap::new();
    for line in ICONS.lines() {
        let mut fields = line.split('\t');
        let (Some(name), Some(names), Some(body)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        for pascal in names.split(',') {
            icons.insert(pascal, Icon { name, body });
        }
    }
    icons
});

/// The icon an HTML `data-lucide` value names, kebab-case as lucide writes it
/// (`check`, `alert-triangle`, `bar-chart-3`) or PascalCase.
pub fn by_html_name(name: &str) -> Option<&'static Icon> {
    // lucide's own toPascalCase: each word after a hyphen starts upper case.
    let mut pascal = String::with_capacity(name.len());
    let mut upper = true;
    for c in name.trim().chars() {
        if c == '-' || c == '_' {
            upper = true;
        } else if upper {
            pascal.extend(c.to_uppercase());
            upper = false;
        } else {
            pascal.push(c);
        }
    }
    BY_NAME.get(pascal.as_str())
}

/// The icon a lucide-react import names, with or without its `Icon` suffix or `Lucide`
/// prefix: `Check`, `CheckIcon` and `LucideCheck` are one icon.
pub fn by_react_name(name: &str) -> Option<&'static Icon> {
    let name = name.strip_suffix("Icon").unwrap_or(name);
    let name = name
        .strip_prefix("Lucide")
        .filter(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()))
        .unwrap_or(name);
    BY_NAME.get(name)
}

/// The SVG for `icon`, as lucide renders it, with `attributes` (already escaped) after
/// lucide's own and `class` added to lucide's classes.
pub fn svg(icon: &Icon, class: &str, attributes: &str) -> String {
    let class = format!("lucide lucide-{} {class}", icon.name);
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" \
         fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" \
         stroke-linejoin=\"round\" class=\"{}\" aria-hidden=\"true\"{attributes}>{}</svg>",
        class.trim_end(),
        icon.body
    )
}

/// The icons a React artifact can import from `lucide-react`: every PascalCase identifier
/// in `source` that names one, as a JSON object of each name to its file name and SVG
/// elements, each `[tag, {attribute: value}]` for `React.createElement`. Over-matching (a
/// component named `Table`) only adds a few hundred bytes.
pub fn react_icons(source: &str) -> String {
    let mut found = BTreeMap::new();
    for word in source.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$')) {
        if word.starts_with(|c: char| c.is_ascii_uppercase())
            && let Some(icon) = by_react_name(word)
        {
            found.insert(word, (icon.name, elements(icon.body)));
        }
    }
    serde_json::to_string(&found)
        .unwrap_or_else(|_| "{}".to_owned())
        // `<` only occurs inside JSON strings, so escaping it keeps the data from closing
        // its script element without changing the parsed value.
        .replace('<', "\\u003c")
}

/// The elements of an icon's `body`, as lucide.cjs writes them: `<tag name="value"/>` each,
/// with `&`, `"` and `<` escaped in values.
fn elements(body: &str) -> Vec<(&str, BTreeMap<&str, String>)> {
    body.split("/>")
        .filter_map(|element| {
            let element = element.trim().strip_prefix('<')?;
            let (tag, mut rest) = element.split_once(' ').unwrap_or((element, ""));
            let mut attributes = BTreeMap::new();
            while let Some((name, after)) = rest.split_once("=\"") {
                let Some((value, after)) = after.split_once('"') else {
                    break;
                };
                let value = value
                    .replace("&quot;", "\"")
                    .replace("&lt;", "<")
                    .replace("&amp;", "&");
                attributes.insert(name.trim(), value);
                rest = after;
            }
            Some((tag, attributes))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_resolve_by_every_name_lucide_gives_them() {
        assert_eq!(by_html_name("check").map(|icon| icon.name), Some("check"));
        let triangle = Some("triangle-exclamation-point");
        assert_eq!(by_html_name("alert-triangle").map(|i| i.name), triangle);
        assert_eq!(by_html_name("triangle-alert").map(|i| i.name), triangle);
        assert_eq!(by_html_name("TriangleAlert").map(|i| i.name), triangle);
        assert_eq!(by_react_name("AlertTriangle").map(|i| i.name), triangle);
        assert_eq!(by_react_name("AlertTriangleIcon").map(|i| i.name), triangle);
        assert_eq!(
            by_react_name("LucideAlertTriangle").map(|i| i.name),
            triangle
        );
        assert_eq!(
            by_html_name("bar-chart-3").map(|i| i.name),
            Some("chart-column")
        );
        assert_eq!(
            by_react_name("Loader2").map(|i| i.name),
            Some("loader-circle")
        );
        assert!(by_html_name("no-such-icon").is_none());
        assert!(by_react_name("Lucide").is_none());
        assert!(BY_NAME.len() > 2000);
    }

    #[test]
    fn every_icon_parses_into_elements() {
        for line in ICONS.lines() {
            let body = line.rsplit('\t').next().unwrap();
            let parsed = elements(body);
            assert_eq!(parsed.len(), body.matches("/>").count(), "{line}");
            assert!(
                parsed.iter().all(|(tag, attributes)| {
                    tag.chars().all(|c| c.is_ascii_lowercase()) && !attributes.is_empty()
                }),
                "{line}"
            );
        }
    }

    #[test]
    fn svg_keeps_lucides_attributes_and_adds_the_authors() {
        let icon = by_html_name("check").unwrap();
        let svg = svg(icon, "size-4 text-emerald-600", " id=\"ok\"");
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\""));
        assert!(svg.contains("class=\"lucide lucide-check size-4 text-emerald-600\""));
        assert!(svg.ends_with(" id=\"ok\"><path d=\"M20 6 9 17l-5-5\"/></svg>"));
    }

    #[test]
    fn react_artifacts_get_only_the_icons_they_name() {
        let icons = react_icons(
            "import { Check, AlertTriangle as Warn } from 'lucide-react';\n\
             const x = <Check /> ; function Dashboard() {} // TrendingUp",
        );
        let icons: serde_json::Value = serde_json::from_str(&icons).unwrap();
        let names: Vec<_> = icons.as_object().unwrap().keys().collect();
        assert_eq!(names, ["AlertTriangle", "Check", "TrendingUp"]);
        assert_eq!(
            icons["Check"],
            serde_json::json!(["check", [["path", { "d": "M20 6 9 17l-5-5" }]]])
        );
        let circle = &react_icons("CircleCheck")["{\"CircleCheck\":[\"circle-check\",".len()..];
        assert!(
            circle
                .starts_with("[[\"circle\",{\"cx\":\"12\",\"cy\":\"12\",\"r\":\"10\"}],[\"path\"")
        );
    }
}

//! The web artifacts screen, over the fleet: a hub's artifact links, where they are served
//! from and kept, what the last check found, and what the hub publishes.
//!
//! ```text
//!  web artifacts · home-hub                                     r ask again
//!
//!  Links                              e on/off · l listener · u URL · t retention
//!    on at https://artifacts.example.com
//!    listener   127.0.0.1:8080
//!    retention  365 days
//!
//!  Storage                                                          s set
//!    bucket herder-artifacts at https://0123.r2.cloudflarestorage.com · auto
//!    keys in the hub's environment
//!
//!  Check                                                            c check
//!    ✓ https://artifacts.example.com reaches this hub over HTTPS
//!    ✗ storage refused the hub's keys
//!
//!  Published                                              d unpublish
//!  ▶ Quarterly plan  3 versions · 2026-12-08  https://artifacts.example.com/a/01J…
//! ```

use herder_protocol::{WebArtifactStorage, WebArtifactsProbe};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::app::App;
use crate::secrets::Load;
use crate::ui::{Ui, fit, spread};
use crate::web_artifacts::WebArtifacts;

pub(super) fn draw(frame: &mut Frame, area: Rect, app: &App, screen: &WebArtifacts) {
    let ui = app.ui();
    let compact = app.width < super::NARROW;
    super::clear(frame, area, ui);
    let name = app
        .machines
        .iter()
        .find(|m| m.host_id == screen.hub)
        .map_or_else(|| screen.hub.to_string(), |m| m.name.clone());
    let right = if screen.sending {
        format!("applying{}", ui.glyphs.ellipsis)
    } else {
        "r ask again".to_owned()
    };
    let area = super::heading(frame, area, ui, "web artifacts", &name, &right, compact);
    let width = usize::from(area.width);
    let mut lines = Vec::new();
    if let Some(prompt) = &screen.prompt {
        lines.push(Line::styled(prompt.field.label(), ui.strong()));
        lines.push(Line::from(vec![
            Span::styled(format!("{}{}", prompt.text, ui.glyphs.cursor), ui.text()),
            Span::styled("   enter go on · esc cancel", ui.muted()),
        ]));
        lines.push(Line::default());
    }
    if let Some(artifact) = &screen.unpublishing {
        let title = artifact.title.as_deref().unwrap_or("this artifact");
        lines.push(Line::styled(format!("Unpublish {title}?"), ui.strong()));
        lines.push(Line::styled(
            "  Its latest and version links stop working. It stays in its herder thread.   \
             y unpublish · n keep",
            ui.muted(),
        ));
        lines.push(Line::default());
    }
    lines.extend(settings(ui, screen, width));
    lines.push(Line::default());
    lines.extend(check(ui, screen, width));
    lines.push(Line::default());
    lines.extend(published(ui, screen, width));
    let buf = frame.buffer_mut();
    for (line, y) in lines.into_iter().zip(area.y..area.bottom()) {
        ratatui::widgets::Widget::render(
            fit(line, width, ui.glyphs),
            Rect::new(area.x, y, area.width, 1),
            buf,
        );
    }
}

/// A section's title, with its keys on the right.
fn title(ui: Ui, text: &str, keys: &str, width: usize) -> Line<'static> {
    spread(
        Line::styled(text.to_owned(), ui.strong()),
        Line::styled(keys.to_owned(), ui.muted()),
        width,
        ui.glyphs,
    )
}

/// An indented line of facts.
fn fact(style: Style, text: String) -> Line<'static> {
    Line::styled(format!("  {text}"), style)
}

/// A labelled value, its label muted.
fn row(ui: Ui, label: &str, value: String) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("  {label:<10} "), ui.muted()),
        Span::styled(value, ui.text()),
    ])
}

/// The links and storage, as the hub has them.
fn settings(ui: Ui, screen: &WebArtifacts, width: usize) -> Vec<Line<'static>> {
    let web = match &screen.web {
        Load::Loaded(web) => web,
        Load::Asking => {
            return vec![
                title(ui, "Links", "", width),
                fact(ui.muted(), "asking the hub…".to_owned()),
            ];
        }
        Load::Failed(why) => {
            return vec![
                title(ui, "Links", "", width),
                fact(ui.muted(), format!("cannot read them: {why}")),
            ];
        }
    };
    let settings = &web.settings;
    let (links_keys, storage_keys) = if web.deployment {
        ("", "")
    } else {
        ("e on/off · l listener · u URL · t retention", "s set")
    };
    let mut lines = vec![title(ui, "Links", links_keys, width)];
    let not_set = || "not set".to_owned();
    lines.push(match (settings.enabled, &settings.public_url) {
        (true, Some(url)) => fact(ui.text(), format!("on at {url}")),
        (true, None) => fact(ui.text(), "on".to_owned()),
        (false, _) => fact(
            ui.muted(),
            "off: published files stay in their herder threads".to_owned(),
        ),
    });
    if web.deployment {
        lines.push(fact(
            ui.muted(),
            "managed by the hub's config file: to set them here, remove its [hub.web] section and \
             restart the hub"
                .to_owned(),
        ));
    }
    lines.push(row(
        ui,
        "listener",
        settings.listen.clone().unwrap_or_else(not_set),
    ));
    lines.push(row(
        ui,
        "URL",
        settings.public_url.clone().unwrap_or_else(not_set),
    ));
    lines.push(row(
        ui,
        "retention",
        match settings.retention_days {
            Some(1) => "1 day".to_owned(),
            Some(days) => format!("{days} days"),
            None => "every version kept".to_owned(),
        },
    ));
    lines.push(Line::default());
    lines.push(title(ui, "Storage", storage_keys, width));
    match &settings.storage {
        WebArtifactStorage::Disk => {
            lines.push(fact(ui.text(), "the hub's data directory".to_owned()));
        }
        WebArtifactStorage::S3 {
            bucket,
            endpoint,
            region,
            ..
        } => {
            let mut text = format!("bucket {bucket}");
            if let Some(endpoint) = endpoint {
                text.push_str(&format!(" at {endpoint}"));
            }
            if let Some(region) = region {
                text.push_str(&format!(" · {region}"));
            }
            lines.push(fact(ui.text(), text));
            lines.push(if web.storage_keys {
                fact(ui.muted(), "keys in the hub's environment".to_owned())
            } else {
                fact(
                    ui.muted(),
                    "no keys yet: set HERDER_ARTIFACTS_ACCESS_KEY_ID and \
                     HERDER_ARTIFACTS_SECRET_ACCESS_KEY in the hub's environment"
                        .to_owned(),
                )
            });
        }
    }
    lines
}

/// What the last check found.
fn check(ui: Ui, screen: &WebArtifacts, width: usize) -> Vec<Line<'static>> {
    let mut lines = vec![title(ui, "Check", "c check", width)];
    let probe = |probe: &WebArtifactsProbe| {
        let mark = if probe.ok {
            ui.glyphs.check_pass
        } else {
            ui.glyphs.check_fail
        };
        Line::from(vec![
            Span::styled(format!("  {mark} "), ui.accent()),
            Span::styled(probe.message.clone(), ui.text()),
        ])
    };
    match &screen.check {
        None => lines.push(fact(
            ui.muted(),
            "checks HTTPS through the URL and storage with a throwaway file".to_owned(),
        )),
        Some(Load::Asking) => lines.push(fact(ui.muted(), "checking…".to_owned())),
        Some(Load::Failed(why)) => lines.push(fact(ui.muted(), format!("cannot check: {why}"))),
        Some(Load::Loaded(check)) => {
            lines.push(probe(&check.https));
            lines.push(probe(&check.storage));
        }
    }
    lines
}

/// What the hub publishes, the selected artifact marked.
fn published(ui: Ui, screen: &WebArtifacts, width: usize) -> Vec<Line<'static>> {
    let mut lines = vec![title(ui, "Published", "d unpublish", width)];
    let on = matches!(&screen.web, Load::Loaded(web) if web.settings.enabled);
    match &screen.published {
        Load::Asking => lines.push(fact(ui.muted(), "asking the hub…".to_owned())),
        Load::Failed(why) => lines.push(fact(ui.muted(), format!("cannot list them: {why}"))),
        Load::Loaded(published) if published.is_empty() => lines.push(fact(
            ui.muted(),
            if on {
                "nothing yet: an agent's publish shares a link here".to_owned()
            } else {
                "nothing while links are off".to_owned()
            },
        )),
        Load::Loaded(published) => {
            for (at, artifact) in published.iter().enumerate() {
                let marker = if at == screen.at {
                    ui.glyphs.pointer
                } else {
                    " "
                };
                let versions = match artifact.versions {
                    1 => "1 version".to_owned(),
                    n => format!("{n} versions"),
                };
                let day = artifact.updated_at.to_string();
                let day = day.get(..10).unwrap_or(&day).to_owned();
                lines.push(Line::from(vec![
                    Span::styled(format!("{marker} "), ui.accent()),
                    Span::styled(
                        artifact
                            .title
                            .clone()
                            .unwrap_or_else(|| "Untitled".to_owned()),
                        ui.text(),
                    ),
                    Span::styled(
                        format!("  {versions} · {day}  {}", artifact.url),
                        ui.muted(),
                    ),
                ]));
            }
        }
    }
    lines
}

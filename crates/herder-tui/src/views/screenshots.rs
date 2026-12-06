//! Screenshots: named scenes drawn from fake client state through the real views and widgets,
//! written as PNGs by Charm's `freeze`, at 45, 100 and 160 columns in the dark and light
//! `herder` themes.
//!
//! `scripts/screenshots.sh <todo>` runs this into `docs/screenshots/<todo>/`; it is ignored
//! otherwise. Add a scene to [`SCENES`] for each screen a change touches.

use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};

use crate::app::{App, Msg};
use crate::fake;
use crate::ui::Ui;
use crate::ui::gallery::Gallery;
use crate::ui::glyphs::Glyphs;
use crate::ui::theme::{Mode, Theme};

/// Screen sizes: a phone, a laptop terminal, a wide one.
const SIZES: [(u16, u16); 3] = [(45, 40), (100, 30), (160, 40)];

/// A scene: its name and what draws it.
type Scene = (&'static str, fn(&Theme, Mode, u16, u16) -> Buffer);

/// Every scene.
const SCENES: [Scene; 48] = [
    ("components", |theme, mode, width, height| {
        gallery(theme, mode, width, height, false)
    }),
    ("dialog", |theme, mode, width, height| {
        gallery(theme, mode, width, height, true)
    }),
    ("session", |theme, _, width, height| {
        app_buffer(super::tests::mid_turn(), theme, width, height)
    }),
    ("shell", |theme, _, width, height| {
        app_buffer(super::tests::herd(), theme, width, height)
    }),
    ("approval", |theme, _, width, height| {
        let mut app = super::tests::herd();
        let asked = vec![fake::approval("a1", "rm -rf target/")];
        fake::feed(
            &mut app,
            "h1",
            "s2",
            fake::update("s2", 20, asked, Vec::new()),
        );
        // Out of the prompt and back: the request takes it.
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Esc);
        app_buffer(app, theme, width, height)
    }),
    ("switcher", |theme, _, width, height| {
        let mut app = super::tests::herd();
        app.act(crate::action::Action::GoTo);
        press(&mut app, KeyCode::Char('j'));
        app_buffer(app, theme, width, height)
    }),
    ("leader", |theme, _, width, height| {
        let mut app = super::tests::herd();
        app.update(Msg::Key(KeyEvent::new(
            KeyCode::Char('x'),
            KeyModifiers::CONTROL,
        )));
        app_buffer(app, theme, width, height)
    }),
    ("collapsed", |theme, _, width, height| {
        let mut app = super::tests::herd();
        app.layout.collapsed = true;
        press(&mut app, KeyCode::Esc);
        app_buffer(app, theme, width, height)
    }),
    ("chat", |theme, _, width, height| {
        let mut app = fake::chat();
        fake::type_text(
            &mut app,
            "write the docs page too, and link it from @README.md",
        );
        app_buffer(app, theme, width, height)
    }),
    ("select", |theme, _, width, height| {
        // The reply's first lines selected, as a drag leaves them.
        let mut app = fake::chat();
        app_buffer_ref(&mut app, theme, width, height);
        let rows = &app.transcript.rows;
        let reply = rows
            .iter()
            .position(|row| row.line.to_string().contains("I added"))
            .unwrap_or(0);
        app.selection = Some(crate::selection::Selection {
            anchor: crate::selection::Spot { row: reply, col: 5 },
            head: crate::selection::Spot {
                row: reply + 3,
                col: 18,
            },
            grown: true,
        });
        app_buffer(app, theme, width, height)
    }),
    ("approve", |theme, _, width, height| {
        app_buffer(fake::chat_approval(), theme, width, height)
    }),
    ("question", |theme, _, width, height| {
        app_buffer(fake::chat_question(), theme, width, height)
    }),
    ("commands", |theme, _, width, height| {
        let mut app = fake::chat();
        fake::type_text(&mut app, "/mo");
        app_buffer(app, theme, width, height)
    }),
    ("navigate", |theme, _, width, height| {
        let mut app = fake::chat();
        app.focus = crate::app::Focus::Transcript;
        for id in ["r1", "c3", "c5"] {
            app.chat.expanded.insert(herder_protocol::ItemId::new(id));
        }
        app.chat.cursor = Some(herder_protocol::ItemId::new("c3"));
        app.chat.reveal = true;
        app_buffer(app, theme, width, height)
    }),
    ("attach-prompt", |theme, _, width, height| {
        let mut app = fake::chat();
        for bytes in [348_160, 1_258_291] {
            attached(&mut app, Ok(bytes));
        }
        app.compose.loading = 1;
        fake::type_text(&mut app, "the sidebar overlaps the list here, fix it");
        app_buffer(app, theme, width, height)
    }),
    ("attach-popup", |theme, _, width, height| {
        let mut app = fake::chat();
        fake::type_text(&mut app, "match @shots/");
        let entry = |name: &str, is_dir| crate::attach::Entry {
            name: name.into(),
            is_dir,
        };
        app.update(Msg::Listed {
            dir: "shots/".into(),
            entries: vec![
                entry("mockups", true),
                entry("login-dark.png", false),
                entry("login-light.png", false),
                entry("sidebar.webp", false),
            ],
        });
        app_buffer(app, theme, width, height)
    }),
    ("attach-error", |theme, _, width, height| {
        let mut app = fake::chat();
        attached(&mut app, Ok(348_160));
        attached(&mut app, Err("raw.png: 7.4 MB, over the 5 MB limit"));
        fake::type_text(&mut app, "the sidebar overlaps the list here");
        app_buffer(app, theme, width, height)
    }),
    ("attach-transcript", |theme, _, width, height| {
        app_buffer(attach_transcript(false), theme, width, height)
    }),
    ("image-not-backed-up", |theme, _, width, height| {
        app_buffer(attach_transcript(true), theme, width, height)
    }),
    ("help", |theme, _, width, height| {
        let mut app = fake::tree();
        press(&mut app, KeyCode::Char('?'));
        app_buffer(app, theme, width, height)
    }),
    ("palette", |theme, _, width, height| {
        let mut app = super::tests::mid_turn();
        app.update(Msg::Key(KeyEvent::new(
            KeyCode::Char('p'),
            KeyModifiers::CONTROL,
        )));
        app_buffer(app, theme, width, height)
    }),
    ("palette-search", |theme, _, width, height| {
        let mut app = super::tests::mid_turn();
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char(':'));
        fake::type_text(&mut app, "mode");
        app_buffer(app, theme, width, height)
    }),
    ("new-session-project", |theme, _, width, height| {
        let mut app = fake::projects();
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('n'));
        app_buffer(app, theme, width, height)
    }),
    ("new-session-machine", |theme, _, width, height| {
        let mut app = fake::projects();
        press(&mut app, KeyCode::Char('n'));
        app_buffer(app, theme, width, height)
    }),
    ("new-session-form", |theme, _, width, height| {
        let mut app = fake::projects();
        press(&mut app, KeyCode::Char('n'));
        press(&mut app, KeyCode::Enter);
        app_buffer(app, theme, width, height)
    }),
    ("switch", |theme, _, width, height| {
        let mut app = super::tests::mid_turn();
        super::tests::add_accounts(&mut app);
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('s'));
        app_buffer(app, theme, width, height)
    }),
    ("add-machine", |theme, _, width, height| {
        let mut app = fake::tree();
        press(&mut app, KeyCode::Char('a'));
        press(&mut app, KeyCode::Tab);
        fake::type_text(&mut app, "10.0.0.4");
        app_buffer(app, theme, width, height)
    }),
    ("add-machine-confirm", |theme, _, width, height| {
        let mut app = fake::tree();
        app.update(Msg::Paste(super::tests::LINK.to_owned()));
        app_buffer(app, theme, width, height)
    }),
    ("inbox", |theme, _, width, height| {
        app_buffer(inbox(), theme, width, height)
    }),
    ("inbox-answer", |theme, _, width, height| {
        let mut app = inbox();
        press(&mut app, KeyCode::Enter);
        fake::type_text(&mut app, "8080, behind the proxy");
        app_buffer(app, theme, width, height)
    }),
    ("prs", |theme, _, width, height| {
        let mut app = fake::projects();
        press(&mut app, KeyCode::Char('P'));
        app_buffer(app, theme, width, height)
    }),
    ("prs-tab", |theme, _, width, height| {
        let mut app = fake::with_prs();
        press(&mut app, KeyCode::Char('p'));
        press(&mut app, KeyCode::Char('j'));
        app_buffer(app, theme, width, height)
    }),
    ("accounts", |theme, _, width, height| {
        let mut app = fake::tree();
        super::tests::add_accounts(&mut app);
        press(&mut app, KeyCode::Char('A'));
        app_buffer(app, theme, width, height)
    }),
    ("fleet", |theme, _, width, height| {
        let mut app = fake::tree();
        super::tests::add_accounts(&mut app);
        fake::with_resources(&mut app, fake::host_resources(4), false);
        press(&mut app, KeyCode::Char('m'));
        app_buffer(app, theme, width, height)
    }),
    ("limit-reset", |theme, _, width, height| {
        app_buffer(super::tests::limit_reset(), theme, width, height)
    }),
    ("backup-fleet", |theme, _, width, height| {
        let mut app = fake::backups();
        press(&mut app, KeyCode::Char('j'));
        app_buffer(app, theme, width, height)
    }),
    ("hub-storage", |theme, _, width, height| {
        app_buffer(fake::hub_storage(212.4), theme, width, height)
    }),
    ("hub-full", |theme, _, width, height| {
        app_buffer(fake::hub_storage(412.8), theme, width, height)
    }),
    ("remote-access", |theme, _, width, height| {
        app_buffer(fake::remote_access(), theme, width, height)
    }),
    ("backup-pick", |theme, _, width, height| {
        app_buffer(backup(0, &[]), theme, width, height)
    }),
    ("backup-linked", |theme, _, width, height| {
        app_buffer(backup(1, &[]), theme, width, height)
    }),
    ("backup-stop", |theme, _, width, height| {
        app_buffer(backup(1, &[KeyCode::Enter]), theme, width, height)
    }),
    ("backup-done", |theme, _, width, height| {
        let mut app = backup(0, &[]);
        let mut effects = app.update(Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
        let code = Ok(herder_protocol::CommandResult::HostPairing {
            code: "ABCDE-FGHJK".into(),
            expires_at: herder_protocol::Timestamp::UNIX_EPOCH,
        });
        for result in [code, Ok(herder_protocol::CommandResult::Applied)] {
            let Some(crate::app::Effect::Send { origin, .. }) = effects.pop() else {
                break;
            };
            effects = app.update(Msg::Sent { origin, result });
        }
        app_buffer(app, theme, width, height)
    }),
    ("resources", |theme, _, width, height| {
        let mut app = super::tests::mid_turn();
        fake::with_resources(&mut app, fake::host_resources(2), true);
        app_buffer(app, theme, width, height)
    }),
    ("fork", |theme, _, width, height| {
        let mut app = fake::hub();
        app.choose_row(crate::app::Row::Session {
            key: fake::key("v", "s2"),
            depth: 0,
        });
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('F'));
        app_buffer(app, theme, width, height)
    }),
    ("terminals", |theme, _, width, height| {
        let mut app = crate::terminal::app_tests::with_terminals();
        press(&mut app, KeyCode::Char('t'));
        press(&mut app, KeyCode::Char('j'));
        app_buffer(app, theme, width, height)
    }),
    ("live", |theme, _, width, height| {
        app_buffer(fake::live(), theme, width, height)
    }),
    ("live-expanded", |theme, _, width, height| {
        let mut app = fake::live();
        press(&mut app, KeyCode::Esc);
        for id in ["c3", "c4"] {
            app.chat.expanded.insert(herder_protocol::ItemId::new(id));
        }
        press(&mut app, KeyCode::Char('H'));
        app_buffer(app, theme, width, height)
    }),
];

/// [`fake::escalated`] in the inbox, two minutes after the escalation.
fn inbox() -> App {
    let mut app = fake::escalated();
    app.clock = Some(herder_protocol::Timestamp::from_second(320).unwrap());
    press(&mut app, KeyCode::Char('i'));
    app
}

/// An image of `bytes` loaded for the prompt, or why it could not be.
fn attached(app: &mut App, bytes: Result<usize, &str>) {
    let result = bytes
        .map(|bytes| herder_protocol::Image {
            media_type: "image/png".into(),
            data: herder_protocol::Bytes(vec![0; bytes]),
        })
        .map_err(str::to_owned);
    app.compose.loading += 1;
    app.update(Msg::Attached { word: None, result });
}

/// Presses `code`.
/// [`fake::chat`] with two images on its prompt, the cursor on it; with `missing`, the second
/// was found not backed up when opened, as in a session recovered from the hub.
fn attach_transcript(missing: bool) -> App {
    let mut app = fake::chat();
    let key = fake::key("h1", "s2");
    let session = app.sessions.get_mut(&key).unwrap();
    let mut first = None;
    for entry in &mut session.entries {
        if let crate::session::Entry::Item(item) = entry
            && let herder_protocol::ItemBody::UserMessage { attachments, .. } = &mut item.body
        {
            *attachments = [
                ("01J9A", "image/png", 348_160),
                ("01J9B", "image/jpeg", 1_258_291),
            ]
            .map(|(id, media_type, size)| herder_protocol::Attachment {
                attachment_id: herder_protocol::AttachmentId::new(id),
                media_type: media_type.into(),
                size,
                name: None,
            })
            .to_vec();
            first = Some(item.id.clone());
            break;
        }
    }
    if missing {
        session
            .not_backed_up
            .insert(herder_protocol::AttachmentId::new("01J9B"));
        app.notice = Some(herder_protocol::IMAGE_NOT_BACKED_UP.to_owned());
    }
    app.focus = crate::app::Focus::Transcript;
    app.chat.cursor = first;
    app.chat.reveal = true;
    app
}

/// [`fake::backups`] with the backup dialog open on machine `at`, then `keys` pressed.
fn backup(at: usize, keys: &[KeyCode]) -> App {
    let mut app = fake::backups();
    for _ in 0..at {
        press(&mut app, KeyCode::Char('j'));
    }
    let links = app.machine_panel.as_ref().map(|p| p.links.clone());
    press(&mut app, KeyCode::Char('b'));
    // As the machines answer again.
    if let (Some(panel), Some(links)) = (&mut app.machine_panel, links) {
        panel.links = links;
    }
    for key in keys {
        press(&mut app, *key);
    }
    app
}

fn press(app: &mut App, code: KeyCode) {
    app.update(Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

/// [`super::tests::mid_turn`], waiting on an approval, or with `question`, a question.
fn asking(question: bool) -> App {
    let mut app = super::tests::mid_turn();
    let since = herder_protocol::Timestamp::now().as_second() - 12;
    let body = if question {
        fake::question(
            "q1",
            "Which heading level for the API page?",
            &["h2 under Reference", "h1, its own page"],
        )
    } else {
        fake::approval("a1", "Bash: rm -rf target/")
    };
    fake::feed(
        &mut app,
        "h1",
        "s2",
        fake::at(fake::update("s2", 20, vec![body], Vec::new()), since),
    );
    app
}

fn gallery(theme: &Theme, mode: Mode, width: u16, height: u16, dialog: bool) -> Buffer {
    // The last column stays blank, as the TUI leaves it.
    let area = Rect::new(0, 0, width - 1, height);
    let mut buffer = Buffer::empty(Rect::new(0, 0, width, height));
    let glyphs = Glyphs::for_width(None, area.width);
    let ui = Ui::new(theme, glyphs);
    buffer.set_style(buffer.area, ui.base());
    let mut gallery = Gallery {
        dialog,
        ..Gallery::default()
    };
    let label = format!(
        "herder {}{}{}",
        mode.name(),
        glyphs.set().separator,
        glyphs.name()
    );
    gallery.draw(ui, area, &mut buffer, &label);
    buffer
}

fn app_buffer(mut app: App, theme: &Theme, width: u16, height: u16) -> Buffer {
    app.theme = theme.clone();
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| super::draw(frame, &mut app)).unwrap();
    terminal.backend().buffer().clone()
}

/// `buffer` as text with 24-bit SGR colours; the terminal's own colours are `theme`'s.
fn ansi(buffer: &Buffer, theme: &Theme) -> String {
    let resolve = |color: Color, default: Color| {
        if color == Color::Reset {
            default
        } else {
            color
        }
    };
    let mut out = String::new();
    let area = buffer.area;
    for y in area.top()..area.bottom() {
        let mut skip = 0;
        for x in area.left()..area.right() {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            let cell = &buffer[(x, y)];
            let mut fg = resolve(cell.fg, theme.text);
            let mut bg = resolve(cell.bg, theme.background);
            if cell.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut fg, &mut bg);
            }
            let _ = write!(out, "\x1b[0;{};{}", sgr(fg, false), sgr(bg, true));
            for (modifier, code) in [
                (Modifier::BOLD, 1),
                (Modifier::DIM, 2),
                (Modifier::ITALIC, 3),
                (Modifier::UNDERLINED, 4),
                (Modifier::CROSSED_OUT, 9),
            ] {
                if cell.modifier.contains(modifier) {
                    let _ = write!(out, ";{code}");
                }
            }
            out.push('m');
            out.push_str(cell.symbol());
            skip = crate::ui::width(cell.symbol()).saturating_sub(1);
        }
        out.push_str("\x1b[0m\n");
    }
    out
}

/// The SGR parameters for `color` as a foreground, or a background.
fn sgr(color: Color, background: bool) -> String {
    let base = if background { 40 } else { 30 };
    let named = |index: u8| {
        if index < 8 {
            format!("{}", base + index)
        } else {
            format!("{}", base + 60 + index - 8)
        }
    };
    match color {
        Color::Rgb(r, g, b) => format!("{};2;{r};{g};{b}", base + 8),
        Color::Indexed(index) => format!("{};5;{index}", base + 8),
        Color::Black => named(0),
        Color::Red => named(1),
        Color::Green => named(2),
        Color::Yellow => named(3),
        Color::Blue => named(4),
        Color::Magenta => named(5),
        Color::Cyan => named(6),
        Color::Gray => named(7),
        Color::DarkGray => named(8),
        Color::LightRed => named(9),
        Color::LightGreen => named(10),
        Color::LightYellow => named(11),
        Color::LightBlue => named(12),
        Color::LightMagenta => named(13),
        Color::LightCyan => named(14),
        Color::White => named(15),
        Color::Reset => format!("{}", base + 9),
    }
}

fn hex(color: Color) -> String {
    match color {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        _ => "#000000".to_owned(),
    }
}

/// Writes `<scene>-<width>-<mode>.png` for every scene, size and mode into
/// `$HERDER_SCREENSHOTS`.
#[test]
#[ignore = "run by scripts/screenshots.sh: needs freeze"]
fn screenshots() {
    let out = std::env::var_os("HERDER_SCREENSHOTS").expect("set HERDER_SCREENSHOTS");
    let out = Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    let only = std::env::var("HERDER_SCENES")
        .ok()
        .filter(|only| !only.is_empty());
    for (name, draw) in SCENES {
        if only
            .as_deref()
            .is_some_and(|only| !only.split(',').any(|scene| scene == name))
        {
            continue;
        }
        for mode in [Mode::Dark, Mode::Light] {
            let theme = Theme::herder(mode);
            for (width, height) in SIZES {
                let buffer = draw(&theme, mode, width, height);
                let stem = format!("{name}-{width}-{}", mode.name());
                let source = out.join(format!("{stem}.ansi"));
                std::fs::write(&source, ansi(&buffer, &theme)).unwrap();
                let status = Command::new("freeze")
                    .arg(&source)
                    .args(["--language", "ansi", "--window=false"])
                    .args(["--background", &hex(theme.background)])
                    .args(["--padding", "16", "--margin", "0", "--border.radius", "0"])
                    .args(["--font.size", "14", "--line-height", "1.15"])
                    .arg("--output")
                    .arg(out.join(format!("{stem}.png")))
                    // Given no terminal, freeze reads stdin too.
                    .stdin(Stdio::null())
                    .status()
                    .expect("run freeze: install it from github.com/charmbracelet/freeze");
                assert!(status.success(), "freeze failed on {stem}");
                std::fs::remove_file(&source).unwrap();
            }
        }
    }
}

/// Writes `frame-NN.png` into `$HERDER_FRAMES`: the dialogs driven key by key at 100
/// columns in the dark theme, for `scripts/screenshots.sh`'s GIF.
#[test]
#[ignore = "run by hand for a PR's GIF: needs freeze"]
fn frames() {
    let out = std::env::var_os("HERDER_FRAMES").expect("set HERDER_FRAMES");
    let out = Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    let theme = Theme::herder(Mode::Dark);
    let mut app = asking(false);
    super::tests::add_accounts(&mut app);
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    let mut keys = vec![
        None,
        Some(key(KeyCode::Right)),
        Some(key(KeyCode::Left)),
        Some(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL)),
        Some(key(KeyCode::Char('s'))),
        Some(key(KeyCode::Char('w'))),
        Some(key(KeyCode::Enter)),
        Some(key(KeyCode::Down)),
        Some(key(KeyCode::Down)),
        Some(key(KeyCode::Tab)),
    ];
    keys.extend("gpt-5".chars().map(|c| Some(key(KeyCode::Char(c)))));
    keys.extend(
        [
            KeyCode::Esc,
            KeyCode::Esc,
            KeyCode::Esc,
            KeyCode::Char('n'),
            KeyCode::Enter,
            KeyCode::Enter,
            KeyCode::Right,
            KeyCode::Tab,
            KeyCode::Tab,
            KeyCode::Right,
        ]
        .map(|code| Some(key(code))),
    );
    for (at, pressed) in keys.into_iter().enumerate() {
        if let Some(pressed) = pressed {
            app.update(Msg::Key(pressed));
        }
        let buffer = app_buffer_ref(&mut app, &theme, 100, 30);
        let source = out.join(format!("frame-{at:02}.ansi"));
        std::fs::write(&source, ansi(&buffer, &theme)).unwrap();
        let status = Command::new("freeze")
            .arg(&source)
            .args(["--language", "ansi", "--window=false"])
            .args(["--background", &hex(theme.background)])
            .args(["--padding", "16", "--margin", "0", "--border.radius", "0"])
            .args(["--font.size", "14", "--line-height", "1.15"])
            .arg("--output")
            .arg(out.join(format!("frame-{at:02}.png")))
            .stdin(Stdio::null())
            .status()
            .expect("run freeze");
        assert!(status.success());
        std::fs::remove_file(&source).unwrap();
    }
}

/// [`app_buffer`] without giving `app` up.
fn app_buffer_ref(app: &mut App, theme: &Theme, width: u16, height: u16) -> Buffer {
    app.theme = theme.clone();
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| super::draw(frame, app)).unwrap();
    terminal.backend().buffer().clone()
}

/// ANSI frames replayed by vhs for the limit-reset PR's short interaction recording.
#[test]
#[ignore = "run for the limit-reset PR with HERDER_FRAMES"]
fn limit_reset_frames() {
    let out = std::env::var_os("HERDER_FRAMES").expect("set HERDER_FRAMES");
    let out = Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    let theme = Theme::herder(Mode::Dark);
    let mut app = super::tests::limit_reset();
    for (index, text) in ["", "Continue with a smaller change."].iter().enumerate() {
        if !text.is_empty() {
            fake::type_text(&mut app, text);
        }
        let buffer = app_buffer_ref(&mut app, &theme, 100, 30);
        std::fs::write(
            out.join(format!("limit-{index}.ansi")),
            ansi(&buffer, &theme),
        )
        .unwrap();
    }
    press(&mut app, KeyCode::Enter);
    let key = app.open.clone().unwrap();
    fake::feed(
        &mut app,
        key.host_id.as_str(),
        key.session_id.as_str(),
        fake::update(
            key.session_id.as_str(),
            102,
            vec![
                fake::status(herder_protocol::SessionStatus::Running),
                herder_protocol::EventBody::TurnStarted {
                    turn_id: herder_protocol::TurnId::new("retry"),
                },
                herder_protocol::EventBody::ItemAdded {
                    item: herder_protocol::Item {
                        agent_message: None,
                        follow_up: None,
                        parent_call_id: None,
                        id: herder_protocol::ItemId::new("replacement"),
                        turn_id: herder_protocol::TurnId::new("retry"),
                        body: herder_protocol::ItemBody::UserMessage {
                            text: "Continue with a smaller change.".into(),
                            attachments: Vec::new(),
                        },
                    },
                },
            ],
            Vec::new(),
        ),
    );
    let buffer = app_buffer_ref(&mut app, &theme, 100, 30);
    std::fs::write(out.join("limit-2.ansi"), ansi(&buffer, &theme)).unwrap();
}

/// ANSI frames replayed by vhs for the hub storage PR's short recording: down the fleet to
/// the hub, whose disk then fills past the warning.
#[test]
#[ignore = "run for the hub storage PR with HERDER_FRAMES"]
fn hub_storage_frames() {
    let out = std::env::var_os("HERDER_FRAMES").expect("set HERDER_FRAMES");
    let out = Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    let theme = Theme::herder(Mode::Dark);
    let mut app = fake::hub_storage(212.4);
    press(&mut app, KeyCode::Char('k'));
    press(&mut app, KeyCode::Char('k'));
    let mut frames = Vec::new();
    for key in [None, Some('j'), Some('j')] {
        if let Some(key) = key {
            press(&mut app, KeyCode::Char(key));
        }
        frames.push(app_buffer_ref(&mut app, &theme, 100, 30));
    }
    let mut full = fake::hub_storage(412.8);
    frames.push(app_buffer_ref(&mut full, &theme, 100, 30));
    for (index, buffer) in frames.iter().enumerate() {
        std::fs::write(out.join(format!("hub-{index}.ansi")), ansi(buffer, &theme)).unwrap();
    }
}

// DS.20 audit scratch: not committed.
fn css(color: Color, default: &str) -> String {
    const ANSI16: [&str; 16] = [
        "#1d1f21", "#cc6666", "#7fb35a", "#d6a84a", "#5f8fd6", "#b07cc6", "#4fb3b3", "#c5c8c6",
        "#666a70", "#ff7b7b", "#a6e07a", "#f0c674", "#81a2ff", "#d7a6ef", "#8be3e3", "#ffffff",
    ];
    let idx = |i: u8| ANSI16[i as usize].to_owned();
    match color {
        Color::Reset => default.to_owned(),
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Indexed(i) if i < 16 => idx(i),
        Color::Indexed(_) => "#888".to_owned(),
        Color::Black => idx(0), Color::Red => idx(1), Color::Green => idx(2),
        Color::Yellow => idx(3), Color::Blue => idx(4), Color::Magenta => idx(5),
        Color::Cyan => idx(6), Color::Gray => idx(7), Color::DarkGray => idx(8),
        Color::LightRed => idx(9), Color::LightGreen => idx(10), Color::LightYellow => idx(11),
        Color::LightBlue => idx(12), Color::LightMagenta => idx(13), Color::LightCyan => idx(14),
        Color::White => idx(15),
    }
}

fn html(buffer: &Buffer, fg0: &str, bg0: &str) -> String {
    let mut out = String::new();
    let area = buffer.area;
    for y in area.top()..area.bottom() {
        let mut skip = 0;
        let mut cur = String::new();
        let mut run = String::new();
        for x in area.left()..area.right() {
            if skip > 0 { skip -= 1; continue; }
            let cell = &buffer[(x, y)];
            let mut fg = css(cell.fg, fg0);
            let mut bg = css(cell.bg, bg0);
            if cell.modifier.contains(Modifier::REVERSED) { std::mem::swap(&mut fg, &mut bg); }
            let mut st = format!("color:{fg};background:{bg}");
            if cell.modifier.contains(Modifier::BOLD) { st.push_str(";font-weight:bold"); }
            if cell.modifier.contains(Modifier::DIM) { st.push_str(";opacity:.6"); }
            if cell.modifier.contains(Modifier::ITALIC) { st.push_str(";font-style:italic"); }
            if cell.modifier.contains(Modifier::UNDERLINED) { st.push_str(";text-decoration:underline"); }
            if st != cur {
                if !run.is_empty() { let _ = write!(out, "<span style=\"{cur}\">{run}</span>"); }
                run.clear();
                cur = st;
            }
            run.push_str(&cell.symbol().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"));
            skip = crate::ui::width(cell.symbol()).saturating_sub(1);
        }
        if !run.is_empty() { let _ = write!(out, "<span style=\"{cur}\">{run}</span>"); }
        out.push('\n');
    }
    out
}

fn text(buffer: &Buffer) -> String {
    let mut out = String::new();
    let area = buffer.area;
    for y in area.top()..area.bottom() {
        let mut skip = 0;
        for x in area.left()..area.right() {
            if skip > 0 { skip -= 1; continue; }
            let s = buffer[(x, y)].symbol();
            out.push_str(s);
            skip = crate::ui::width(s).saturating_sub(1);
        }
        out.push('\n');
    }
    out
}

#[test]
#[ignore = "DS.20 audit scratch"]
fn audit() {
    let out = std::env::var_os("HERDER_AUDIT").expect("set HERDER_AUDIT");
    let out = Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    let themes: [(&str, Theme, Mode, &str, &str); 4] = [
        ("dark", Theme::herder(Mode::Dark), Mode::Dark, "#e6e6e6", "#111216"),
        ("light", Theme::herder(Mode::Light), Mode::Light, "#1c1c1c", "#ffffff"),
        ("ansi16", Theme::ansi(), Mode::Dark, "#c5c8c6", "#1d1f21"),
        ("nocolor", Theme::default(), Mode::Dark, "#c5c8c6", "#1d1f21"),
    ];
    for (tname, theme, mode, fg0, bg0) in &themes {
        let mut page = format!("<!doctype html><meta charset=utf-8><title>herder TUI before · {tname}</title><style>body{{background:#0b0b0d;color:#ddd;font:14px system-ui;margin:24px}}pre{{font:13px/1.2 'JetBrains Mono',ui-monospace,Menlo,monospace;display:inline-block;padding:12px;margin:0 16px 8px 0;vertical-align:top}}h2{{font-weight:500;margin:28px 0 8px}}nav a{{color:#8ab4ff;margin-right:10px}}</style><h1>herder TUI · before · {tname}</h1><nav>");
        for (name, _) in SCENES { let _ = write!(page, "<a href=#{name}>{name}</a>"); }
        page.push_str("</nav>");
        for (name, draw) in SCENES {
            let _ = write!(page, "<h2 id={name}>{name}</h2>");
            for (w, h) in [(100u16, 30u16), (45, 40)] {
                let buffer = draw(theme, *mode, w, h);
                if *tname == "dark" {
                    std::fs::write(out.join(format!("{name}-{w}.txt")), text(&buffer)).unwrap();
                }
                let _ = write!(page, "<pre style=\"background:{bg0}\">{}</pre>", html(&buffer, fg0, bg0));
            }
        }
        std::fs::write(out.join(format!("tui-before-{tname}.html")), page).unwrap();
    }
}

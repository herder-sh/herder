//! What shows while the app opens with nothing to show yet, as the Mac's launch splash:
//! herder.sh's pixel wordmark etched in row by row in its colour bands, then its tagline,
//! until the Board has sessions or the machines have answered, and never longer than a
//! moment.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

/// The wordmark's size in its own units, and its rows of 10.
const WIDTH: f64 = 600.0;
const HEIGHT: f64 = 140.0;
const ROWS: u32 = 14;
/// The splash's longest stay: one asleep machine must not hold an empty Board.
const LONGEST: Duration = Duration::from_millis(1500);
/// How long before the wordmark starts: a launch with a cached Board is over by then.
const BEFORE: Duration = Duration::from_millis(300);
/// A row's step, as the site's wordmark: 14 steps over 0.9 s.
const STEP: Duration = Duration::from_millis(65);

/// Each pixel run of site/index.html's `.wordmark` path: its left edge, row and width.
const RUNS: [(u16, u16, u16); 92] = [
    (10, 0, 50),
    (390, 0, 20),
    (0, 10, 60),
    (390, 10, 20),
    (0, 20, 20),
    (40, 20, 20),
    (390, 20, 20),
    (0, 30, 20),
    (40, 30, 20),
    (390, 30, 20),
    (40, 40, 70),
    (150, 40, 60),
    (240, 40, 20),
    (270, 40, 40),
    (340, 40, 70),
    (440, 40, 60),
    (530, 40, 20),
    (560, 40, 40),
    (40, 50, 80),
    (140, 50, 80),
    (240, 50, 70),
    (330, 50, 80),
    (430, 50, 80),
    (530, 50, 70),
    (40, 60, 20),
    (100, 60, 20),
    (140, 60, 20),
    (200, 60, 20),
    (240, 60, 30),
    (290, 60, 20),
    (330, 60, 20),
    (390, 60, 20),
    (430, 60, 20),
    (490, 60, 20),
    (530, 60, 30),
    (580, 60, 20),
    (40, 70, 20),
    (100, 70, 20),
    (140, 70, 20),
    (200, 70, 20),
    (240, 70, 20),
    (330, 70, 20),
    (390, 70, 20),
    (430, 70, 20),
    (490, 70, 20),
    (530, 70, 20),
    (40, 80, 20),
    (100, 80, 20),
    (140, 80, 80),
    (240, 80, 20),
    (330, 80, 20),
    (390, 80, 20),
    (430, 80, 80),
    (530, 80, 20),
    (40, 90, 20),
    (100, 90, 20),
    (140, 90, 80),
    (240, 90, 20),
    (330, 90, 20),
    (390, 90, 20),
    (430, 90, 80),
    (530, 90, 20),
    (40, 100, 20),
    (100, 100, 20),
    (140, 100, 20),
    (240, 100, 20),
    (330, 100, 20),
    (390, 100, 20),
    (430, 100, 20),
    (530, 100, 20),
    (40, 110, 20),
    (100, 110, 20),
    (140, 110, 20),
    (240, 110, 20),
    (330, 110, 20),
    (390, 110, 20),
    (430, 110, 20),
    (530, 110, 20),
    (40, 120, 20),
    (100, 120, 20),
    (140, 120, 80),
    (240, 120, 20),
    (330, 120, 80),
    (430, 120, 80),
    (530, 120, 20),
    (40, 130, 20),
    (100, 130, 20),
    (150, 130, 70),
    (240, 130, 20),
    (340, 130, 70),
    (440, 130, 70),
    (530, 130, 20),
];

/// The splash over the window. Cheap to clone.
// screen: splash
#[derive(Clone)]
pub struct Splash {
    ground: gtk::Box,
    tagline: gtk::Label,
    rows: Rc<Cell<u32>>,
    area: gtk::DrawingArea,
}

impl Splash {
    pub fn new() -> Self {
        let rows = Rc::new(Cell::new(0));
        let area = gtk::DrawingArea::builder()
            .content_width(240)
            .content_height((240.0 * HEIGHT / WIDTH) as i32)
            .halign(gtk::Align::Center)
            .build();
        let drawn = Rc::clone(&rows);
        area.set_draw_func(move |_, cairo, width, _| {
            let scale = f64::from(width) / WIDTH;
            // Pixel art: no seams between the rows.
            cairo.set_antialias(gtk::cairo::Antialias::None);
            for (x, y, run) in RUNS {
                if u32::from(y) >= drawn.get() * 10 {
                    continue;
                }
                let (r, g, b) = band(y);
                cairo.set_source_rgb(r, g, b);
                cairo.rectangle(
                    f64::from(x) * scale,
                    f64::from(y) * scale,
                    f64::from(run) * scale,
                    10.0 * scale,
                );
                // A failed fill only leaves the run out.
                let _ = cairo.fill();
            }
        });
        let tagline = gtk::Label::builder()
            .label("Every coding agent. Every account. Every machine.")
            .opacity(0.0)
            .css_classes(["caption", "dim-label"])
            .build();
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(24)
            .valign(gtk::Align::Center)
            .halign(gtk::Align::Center)
            .build();
        column.append(&area);
        column.append(&tagline);
        let ground = gtk::Box::builder()
            .hexpand(true)
            .vexpand(true)
            .css_classes(["splash"])
            .build();
        column.set_hexpand(true);
        ground.append(&column);
        ground.set_visible(false);
        ground.set_can_target(false);
        ground.update_property(&[gtk::accessible::Property::Label("herder")]);
        Self {
            ground,
            tagline,
            rows,
            area,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.ground
    }

    /// Shows the splash, etching the wordmark in, until [`Splash::hide`] or a moment passes.
    pub fn show(&self) {
        self.ground.set_visible(true);
        let splash = self.clone();
        glib::timeout_add_local_once(BEFORE, move || splash.etch());
        let splash = self.clone();
        glib::timeout_add_local_once(LONGEST, move || splash.hide());
    }

    /// Whether it shows now.
    pub fn shown(&self) -> bool {
        self.ground.get_visible()
    }

    /// Takes the splash away, its wordmark drawn or not.
    pub fn hide(&self) {
        self.ground.set_visible(false);
    }

    fn etch(&self) {
        if !self.shown() {
            return;
        }
        let animate = gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations());
        if !animate {
            self.rows.set(ROWS);
        }
        let splash = self.clone();
        glib::timeout_add_local(STEP, move || {
            let rows = (splash.rows.get() + 1).min(ROWS);
            splash.rows.set(rows);
            splash.area.queue_draw();
            if rows == ROWS {
                splash.tagline.set_opacity(1.0);
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }
}

/// The colour of the band row `y` is in, as the site's gradient stops fall.
fn band(y: u16) -> (f64, f64, f64) {
    let rgb: u32 = match y {
        0..40 => 0xBB9AF7,
        40..60 => 0x7AA2F7,
        60..90 => 0x7DCFFF,
        90..110 => 0x9ECE6A,
        _ => 0xE0AF68,
    };
    let channel = |shift: u32| f64::from((rgb >> shift) & 0xFF) / 255.0;
    (channel(16), channel(8), channel(0))
}

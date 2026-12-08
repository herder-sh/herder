//! A label with a name in it, as the Mac's `NameText`: the name moves whole to the next line
//! when it fits on one, and only when it is longer than a line breaks after a "-", "_", "@",
//! "." or "/" in it, so a name is never cut. Pango has no break that applies only when nothing
//! else fits, so the widget holds the text both ways and shows the one its width allows.

use adw::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, pango};

mod imp {
    use super::*;
    use std::cell::{OnceCell, RefCell};

    #[derive(Default)]
    pub struct NameLabel {
        /// The text with its name kept whole (`design::unbroken`).
        pub whole: OnceCell<gtk::Label>,
        /// The text breakable after a name's separators (`design::breakable`).
        pub split: OnceCell<gtk::Label>,
        /// The text's longest word, which has to fit a line to stay whole.
        pub name: RefCell<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for NameLabel {
        const NAME: &'static str = "HerderNameLabel";
        type Type = super::NameLabel;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for NameLabel {
        fn dispose(&self) {
            for label in [self.whole.get(), self.split.get()].into_iter().flatten() {
                label.unparent();
            }
        }
    }

    impl NameLabel {
        fn labels(&self) -> Option<(&gtk::Label, &gtk::Label)> {
            Some((self.whole.get()?, self.split.get()?))
        }

        /// Whether the name, drawn as the label draws it, fits `width`.
        fn fits(&self, width: i32) -> bool {
            let Some((whole, _)) = self.labels() else {
                return true;
            };
            let name = crate::design::unbroken(&self.name.borrow());
            width < 0 || whole.create_pango_layout(Some(&name)).pixel_size().0 <= width
        }
    }

    impl WidgetImpl for NameLabel {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some((whole, split)) = self.labels() else {
                return (0, 0, -1, -1);
            };
            if orientation == gtk::Orientation::Horizontal {
                // As narrow as the breakable text can go, as wide as the whole text wants.
                let (minimum, ..) = split.measure(orientation, -1);
                let (_, natural, ..) = whole.measure(orientation, -1);
                (minimum, natural.max(minimum), -1, -1)
            } else if self.fits(for_size) {
                whole.measure(orientation, for_size)
            } else {
                split.measure(orientation, for_size)
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let Some((whole, split)) = self.labels() else {
                return;
            };
            let fits = self.fits(width);
            whole.set_child_visible(fits);
            split.set_child_visible(!fits);
            let shown = if fits { whole } else { split };
            shown.allocate(width, height, baseline, None);
        }
    }
}

glib::wrapper! {
    /// A label whose name moves whole to the next line, or breaks between its parts when it is
    /// longer than a line; never cut.
    pub struct NameLabel(ObjectSubclass<imp::NameLabel>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl NameLabel {
    /// `text`, wrapping, with `classes` on it.
    pub fn new(text: &str, classes: &[&str]) -> Self {
        let widget: Self = glib::Object::new();
        let make = |shown: String| {
            let label = gtk::Label::new(Some(&shown));
            label.set_wrap(true);
            label.set_wrap_mode(pango::WrapMode::WordChar);
            label.set_xalign(0.0);
            for class in classes {
                label.add_css_class(class);
            }
            label.set_parent(&widget);
            label
        };
        let imp = widget.imp();
        let _ = imp.whole.set(make(crate::design::unbroken(text)));
        let _ = imp.split.set(make(crate::design::breakable(text)));
        imp.name.replace(
            text.split(' ')
                .max_by_key(|word| word.chars().count())
                .unwrap_or_default()
                .to_owned(),
        );
        widget.update_property(&[gtk::accessible::Property::Label(text)]);
        widget
    }

    /// Both ways of drawing the text, to style alike.
    pub fn labels(&self) -> impl Iterator<Item = &gtk::Label> {
        let imp = self.imp();
        [imp.whole.get(), imp.split.get()].into_iter().flatten()
    }

    /// Lines up both texts at `xalign` and justifies them to match.
    pub fn set_xalign(&self, xalign: f32) {
        let justify = if xalign >= 1.0 {
            gtk::Justification::Right
        } else {
            gtk::Justification::Left
        };
        for label in self.labels() {
            label.set_xalign(xalign);
            label.set_justify(justify);
        }
    }

    /// Whether it shows the text with its name whole, as last laid out.
    #[cfg(test)]
    pub fn shows_whole(&self) -> bool {
        self.imp()
            .whole
            .get()
            .is_some_and(|whole| whole.is_child_visible())
    }
}

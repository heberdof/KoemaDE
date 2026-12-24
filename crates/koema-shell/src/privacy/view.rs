//! The Ilha's privacy Widget as a view: a button with an icon for each thing in use, always in the
//! order microphone, camera, screen, and gone from the Ilha while nothing is. A microphone or a
//! camera that cannot be seen is there too, in the colour of the text and with a "?": gone, it would
//! read as one nobody uses. Every name given
//! with `add_css_class` here is a Tema's name for that element, documented in
//! `themes/koema-escuro.css`. The Painel de Configurações' preview of the Ilha builds the same
//! view from a made-up [`Uses`].

use gettextrs::gettext;
use gtk4::{self as gtk, gio, prelude::*};

use super::{Kind, Uses, Who};

/// The Tema's name for the Widget.
const CLASS: &str = "island-privacy";

/// The name of the Widget, which a screen reader reads before what it holds.
pub fn name() -> String {
    gettext("Privacidade")
}

/// A view showing `uses`: [`show_privacy`] changes it.
pub fn island_privacy(uses: &Uses) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    for kind in Kind::ALL {
        let icon = gtk::Image::from_gicon(&gio::ThemedIcon::from_names(kind.icons()));
        icon.add_css_class("island-privacy-icon");
        content.append(&icon);
        // Koema Comp is there while the Ilha is: the screen's is never lost
        if kind != Kind::Screen {
            content.append(&gtk::Label::new(Some("?")));
        }
    }
    let button = gtk::Button::builder().child(&content).build();
    button.add_css_class("flat");
    button.add_css_class(CLASS);
    button.update_property(&[gtk::accessible::Property::Label(&name())]);
    show_privacy(&button, uses);
    button
}

/// What the Widget shows in the Painel de Configurações' preview of the Ilha, standing still: the
/// microphone and the camera in use.
pub fn sample() -> Uses {
    let who = |name: &str| Who {
        name: name.to_owned(),
        icon: crate::volume::FALLBACK_ICON.to_owned(),
    };
    Uses {
        microphone: Some(vec![who("Firefox")]),
        camera: Some(vec![who("Firefox")]),
        screen: Some(false),
        ..Uses::default()
    }
}

/// Shows `uses` on a view made by [`island_privacy`]: the icon of each thing in use, that of one that
/// cannot be seen with its "?", and no other, the whole Widget gone while there is none, its tooltip and its description for a screen reader.
pub fn show_privacy(button: &gtk::Button, uses: &Uses) {
    let content = button.child().expect("the box of icons");
    let mut icons = Kind::ALL.into_iter();
    let mut kind = Kind::Microphone;
    for child in std::iter::successors(content.first_child(), |child| child.next_sibling()) {
        if child.is::<gtk::Label>() {
            child.set_visible(uses.is_lost(kind)); // of the icon before it
            continue;
        }
        kind = icons.next().expect("an icon for each kind");
        let lost = uses.is_lost(kind);
        child.set_visible(uses.is_in_use(kind) || lost);
        // the Tema's colour of each says that it is in use
        let class = format!("island-privacy-{}", kind.class());
        match lost {
            true => child.remove_css_class(&class),
            false => child.add_css_class(&class),
        }
    }
    button.set_visible(uses.any());
    let tooltip = uses.tooltip();
    button.set_tooltip_text(Some(tooltip.as_str()).filter(|tip| !tip.is_empty()));
    button.update_property(&[gtk::accessible::Property::Description(&uses.spoken())]);
}

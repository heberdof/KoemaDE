//! The Ilha's media Widget's options, in a section of the Ilha's page: the cover, the lyrics
//! (which go to the internet) and how the sung line looks. They are `media.toml`, which this
//! writes a key at a time and the Shell, which watches it, reads again.

use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, prelude::*};
use koema_config::{
    FileError,
    Model,
    media::{self, Color, Options, Size, Width},
};

use crate::{
    layout,
    network_view::{note, note_refused, wrapped},
    saving::asking,
};

struct State {
    options: RefCell<Options>,
    /// Set while the controls take the file's values, which their handlers must not write back.
    showing: Cell<bool>,
    apps: gtk::Box,
    /// Why what was chosen was not saved, in the line it was chosen in.
    why: gtk::Label,
    /// Puts the file's values in the controls.
    show: RefCell<Option<Weak<dyn Fn()>>>,
}

fn read() -> Options {
    koema_config::load(&koema_config::dir(), &Options::default()).config
}

impl State {
    /// Saves the options, changed by `control`.
    fn write(self: &Rc<Self>, control: &impl IsA<gtk::Widget>) {
        if self.showing.get() {
            return;
        }
        note(&self.why, None);
        let file = koema_config::dir().join(Options::FILE);
        let options = self.options.borrow().clone();
        let (state, control) = (self.clone(), control.upcast_ref::<gtk::Widget>().downgrade());
        let refused = move |answer: Result<(), &FileError>| {
            let Err(error) = answer else { return };
            let line = control.upgrade().and_then(|control| {
                std::iter::successors(control.parent(), |widget| widget.parent())
                    .find(|widget| widget.has_css_class(layout::LINE))
            });
            let show = state.show.borrow().as_ref().and_then(Weak::upgrade);
            if let Some(show) = show {
                show();
            }
            if let Some(line) = line.and_downcast::<gtk::Box>() {
                state.why.unparent();
                line.append(&state.why);
            }
            note_refused(&state.why, &error.reason);
        };
        let (result, _) = asking(|| media::save(&file, &options), refused.clone());
        if let Err(error) = result {
            eprintln!("{error}");
            // not from inside the switch's own signal: it would end on the value it was turned to
            gtk::glib::idle_add_local_once(move || refused(Err(&error)));
        }
    }
}

/// Dims a line whose option does nothing for now.
fn waits(line: &gtk::Box, waits: bool) {
    if waits {
        line.add_css_class("waits");
    } else {
        line.remove_css_class("waits");
    }
}

fn switch(name: &str, label: String) -> gtk::Switch {
    let switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
    switch.set_widget_name(name);
    switch.update_property(&[gtk::accessible::Property::Label(&label)]);
    super::switch_keys(&switch);
    switch
}

fn choice(name: &str, label: String, items: &[String]) -> gtk::DropDown {
    let list: Vec<&str> = items.iter().map(String::as_str).collect();
    let drop = gtk::DropDown::from_strings(&list);
    drop.set_valign(gtk::Align::Center);
    drop.set_widget_name(name);
    drop.update_property(&[gtk::accessible::Property::Label(&label)]);
    drop
}

/// The section: what the Widget fetches, and how the lyrics look.
pub fn section() -> gtk::Box {
    let (root, group) = layout::section(&gettext("Widget de mídia"));
    let state = Rc::new(State {
        options: RefCell::new(read()),
        showing: Cell::new(false),
        apps: gtk::Box::new(gtk::Orientation::Vertical, 0),
        why: wrapped(),
        show: RefCell::default(),
    });

    let line = layout::line(
        None,
        &gettext("Capas pela internet"),
        &gettext("Baixa a capa que o programa que toca anuncia por um endereço https. Nunca vai a endereços da rede de casa nem desta máquina, e só aceita imagem. Desligado, nada é pedido."),
    );
    let cover = switch("media-cover", gettext("Capas pela internet"));
    line.end.append(&cover);
    group.append(&line.root);

    let line = layout::line(
        None,
        &gettext("Mostrar a letra da música"),
        &gettext("A linha cantada aparece na Ilha, e a letra inteira no Painel de mídia, quando o programa que toca anuncia a letra. Sozinha, esta opção nunca vai à internet."),
    );
    let lyrics = switch("media-lyrics", gettext("Mostrar a letra da música"));
    line.end.append(&lyrics);
    group.append(&line.root);

    // the label says it goes to the internet, and to whom
    let label = gettext("Buscar na internet as que faltam (lrclib.net)");
    let line = layout::line(
        None,
        &label,
        &gettext("Só para a música cujo programa não anuncia a letra, e só dos aplicativos ligados abaixo. O título, o artista e a duração vão ao serviço; nada mais. Só vale com a opção acima ligada."),
    );
    let search = switch("media-lyrics-search", label.clone());
    line.end.append(&search);
    let search_line = line.root.clone();
    group.append(&line.root);

    let line = layout::line(
        None,
        &gettext("A letra no lugar do nome da música"),
        &gettext("A linha cantada toma o lugar do título e do artista; entre as linhas eles voltam."),
    );
    let in_title = switch("media-lyrics-in-title", gettext("A letra no lugar do nome da música"));
    line.end.append(&in_title);
    group.append(&line.root);

    let line = layout::line(None, &gettext("Tamanho da linha cantada"), "");
    let sizes = [gettext("Pequeno"), gettext("Médio"), gettext("Grande")];
    let size = choice("media-lyrics-size", gettext("Tamanho da linha cantada"), &sizes);
    line.end.append(&size);
    group.append(&line.root);

    let line = layout::line(None, &gettext("Largura da linha cantada"), "");
    let widths = [gettext("Segue a linha"), gettext("Curta"), gettext("Média"), gettext("Longa")];
    let width = choice("media-lyrics-width", gettext("Largura da linha cantada"), &widths);
    line.end.append(&width);
    group.append(&line.root);

    let line = layout::line(None, &gettext("Cor da linha cantada"), "");
    let colors = [gettext("A do texto"), gettext("Destaque do sistema"), gettext("Própria")];
    let color = choice("media-lyrics-color", gettext("Cor da linha cantada"), &colors);
    let picker = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::new()));
    picker.set_valign(gtk::Align::Center);
    picker.set_widget_name("media-lyrics-color-own");
    line.end.append(&picker);
    line.end.append(&color);
    group.append(&line.root);

    let line = layout::line(
        None,
        &gettext("Aplicativos"),
        &gettext("Os aplicativos vistos tocando. Um novo entra ligado; desligado, nada das músicas dele vai à internet. Vazia, aparece um quando tocar algo."),
    );
    line.strip.append(&state.apps);
    line.strip.set_visible(true);
    group.append(&line.root);

    // the file's values in the controls, whenever the page is shown
    let show = {
        let (state, cover, lyrics, search, search_line, in_title, size, width, color, picker) = (
            state.clone(), cover.clone(), lyrics.clone(), search.clone(), search_line.clone(), in_title.clone(), size.clone(),
            width.clone(), color.clone(), picker.clone(),
        );
        Rc::new(move || {
            state.showing.set(true);
            let o = read();
            if *state.options.borrow() != o {
                // the file has something else since: why that change was refused is of no use any more
                note(&state.why, None);
            }
            *state.options.borrow_mut() = o.clone();
            cover.set_active(o.cover);
            lyrics.set_active(o.lyrics);
            search.set_active(o.lyrics_search);
            // dimmed while the lyrics are off, and without effect: the Shell asks nothing then,
            // whatever this holds. Kept reachable, so the search can lead to it
            waits(&search_line, !o.lyrics);
            in_title.set_active(o.lyrics_in_title);
            size.set_selected(Size::VALUES.iter().position(|(s, _)| *s == o.size).unwrap_or(1) as u32);
            width.set_selected(Width::VALUES.iter().position(|(w, _)| *w == o.width).unwrap_or(0) as u32);
            color.set_selected(match o.color {
                Color::Text => 0,
                Color::Accent => 1,
                Color::Custom(_) => 2,
            });
            if let Color::Custom(hex) = &o.color
                && let Ok(rgba) = gdk::RGBA::parse(hex.as_str())
            {
                picker.set_rgba(&rgba);
            }
            picker.set_visible(matches!(o.color, Color::Custom(_)));
            while let Some(child) = state.apps.first_child() {
                state.apps.remove(&child);
            }
            if o.apps.is_empty() {
                let empty = gtk::Label::builder()
                    .label(gettext("Um aplicativo aparece aqui quando tocar algo."))
                    .xalign(0.0)
                    .wrap(true)
                    .build();
                state.apps.append(&empty);
            }
            for app in &o.apps {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                let name = gtk::Label::builder().label(app).xalign(0.0).hexpand(true).wrap(true).build();
                let on = switch(&format!("media-app-{app}"), format!("{} {app}", gettext("Letras para")));
                on.set_active(o.app_on(app));
                let (writer, app) = (state.clone(), app.clone());
                on.connect_active_notify(move |on| {
                    if writer.showing.get() {
                        return;
                    }
                    {
                        let mut options = writer.options.borrow_mut();
                        options.apps_off.retain(|off| *off != app);
                        if !on.is_active() {
                            options.apps_off.push(app.clone());
                        }
                    }
                    writer.write(on);
                });
                row.append(&name);
                row.append(&on);
                state.apps.append(&row);
            }
            state.showing.set(false);
        })
    };
    show();
    let read_again: Rc<dyn Fn()> = show.clone();
    *state.show.borrow_mut() = Some(Rc::downgrade(&read_again));
    root.connect_map(move |_| read_again());

    let on_switch = |f: fn(&mut Options, bool)| {
        let state = state.clone();
        move |switch: &gtk::Switch| {
            f(&mut state.options.borrow_mut(), switch.is_active());
            state.write(switch);
        }
    };
    let on = on_switch(|o, v| o.cover = v);
    cover.connect_active_notify(on);
    let on = on_switch(|o, v| o.lyrics = v);
    lyrics.connect_active_notify(on);
    let dim = search_line.clone();
    lyrics.connect_active_notify(move |l| waits(&dim, !l.is_active()));
    let on = on_switch(|o, v| o.lyrics_search = v);
    search.connect_active_notify(on);
    let on = on_switch(|o, v| o.lyrics_in_title = v);
    in_title.connect_active_notify(on);
    let s = state.clone();
    size.connect_selected_notify(move |d| {
        if let Some((size, _)) = Size::VALUES.get(d.selected() as usize) {
            s.options.borrow_mut().size = *size;
            s.write(d);
        }
    });
    let s = state.clone();
    width.connect_selected_notify(move |d| {
        if let Some((width, _)) = Width::VALUES.get(d.selected() as usize) {
            s.options.borrow_mut().width = *width;
            s.write(d);
        }
    });
    let (s, p) = (state.clone(), picker.clone());
    color.connect_selected_notify(move |d| {
        let chosen = match d.selected() {
            0 => Color::Text,
            1 => Color::Accent,
            _ => Color::Custom(hex(&p.rgba())),
        };
        p.set_visible(matches!(chosen, Color::Custom(_)));
        s.options.borrow_mut().color = chosen;
        s.write(d);
    });
    let s = state.clone();
    picker.connect_rgba_notify(move |p| {
        if matches!(s.options.borrow().color, Color::Custom(_)) {
            s.options.borrow_mut().color = Color::Custom(hex(&p.rgba()));
            s.write(p);
        }
    });
    root
}

fn hex(rgba: &gdk::RGBA) -> String {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(rgba.red()), byte(rgba.green()), byte(rgba.blue()))
}

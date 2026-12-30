//! What the pages of a service (Rede, Bluetooth, Energia, ...) add to [`layout::line`]: a line that
//! can be out of reach, as the lines of the options in a file are, with the reason in place of its
//! description. The line is the one the rule draws (the search reads it off the page, so a page of
//! a service is searched like any other); a service that is not there dims it, it does not take it
//! off the page.

use std::{cell::Cell, rc::Rc};

use gtk4::{self as gtk, glib, prelude::*};

use crate::layout::{self, Line};

/// A line for something in a list a service gives (a network in range, a paired device, an
/// update): the line the rule draws, which the search does not hold, as it finds options and not
/// what a list happens to have in it.
pub fn item(icon: Option<&str>, name: &str, description: &str) -> Line {
    let line = layout::line(icon, name, description);
    line.root.add_css_class(layout::ITEM);
    line
}

pub struct ServiceLine {
    pub line: Line,
    /// Why the line is out of reach, where its description is.
    why: gtk::Label,
    off: Cell<bool>,
}

impl ServiceLine {
    pub fn new(icon: &str, name: &str, description: &str) -> Self {
        let line = layout::line(Some(icon), name, description);
        let why = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .visible(false)
            .build();
        why.add_css_class("card-why");
        line.text.append(&why);
        Self {
            line,
            why,
            off: Cell::new(false),
        }
    }

    /// The line, to put in a card.
    pub fn root(&self) -> &gtk::Box {
        &self.line.root
    }

    /// What the option is, or what it says now (the state of a switch, the value of a fact): the
    /// description, which an empty text takes away.
    pub fn describe(&self, text: &str) {
        self.line.description.set_label(text);
        self.line
            .description
            .set_visible(!text.is_empty() && !self.off.get());
    }

    /// Out of reach (`Some(why)`, said where the description is, the controls off, the name and
    /// the icon dimmed) or back (`None`). Each control is switched on its own, not the places they
    /// are in, which is what an accessibility tree says of a control: so a page that wants one off
    /// for another reason says it after this.
    pub fn unavailable(&self, why: Option<&str>) {
        let off = why.is_some();
        self.off.set(off);
        if off {
            self.line.root.add_css_class("dimmed");
        } else {
            self.line.root.remove_css_class("dimmed");
        }
        self.line
            .description
            .set_visible(!off && !self.line.description.label().is_empty());
        self.why.set_label(why.unwrap_or_default());
        self.why.set_visible(off);
        for place in [&self.line.end, &self.line.strip] {
            let mut control = place.first_child();
            while let Some(widget) = control {
                widget.set_sensitive(!off);
                control = widget.next_sibling();
            }
        }
        crate::view::sync_notice(&self.line.root);
    }

    /// `switch` at the end of the line, which a click anywhere on the line turns.
    pub fn switch(&self, switch: &gtk::Switch) {
        switch.set_valign(gtk::Align::Center);
        self.line.end.append(switch);
        let click = gtk::GestureClick::new();
        let switch = switch.clone();
        click.connect_released(move |_, _, _, _| {
            if switch.is_sensitive() {
                switch.set_active(!switch.is_active());
            }
        });
        self.line.root.add_controller(click);
    }
}

/// Gives the keyboard to a line made by [`holding`].
pub fn hold(line: &gtk::Box) {
    line.set_focusable(true);
    line.grab_focus();
}

/// A line that may hold the keyboard: focusable only while it does (no stop for Tab), and Enter and
/// Space do nothing on it, not even start a search.
pub fn holding(line: &gtk::Box) {
    let focus = gtk::EventControllerFocus::new();
    focus.connect_leave(|focus| {
        if let Some(line) = focus.widget() {
            line.set_focusable(false);
        }
    });
    line.add_controller(focus);
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(|keys, key, _, _| {
        use gtk::gdk::Key;
        let on_line = keys.widget().is_some_and(|line| line.is_focus());
        let presses = [
            Key::space,
            Key::KP_Space,
            Key::Return,
            Key::KP_Enter,
            Key::ISO_Enter,
        ];
        match on_line && presses.contains(&key) {
            true => glib::Propagation::Stop,
            false => glib::Propagation::Proceed,
        }
    });
    line.add_controller(keys);
}

/// What a line says when it has the keyboard.
pub fn say(line: &gtk::Box, name: &str, more: &str) {
    let said = format!("{name}, {more}");
    line.update_property(&[gtk::accessible::Property::Label(&said)]);
}

thread_local! {
    /// When a button of [`acts`] last did, in microseconds.
    static ACTED: Cell<i64> = const { Cell::new(i64::MIN / 2) };
}

/// `button` acts on what `line` shows, and the keyboard goes to the line: a second Enter does not
/// do it again, nor whatever comes to be there when the lines are made again. Nor does the second
/// click of a double click, on this button or on the one that took its place.
pub fn acts(button: &gtk::Button, line: &gtk::Box, act: impl Fn() + 'static) {
    let line = line.downgrade();
    button.connect_clicked(move |button| {
        let double_click = i64::from(button.settings().gtk_double_click_time()) * 1000;
        let now = glib::monotonic_time();
        if now - ACTED.get() < double_click {
            return;
        }
        ACTED.set(now);
        if let Some(line) = line.upgrade() {
            hold(&line);
        }
        act();
    });
}

/// A row of a short list in a line (an app, a rule, a layout), with its buttons at the end.
pub fn row(name: &str) -> gtk::Box {
    let row = gtk::Box::builder()
        .spacing(8)
        .accessible_role(gtk::AccessibleRole::Group)
        .build();
    row.add_css_class("app-row");
    // for the keyboard to find it again
    row.set_widget_name(name);
    row.update_property(&[gtk::accessible::Property::Label(name)]);
    holding(&row);
    row
}

/// The row the keyboard goes to once such a list is made again, and which of its buttons: a row that
/// a button moved, and the same button of it.
pub type Refocus = Rc<Cell<Option<(usize, usize)>>>;

/// Makes the `rows` of such a list again with `make`. The keyboard goes where `refocus` says, on
/// another button of the row when that one cannot be used there. Else, if it was in the list, it
/// stays on its row, or on the one that took its place, or, with none left, on the option's line.
pub fn make_again(rows: &gtk::Box, refocus: &Refocus, make: impl FnOnce()) {
    let named = || -> Vec<(String, gtk::Box)> {
        let rows = children(rows).into_iter();
        rows.map(|row| (row.widget_name().into(), row)).collect()
    };
    let held = held(&named());
    crate::view::clear(rows);
    make();
    let lines = named();
    if let Some((index, kind)) = refocus.take() {
        let buttons = lines.get(index).map(|(_, row)| controls(row.upcast_ref()));
        let buttons = buttons.unwrap_or_default();
        if let Some(button) = (buttons.get(kind).into_iter().chain(&buttons)).find(|b| b.is_sensitive()) {
            button.grab_focus();
        }
    } else if let Some(held) = held
        && !hold_again(&held, &lines)
    {
        let mut above = rows.parent();
        while let Some(widget) = above {
            if widget.has_css_class(crate::layout::LINE) {
                return widget.downcast_ref().map_or((), hold);
            }
            above = widget.parent();
        }
    }
}

/// The rows of such a list, in its order.
pub fn children(rows: &gtk::Box) -> Vec<gtk::Box> {
    std::iter::successors(rows.first_child(), |row| row.next_sibling())
        .filter_map(|row| row.downcast().ok())
        .collect()
}

/// Where the keyboard is in a list of lines about to be made again.
pub struct Held<K> {
    key: K,
    at: usize,
    /// Which control of the line; none, the line itself.
    control: Option<usize>,
}

/// The controls of `line`, in its order.
fn controls(line: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut found = Vec::new();
    let mut child = line.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if widget.is_focusable() {
            found.push(widget);
        } else {
            found.extend(controls(&widget));
        }
    }
    found
}

/// The line that has the keyboard, by its key; asked before the lines go.
pub fn held<K: Clone>(lines: &[(K, gtk::Box)]) -> Option<Held<K>> {
    lines.iter().enumerate().find_map(|(at, (key, line))| {
        let control = controls(line.upcast_ref())
            .iter()
            .position(|control| control.is_focus());
        (line.is_focus() || control.is_some()).then(|| Held {
            key: key.clone(),
            at,
            control,
        })
    })
}

/// The keyboard back where it was, in the lines made again: on the same control, or on the line if
/// that one is off now. If the line went, on the one in its place, or the last, and not on a
/// button of it, which would act on something else. `false` when there is no line.
pub fn hold_again<K: PartialEq>(held: &Held<K>, lines: &[(K, gtk::Box)]) -> bool {
    if let Some((_, line)) = lines.iter().find(|(key, _)| *key == held.key) {
        let control = held
            .control
            .and_then(|control| controls(line.upcast_ref()).into_iter().nth(control))
            .filter(|control| control.is_sensitive());
        if !control.is_some_and(|control| control.grab_focus()) {
            hold(line);
        }
        return true;
    }
    let next = lines.get(held.at).or_else(|| lines.last());
    if let Some((_, line)) = next {
        hold(line);
    }
    next.is_some()
}

//! What the rows of the Ajustes rápidos with a switch share, whatever they switch: the head
//! (icon, title, the state in a line, the switch), the items below it, which scroll when they
//! are many, and the last error. What each shows is its source's.

use std::{cell::Cell, rc::Rc};

use gtk4::{self as gtk, gio, glib, pango, prelude::*};

use koema_shell::in_view::keep_in_view;

/// How high the items get before they scroll: the Painel must fit a small monitor.
const MAX_ITEMS_HEIGHT: i32 = 240;

/// The parts of a row that change. The row itself is the caller's to place; it is not kept
/// alive from here.
pub struct Row {
    row: glib::WeakRef<gtk::Box>,
    icon: gtk::Image,
    status: gtk::Label,
    switch: gtk::Switch,
    /// Where the items go, each made by [`item`].
    items: gtk::Box,
    scroll: gtk::ScrolledWindow,
    error: gtk::Label,
    /// Set while the switch is moved to where the service is, which asks for nothing.
    showing: Rc<Cell<bool>>,
}

/// What the head shows.
pub struct Head<'a> {
    pub icons: &'a [&'a str],
    pub status: &'a str,
    /// Whether there is something to switch: without it the row is dimmed.
    pub available: bool,
    pub on: bool,
    pub switchable: bool,
    /// Why the switch cannot be used though there is something to switch; empty otherwise.
    pub why: &'a str,
    pub error: Option<&'a str>,
}

impl Row {
    /// A row the Tema names `class`, titled `title`, whose switch moved by the user calls
    /// `switched`.
    pub fn new(class: &str, title: &str, switched: impl Fn(bool) + 'static) -> (gtk::Box, Self) {
        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            // a plain box says no name
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        row.add_css_class(class);
        // what it says when it has the keyboard itself (see `hold`), which it is no stop of Tab for
        row.update_property(&[gtk::accessible::Property::Label(title)]);
        let focus = gtk::EventControllerFocus::new();
        focus.connect_is_focus_notify(|focus| {
            if let Some(row) = focus.widget().filter(|_| !focus.is_focus()) {
                row.set_focusable(false);
            }
        });
        row.add_controller(focus);
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        head.add_css_class("quick-settings-head");
        let icon = gtk::Image::new();
        let status = gtk::Label::builder()
            .hexpand(true)
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        status.add_css_class("quick-settings-status");
        let switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
        switch.update_property(&[gtk::accessible::Property::Label(title)]);
        head.append(&icon);
        head.append(&gtk::Label::new(Some(title)));
        head.append(&status);
        head.append(&switch);
        let items = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let scroll = gtk::ScrolledWindow::builder()
            .child(&items)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(MAX_ITEMS_HEIGHT)
            .focusable(false)
            .build();
        let error = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(1)
            .visible(false)
            .build();
        error.add_css_class("quick-settings-error");
        row.append(&head);
        row.append(&scroll);
        row.append(&error);

        let showing = Rc::new(Cell::new(false));
        let shown = showing.clone();
        switch.connect_active_notify(move |switch| {
            if !shown.get() {
                switched(switch.is_active());
            }
        });
        let parts = Self {
            row: row.downgrade(),
            icon,
            status,
            switch,
            items,
            scroll,
            error,
            showing,
        };
        (row, parts)
    }

    /// For a Painel of its own: the state in a line goes under the title instead of beside it, and
    /// wraps instead of being cut. The words that say why there is nothing to switch must be read
    /// whole, and a long one must not widen the Painel.
    pub fn stack_status(&self) {
        self.status.set_ellipsize(pango::EllipsizeMode::None);
        self.status.set_wrap(true);
        self.status.set_wrap_mode(pango::WrapMode::WordChar);
        // what it asks for, not what it gets: it fills what the head leaves, and wraps there
        self.status.set_max_width_chars(12);
        self.status.set_hexpand(false);
        let (Some(head), Some(title)) = (
            self.status.parent().and_downcast::<gtk::Box>(),
            self.status.prev_sibling(),
        ) else {
            return;
        };
        let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        head.remove(&title);
        head.remove(&self.status);
        if let Some(title) = title.downcast_ref::<gtk::Label>() {
            title.set_xalign(0.0);
        }
        text.append(&title);
        text.append(&self.status);
        head.insert_child_after(&text, Some(&self.icon));
    }

    /// Shows `head`; `false` once the row is gone.
    pub fn show(&self, head: &Head) -> bool {
        let Some(row) = self.row.upgrade() else {
            return false;
        };
        self.icon.set_from_gicon(&gio::ThemedIcon::from_names(head.icons));
        self.status.set_label(head.status);
        self.showing.set(true);
        self.switch.set_active(head.on);
        self.showing.set(false);
        self.switch.set_sensitive(head.switchable);
        // for a screen reader, and for the pointer on a switch that cannot be used: the state,
        // or why
        let says = if head.why.is_empty() {
            head.status
        } else {
            head.why
        };
        self.switch
            .update_property(&[gtk::accessible::Property::Description(says)]);
        self.switch
            .set_tooltip_text((!head.why.is_empty()).then_some(head.why));
        row.set_sensitive(head.available);
        self.error.set_label(head.error.unwrap_or_default());
        self.error.set_visible(head.error.is_some());
        true
    }

    /// One button for each of `keys`, in their order, made by `make` when its key is new. A button
    /// stays its key's wherever that goes in the list, and so the keyboard stays on it; when the
    /// key of the one with the keyboard goes, the row has it.
    pub fn list<K: PartialEq>(
        &self,
        listed: &mut Vec<(K, gtk::Button)>,
        keys: Vec<K>,
        make: impl Fn(&K) -> gtk::Button,
    ) {
        keep_in_view(&self.items);
        listed.retain(|(key, button)| {
            let stays = keys.contains(key);
            if !stays {
                if button.is_focus() {
                    self.hold();
                }
                self.items.remove(button);
            }
            stays
        });
        let mut last = None;
        let mut next = Vec::with_capacity(keys.len());
        for key in keys {
            let button = match listed.iter().position(|(old, _)| *old == key) {
                Some(at) => listed.swap_remove(at).1,
                None => {
                    let button = make(&key);
                    self.items.append(&button);
                    button
                }
            };
            if button.prev_sibling() != last {
                self.items.reorder_child_after(&button, last.as_ref());
            }
            last = Some(button.clone().upcast::<gtk::Widget>());
            next.push((key, button));
        }
        *listed = next;
    }

    /// The keyboard on the row itself, where Enter does nothing: the next button would act on
    /// something else.
    pub fn hold(&self) {
        if let Some(row) = self.row.upgrade() {
            row.set_focusable(true);
            row.grab_focus();
        }
    }

    /// After the items changed: hidden when there are none, and the Painel as big as its
    /// content is now.
    pub fn fit(&self) {
        self.scroll.set_visible(self.items.first_child().is_some());
        // GTK's Tab goes no further than a scrolled window with nothing to stop on inside: with
        // every item off it is passed over
        let mut items = std::iter::successors(self.items.first_child(), |item| item.next_sibling());
        self.scroll.set_can_focus(items.any(|item| item.get_sensitive()));
        if let Some(row) = self.row.upgrade() {
            super::panel::fit(&row);
        }
    }
}

/// What an item shows.
pub struct Item<'a> {
    pub icons: &'a [&'a str],
    /// Words from outside, a device's or a network's: plain text.
    pub name: &'a str,
    /// A word on its state, or nothing.
    pub state: &'a str,
    /// Marked as the one in use.
    pub marked: bool,
    /// With a lock: it asks a password.
    pub locked: bool,
    /// Whether a click does something; if not, `why`, when there is a reason to give.
    pub clickable: bool,
    pub why: &'a str,
}

/// An item's button: its icon, its name, a lock and its state.
pub fn item() -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.append(&gtk::Image::new());
    let name = gtk::Label::builder()
        .hexpand(true)
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    content.append(&name);
    content.append(&gtk::Image::from_icon_name("changes-prevent-symbolic"));
    let state = gtk::Label::new(None);
    state.add_css_class("quick-settings-status");
    content.append(&state);
    let button = gtk::Button::builder().child(&content).build();
    button.add_css_class("flat");
    button.add_css_class("quick-settings-item");
    button
}

/// Shows `shown` on a button made by [`item`].
pub fn show_item(button: &gtk::Button, shown: &Item) {
    let content = button.child().unwrap();
    let icon = content.first_child().and_downcast::<gtk::Image>().unwrap();
    let name = icon.next_sibling().and_downcast::<gtk::Label>().unwrap();
    let lock = name.next_sibling().and_downcast::<gtk::Image>().unwrap();
    let state = lock.next_sibling().and_downcast::<gtk::Label>().unwrap();
    icon.set_from_gicon(&gio::ThemedIcon::from_names(shown.icons));
    name.set_label(shown.name);
    lock.set_visible(shown.locked);
    state.set_label(shown.state);
    let with_password = gettextrs::gettext("com senha");
    let said: Vec<&str> = [
        shown.state,
        if shown.locked { &with_password } else { "" },
        shown.why,
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect();
    button.update_property(&[
        gtk::accessible::Property::Label(shown.name),
        gtk::accessible::Property::Description(&said.join(". ")),
    ]);
    button.set_tooltip_text((!shown.why.is_empty()).then_some(shown.why));
    button.set_sensitive(shown.clickable);
    if shown.marked {
        button.add_css_class("connected");
    } else {
        button.remove_css_class("connected");
    }
}

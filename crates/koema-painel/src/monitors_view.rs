//! The Monitores page's view over [`Monitors`]: the drawing a monitor is dragged in, a section of
//! lines per monitor (on or off, resolution, refresh rate, scale, rotation, mirror) and the bar that
//! counts down to going back. What it shows, where a
//! monitor goes and what is written all come from the model.

use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_config::FileError;
use koema_painel::{
    Lead,
    monitors::{
        Change, Fit, Monitors, Place, ROTATIONS, lay_out, refresh_label, resolution_label, rotation_label,
        scale_label, scales,
    },
    query,
};

use crate::{
    layout::{self, Group},
    network_view::note_refused,
    saving::asking,
    service::ServiceLine,
};

/// Around the text of a monitor in the drawing, in pixels: at its sides, and over and under it.
const TEXT_MARGIN: (f64, f64) = (10.0, 8.0);

/// How long after it was last told of a key that was not let go is no longer taken to be down: it was let
/// go in another window. The key that made a change was told of just before.
const KEY_FORGOTTEN: Duration = Duration::from_secs(1);
/// How often the countdown is looked at.
const TICK: Duration = Duration::from_millis(250);

struct View {
    monitors: RefCell<Monitors>,
    window: gtk::ApplicationWindow,
    notice: gtk::Label,
    open: gtk::Button,
    /// Takes this set's entry out of the file, for Koema Comp's automatic arrangement.
    reset: gtk::Button,
    countdown: gtk::Box,
    seconds: gtk::Label,
    drawing: gtk::DrawingArea,
    cards: gtk::FlowBox,
    /// What the cards were made from: the same again leaves them alone, so that what a search holds
    /// of a line stays good and a list open is not closed.
    made_from: RefCell<String>,
    /// The line that takes the set's entry out of the file, with its section.
    reset_line: ServiceLine,
    drag: Cell<Option<Drag>>,
    /// Where the monitor dragged would go now.
    dragged: Cell<Option<(i32, i32)>>,
    /// The monitor the arrow keys move.
    selected: Cell<usize>,
    /// Where every monitor was when the arrow key now held was first pressed.
    moved_from: RefCell<Option<Vec<(i32, i32)>>>,
    ticking: Cell<bool>,
    reload_pending: Cell<bool>,
    /// The saves asked and the last one the disk answered: the screen reader is told nothing
    /// the disk may still take back.
    asked: Cell<u64>,
    answered: Cell<u64>,
    /// The countdown's question was said.
    question_said: Cell<bool>,
    /// When the countdown shown ends: another end is another question, to be brought into view.
    asks_until: Cell<Option<Instant>>,
    /// The last change was made in the drawing.
    from_the_drawing: Cell<bool>,
    /// When the key that is down was last told of, as it repeats.
    key_down_at: Cell<Option<Instant>>,
    /// The question waits for it to be let go to take the keyboard.
    takes_it_later: Cell<bool>,
    /// Where an arrow took a monitor, kept until the disk answers.
    moved_to: RefCell<Option<String>>,
    /// Why the last change was not saved, until the next.
    refused: RefCell<Option<Refusal>>,
    /// Koema Comp's last answer about the monitors, to see one plugged, unplugged or changed.
    seen: RefCell<Option<serde_json::Value>>,
    unanswered: query::Unanswered,
    file: RefCell<Vec<gio::FileMonitor>>,
}

/// The monitor dragged, its place when the drag began, and the drawing's fit then: the
/// drawing keeps its scale while a monitor moves.
#[derive(Clone, Copy)]
struct Drag {
    monitor: usize,
    from: (i32, i32),
    fit: Fit,
}

/// Why the last save was refused.
struct Refusal {
    reason: String,
    /// The arrangements the file had: with others it is not said any more.
    left: Option<String>,
}

/// Puts the page on `column`; closing `window` while a change waits goes back.
pub fn attach(column: &gtk::Box, window: &gtk::ApplicationWindow, dir: &Path) {
    let view = Rc::new(View {
        monitors: RefCell::new(Monitors::read(dir, None, None)),
        window: window.clone(),
        notice: gtk::Label::builder().xalign(0.0).wrap(true).build(),
        open: gtk::Button::with_label(&gettext("Abrir o arquivo")),
        reset: gtk::Button::with_label(&gettext("Voltar ao padrão")),
        countdown: gtk::Box::new(gtk::Orientation::Horizontal, 12),
        seconds: gtk::Label::builder().xalign(0.0).hexpand(true).wrap(true).build(),
        drawing: gtk::DrawingArea::builder()
            .content_height(260)
            .hexpand(true)
            .focusable(true)
            .css_classes(["monitor-drawing"])
            // with no role a drawing has no name for the screen reader either
            .accessible_role(gtk::AccessibleRole::Group)
            .build(),
        cards: gtk::FlowBox::builder()
            .css_classes(["monitor-cards"])
            .selection_mode(gtk::SelectionMode::None)
            // one under the other, each as wide as the column (see `show_cards`)
            .homogeneous(true)
            .max_children_per_line(1)
            .column_spacing(12)
            .row_spacing(12)
            .valign(gtk::Align::Start)
            .build(),
        made_from: RefCell::default(),
        reset_line: ServiceLine::new(
            "edit-undo-symbolic",
            &gettext("Voltar ao padrão"),
            &gettext("Tira do arquivo o arranjo destes monitores: o Koema Comp volta a arrumá-los sozinho."),
        ),
        drag: Cell::new(None),
        dragged: Cell::new(None),
        selected: Cell::new(0),
        moved_from: RefCell::default(),
        ticking: Cell::new(false),
        asked: Cell::default(),
        answered: Cell::default(),
        question_said: Cell::default(),
        asks_until: Cell::default(),
        from_the_drawing: Cell::default(),
        key_down_at: Cell::default(),
        takes_it_later: Cell::default(),
        moved_to: RefCell::default(),
        reload_pending: Cell::new(false),
        refused: RefCell::default(),
        seen: RefCell::default(),
        unanswered: query::Unanswered::default(),
        file: RefCell::default(),
    });
    view.build(column, dir);
    // asked as soon as the Painel is up, so that the lines of each monitor are there for the search
    // before the page is looked at
    glib::idle_add_local_once(glib::clone!(
        #[weak]
        view,
        move || view.ask()
    ));
    // the page is asked again each time it is shown: monitors may have come or gone
    column.connect_map(glib::clone!(
        #[weak]
        view,
        move |_| view.ask()
    ));
    // monitors plugged or changed while the page is open show without leaving it
    let weak = Rc::downgrade(&view);
    let page = column.downgrade();
    glib::timeout_add_seconds_local(2, move || {
        let (Some(view), Some(page)) = (weak.upgrade(), page.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        if page.is_mapped() && view.monitors_changed() {
            view.ask();
        }
        glib::ControlFlow::Continue
    });
    window.connect_close_request(glib::clone!(
        #[strong]
        view,
        move |_| {
            view.undo();
            glib::Propagation::Proceed
        }
    ));
    OPEN.set(Rc::downgrade(&view));
}

thread_local! {
    static OPEN: RefCell<Weak<View>> = RefCell::default();
}

/// Undoes the arrangement nobody confirmed yet, if any: the Painel is ending.
pub fn undo() {
    if let Some(view) = OPEN.with_borrow(Weak::upgrade) {
        view.undo();
    }
}

impl View {
    fn undo(&self) {
        if let Err(error) = self.monitors.borrow_mut().undo() {
            eprintln!(
                "{} {error}",
                gettext("Painel de Configurações: o arranjo anterior não foi gravado:")
            );
        }
    }

    fn build(self: &Rc<Self>, column: &gtk::Box, dir: &Path) {
        let notice = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        notice.add_css_class("card");
        self.notice.set_hexpand(true);
        self.notice.add_css_class("card-why");
        notice.append(&self.notice);
        self.open.set_valign(gtk::Align::Center);
        notice.append(&self.open);
        self.open.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                let Some(Lead::File(file)) = view
                    .monitors
                    .borrow()
                    .dimmed
                    .as_ref()
                    .and_then(|dimmed| dimmed.leads_to.clone())
                else {
                    return;
                };
                crate::view::open_file(&view.window, &file);
            }
        ));
        column.append(&notice);

        self.countdown.add_css_class("card");
        self.countdown.append(&self.seconds);
        let keep = gtk::Button::with_label(&gettext("Manter"));
        keep.add_css_class("suggested-action");
        // whoever comes back to the page with the question up starts on the other
        keep.add_css_class("keep");
        let undo = gtk::Button::with_label(&gettext("Desfazer"));
        for button in [&keep, &undo] {
            button.set_valign(gtk::Align::Center);
            self.countdown.append(button);
        }
        keep.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                view.monitors.borrow_mut().keep();
                view.show();
            }
        ));
        undo.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                // a second click before the card hides: nothing to undo, and nothing to say
                if view.monitors.borrow().seconds_left(Instant::now()).is_some() {
                    view.written(Monitors::undo, |view| view.say_back());
                }
            }
        ));
        column.append(&self.countdown);
        self.follow_the_keys(&self.window);

        let how = gettext(
            "O arranjo dos monitores: arraste um monitor para junto de outro, ou escolha um com \
             Espaço e mova com as setas.",
        );
        self.drawing.set_tooltip_text(Some(&how));
        self.drawing
            .update_property(&[gtk::accessible::Property::Label(&how)]);
        self.drawing.set_draw_func(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |area, cr, width, height| view.draw(area, cr, width, height)
        ));
        let drag = gtk::GestureDrag::new();
        drag.connect_drag_begin(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, x, y| view.drag_begin(x, y)
        ));
        drag.connect_drag_update(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, dx, dy| {
                view.dragged.set(
                    view.dragged_to(dx, dy)
                        .and_then(|(monitor, x, y)| view.monitors.borrow().snap(monitor, x, y)),
                );
                view.drawing.queue_draw();
            }
        ));
        drag.connect_drag_end(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, dx, dy| {
                let to = view.dragged_to(dx, dy).filter(|_| dx != 0.0 || dy != 0.0);
                view.drag.set(None);
                view.dragged.set(None);
                match to {
                    Some((monitor, x, y)) => view.apply(Change::Place { monitor, x, y }),
                    None => view.drawing.queue_draw(),
                }
            }
        ));
        self.drawing.add_controller(drag);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| view.key(key)
        ));
        keys.connect_key_released(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, key, _, _| view.let_go(key)
        ));
        self.drawing.add_controller(keys);
        // the arrow let go elsewhere never reaches the drawing: that move is not told later
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| drop(view.moved_from.take())
        ));
        self.drawing.add_controller(focus);
        let frame = gtk::Frame::builder().child(&self.drawing).build();
        frame.add_css_class("card");
        column.append(&frame);
        column.append(&self.cards);
        self.reset.set_valign(gtk::Align::Center);
        self.reset.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                view.from_the_drawing.set(false);
                view.written(|monitors| monitors.reset(Instant::now()), |_| {});
            }
        ));
        self.reset_line.line.end.append(&self.reset);
        // the section made with the view is only its box: its card is the line's
        let (arrangement, group) = layout::section(&gettext("Arranjo"));
        group.append(self.reset_line.root());
        column.append(&arrangement);

        let file = koema_config::file_in(
            dir,
            <koema_config::koema_comp::KoemaComp as koema_config::Model>::FILE,
        );
        let monitors: Vec<_> = koema_config::watched(file)
            .into_iter()
            .filter_map(|file| {
                gio::File::for_path(file)
                    .monitor_file(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
                    .ok()
            })
            .collect();
        for monitor in &monitors {
            let weak = Rc::downgrade(self);
            monitor.connect_changed(move |_, _, _, _| {
                let Some(view) = weak.upgrade() else { return };
                if !view.reload_pending.replace(true) {
                    let weak = weak.clone();
                    glib::timeout_add_local_once(koema_config::SAVE_SETTLE, move || {
                        if let Some(view) = weak.upgrade() {
                            view.reload_pending.set(false);
                            let now = view.monitors.borrow().in_the_file();
                            view.refused.borrow_mut().take_if(|refusal| refusal.left != now);
                            view.ask();
                        }
                    });
                }
            });
        }
        *self.file.borrow_mut() = monitors;
    }

    /// Whether Koema Comp's monitors are not what the page shows. Not while a list of a card is
    /// open: the cards made again would close it; the next look finds it.
    fn monitors_changed(&self) -> bool {
        let open = (self.cards.root().and_then(|root| root.focus())).is_some_and(|focus| {
            std::iter::successors(Some(focus), |w| w.parent()).any(|w| w.is::<gtk::Popover>())
        });
        let outputs = query::ask("outputs");
        !open && outputs.is_some() && outputs != *self.seen.borrow()
    }

    /// Asks Koema Comp again and reads the file again.
    fn ask(self: &Rc<Self>) {
        let outputs = query::ask("outputs");
        if self.seen.replace(outputs.clone()) != outputs {
            // the drag has a place in the list from before
            self.drag.set(None);
            self.dragged.set(None);
        }
        self.monitors
            .borrow_mut()
            .answered(query::ask("session"), outputs);
        self.show();
        let weak = Rc::downgrade(self);
        let answered = self.monitors.borrow().place != Place::Outside;
        self.unanswered.ask_again(answered, move || {
            if let Some(view) = weak.upgrade() {
                view.ask();
            }
        });
    }

    /// Shows the model as it is now.
    fn show(self: &Rc<Self>) {
        let monitors = self.monitors.borrow();
        let notice = match &monitors.dimmed {
            Some(dimmed) => Some(dimmed.why.clone()),
            None => (self.refused.borrow().as_ref())
                .map(|refusal| refusal.reason.clone())
                .or(monitors.notice()),
        };
        self.notice.set_label(notice.as_deref().unwrap_or_default());
        self.notice.parent().unwrap().set_visible(notice.is_some());
        self.open.set_visible(matches!(
            monitors.dimmed.as_ref().and_then(|d| d.leads_to.as_ref()),
            Some(Lead::File(_))
        ));
        let now = Instant::now();
        self.reset_line
            .unavailable(monitors.dimmed.as_ref().map(|dimmed| dimmed.why.as_str()));
        self.reset
            .set_sensitive(monitors.dimmed.is_none() && monitors.written());
        let waiting = monitors.seconds_left(now).is_some();
        let until = monitors.deadline();
        let asks = self.asks_until.replace(until) != until && waiting;
        if !waiting && self.countdown.focus_child().is_some() {
            self.keyboard_to_the_drawing();
        }
        self.countdown.set_visible(waiting);
        self.show_seconds(&monitors, now);
        if !waiting {
            self.question_said.set(false);
        }
        self.drawing
            .parent()
            .unwrap()
            .set_visible(!monitors.layout.is_empty());
        self.drawing.queue_draw();
        drop(monitors);
        self.say_selected();
        self.show_cards();
        if asks {
            self.bring_the_question();
        }
    }

    /// The keyboard from the question, which goes, to what is under it. The page does not move: a click
    /// or a key already on its way would do something else to a monitor.
    fn keyboard_to_the_drawing(&self) {
        let page = self.drawing.ancestor(gtk::Viewport::static_type());
        let page = page.and_downcast::<gtk::Viewport>();
        page.iter().for_each(|page| page.set_scroll_to_focus(false));
        self.drawing.grab_focus();
        page.iter().for_each(|page| page.set_scroll_to_focus(true));
    }

    /// The question of a countdown that starts, at the top of the page, for whoever made the change
    /// further down: the page scrolls just enough to show it whole, and the keyboard goes to
    /// "Desfazer", so that an Enter already on its way keeps nothing that nobody saw. A change made in
    /// the drawing leaves the keyboard there: an arrow moves the monitor again and again.
    fn bring_the_question(&self) {
        if !self.countdown.is_mapped() {
            return;
        }
        // it has its place in the page only once a frame was laid out with it
        let laid_out = Cell::new(false);
        self.countdown.add_tick_callback(move |question, _| {
            if !laid_out.replace(true) {
                return glib::ControlFlow::Continue;
            }
            let page = question.ancestor(gtk::Viewport::static_type());
            if let Some(page) = page.and_downcast::<gtk::Viewport>() {
                page.scroll_to(question, None);
            }
            glib::ControlFlow::Break
        });
        // the key that made the change, still down, would press "Desfazer" as it repeats
        let takes_it = !self.from_the_drawing.get();
        let down = self.key_down_at.get().is_some_and(|at| at.elapsed() < KEY_FORGOTTEN);
        self.takes_it_later.set(takes_it && down);
        if takes_it && !down {
            self.question_takes_the_keyboard();
        }
    }

    fn question_takes_the_keyboard(&self) {
        if self.countdown.is_mapped()
            && let Some(undo) = self.countdown.last_child()
        {
            undo.grab_focus();
        }
    }

    /// Knows whether a key is down from what `from` is told: the window, or what a list opens over it,
    /// which has the keyboard to itself.
    fn follow_the_keys(self: &Rc<Self>, from: &impl IsA<gtk::Widget>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, _, _, _| {
                view.key_down(true);
                glib::Propagation::Proceed
            }
        ));
        keys.connect_key_released(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, _, _, _| view.key_down(false)
        ));
        from.add_controller(keys);
    }

    fn key_down(&self, down: bool) {
        self.key_down_at.set(down.then(Instant::now));
        if !down && self.takes_it_later.take() {
            self.question_takes_the_keyboard();
        }
    }

    fn show_seconds(&self, monitors: &Monitors, now: Instant) {
        if let Some(seconds) = monitors.seconds_left(now) {
            self.seconds.set_label(
                &gettext("Manter esta configuração? Sem resposta, a anterior volta em {n} s.")
                    .replace("{n}", &seconds.to_string()),
            );
        }
    }

    /// A card per monitor plugged in, made again from the model.
    fn show_cards(self: &Rc<Self>) {
        // the same model makes the same cards
        let made_from = format!("{:?}", self.monitors.borrow());
        if *self.made_from.borrow() == made_from {
            return;
        }
        *self.made_from.borrow_mut() = made_from;
        // the control with the keyboard, by its name, to give it back once made again
        let focused = (self.cards.root().and_then(|root| root.focus()))
            .and_then(|widget| {
                std::iter::successors(Some(widget), |w| w.parent())
                    .find(|w| w.widget_name().starts_with("monitor-"))
            })
            .map(|widget| widget.widget_name());
        self.cards.remove_all();
        let monitors = self.monitors.borrow();
        // one under the other, each as wide as the drawing above: a line of the rule needs it
        self.cards.set_max_children_per_line(1);
        let changeable = monitors.dimmed.is_none();
        let fixed = monitors.fixed();
        for (index, screen) in monitors.layout.iter().enumerate() {
            // a section for the monitor: its name over a card of lines
            // two monitors of one make and model are told apart in the title too
            let title = monitors.title(index);
            let (card, group) = layout::section(&title);
            let on = gtk::Switch::builder()
                .active(screen.monitor.enabled)
                .valign(gtk::Align::Center)
                .build();
            crate::view::switch_keys(&on);
            // which output it is, as the system names it: what tells two monitors of one make apart
            let output = ServiceLine::new(
                "video-display-symbolic",
                &gettext("Saída"),
                &screen.output.connector,
            );
            group.append(output.root());
            let line = ServiceLine::new(
                "system-shutdown-symbolic",
                &gettext("Ligado"),
                &gettext("Liga ou desliga este monitor."),
            );
            line.switch(&on);
            on.update_property(&[gtk::accessible::Property::Label(&format!(
                "{} {}",
                gettext("Ligado:"),
                title
            ))]);
            let cannot_turn_off = match (screen.monitor.enabled, monitors.can_turn_off(index)) {
                (true, Err(why)) => Some(why),
                _ => None,
            };
            let switch_why = cannot_turn_off.or_else(|| monitors.fixed_why());
            line.unavailable(switch_why.as_deref());
            on.set_sensitive(changeable && !fixed && switch_why.is_none());
            group.append(line.root());
            // why the lists are out of reach, said where each one is: not the switch's reason
            let why = monitors.lists_why(index);

            let mirrored = monitors.mirrored(index);
            let (width, height, refresh) = screen.mode();
            let resolutions = screen.resolutions();
            let rates = screen.refresh_rates();
            let all_scales = scales();
            let resolution = self.choice(
                &group,
                (
                    &gettext("Resolução"),
                    &gettext("O tamanho da imagem, em pontos."),
                    "video-display-symbolic",
                ),
                why.as_deref(),
                resolutions.iter().map(|&size| resolution_label(size)).collect(),
                resolutions.iter().position(|&size| size == (width, height)),
                changeable && !fixed && screen.monitor.enabled,
            );
            let rate = self.choice(
                &group,
                (
                    &gettext("Taxa de atualização"),
                    &gettext("Quantas vezes por segundo a imagem se renova."),
                    "view-refresh-symbolic",
                ),
                why.as_deref(),
                rates.iter().map(|&mhz| refresh_label(mhz)).collect(),
                rates.iter().position(|&mhz| mhz == refresh),
                changeable && !fixed && screen.monitor.enabled,
            );
            let scale = self.choice(
                &group,
                (
                    &gettext("Escala"),
                    &gettext("Aumenta ou diminui tudo o que aparece neste monitor."),
                    "zoom-fit-best-symbolic",
                ),
                why.as_deref(),
                all_scales.iter().map(|&scale| scale_label(scale)).collect(),
                all_scales.iter().position(|&scale| scale == screen.monitor.scale),
                changeable && screen.monitor.enabled && mirrored.is_none(),
            );
            let rotation = self.choice(
                &group,
                (
                    &gettext("Rotação"),
                    &gettext("Gira a imagem do monitor."),
                    "object-rotate-right-symbolic",
                ),
                why.as_deref(),
                ROTATIONS.iter().map(|&degrees| rotation_label(degrees)).collect(),
                ROTATIONS
                    .iter()
                    .position(|&degrees| degrees == screen.monitor.rotation),
                changeable && !fixed && screen.monitor.enabled,
            );
            // "Não", then the monitors it can show the picture of
            let sources = monitors.mirror_choices(index);
            let mut names = vec![gettext("Não")];
            names.extend(sources.iter().map(|&source| {
                let other = &monitors.layout[source];
                format!("{} ({})", other.name(), other.output.connector)
            }));
            let mirror = self.choice(
                &group,
                (
                    &gettext("Espelhar"),
                    &gettext("Mostra neste monitor a imagem de outro."),
                    "view-dual-symbolic",
                ),
                why.as_deref(),
                names,
                Some(
                    mirrored
                        .and_then(|of| sources.iter().position(|&s| s == of))
                        .map_or(0, |p| p + 1),
                ),
                changeable && !fixed && (mirrored.is_some() || !sources.is_empty()),
            );

            let weak = Rc::downgrade(self);
            on.connect_active_notify(move |on| {
                if let Some(view) = weak.upgrade() {
                    view.apply(Change::Enabled {
                        monitor: index,
                        on: on.is_active(),
                    });
                }
            });
            let weak = Rc::downgrade(self);
            resolution.connect_selected_notify(move |list| {
                if let (Some(view), Some(&(width, height))) =
                    (weak.upgrade(), resolutions.get(list.selected() as usize))
                {
                    view.apply(Change::Resolution {
                        monitor: index,
                        width,
                        height,
                    });
                }
            });
            let weak = Rc::downgrade(self);
            rate.connect_selected_notify(move |list| {
                if let (Some(view), Some(&mhz)) = (weak.upgrade(), rates.get(list.selected() as usize)) {
                    view.apply(Change::Refresh { monitor: index, mhz });
                }
            });
            let weak = Rc::downgrade(self);
            scale.connect_selected_notify(move |list| {
                if let (Some(view), Some(&scale)) = (weak.upgrade(), all_scales.get(list.selected() as usize))
                {
                    view.apply(Change::Scale {
                        monitor: index,
                        scale,
                    });
                }
            });
            let weak = Rc::downgrade(self);
            rotation.connect_selected_notify(move |list| {
                if let (Some(view), Some(&rotation)) =
                    (weak.upgrade(), ROTATIONS.get(list.selected() as usize))
                {
                    view.apply(Change::Rotation {
                        monitor: index,
                        rotation,
                    });
                }
            });
            let weak = Rc::downgrade(self);
            mirror.connect_selected_notify(move |list| {
                let selected = list.selected();
                if let (Some(view), true) = (weak.upgrade(), selected != gtk::INVALID_LIST_POSITION) {
                    let of = (selected as usize)
                        .checked_sub(1)
                        .and_then(|i| sources.get(i).copied());
                    view.apply(Change::Mirror { monitor: index, of });
                }
            });
            for (kind, control) in [
                ("on", on.upcast_ref::<gtk::Widget>()),
                ("resolution", resolution.upcast_ref()),
                ("rate", rate.upcast_ref()),
                ("scale", scale.upcast_ref()),
                ("rotation", rotation.upcast_ref()),
                ("mirror", mirror.upcast_ref()),
            ] {
                control.set_widget_name(&format!("monitor-{index}-{kind}"));
            }
            let child = gtk::FlowBoxChild::builder()
                .child(&card)
                .focusable(false)
                .valign(gtk::Align::Start)
                .build();
            self.cards.append(&child);
        }
        if let Some(widget) = focused.and_then(|name| named(self.cards.upcast_ref(), &name)) {
            widget.grab_focus();
        }
    }

    /// A line of `group` with a name, what it is for and an icon, and a list of `labels`, `selected`
    /// chosen; out of reach (`sensitive` false) it says `why`, if there is a reason.
    fn choice(
        self: &Rc<Self>,
        group: &Group,
        (name, about, icon): (&str, &str, &str),
        why: Option<&str>,
        labels: Vec<String>,
        selected: Option<usize>,
        sensitive: bool,
    ) -> gtk::DropDown {
        let line = ServiceLine::new(icon, name, about);
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let list = gtk::DropDown::from_strings(&labels);
        list.set_valign(gtk::Align::Center);
        list.set_selected(selected.map_or(gtk::INVALID_LIST_POSITION, |s| s as u32));
        list.update_property(&[gtk::accessible::Property::Label(name)]);
        line.line.end.append(&list);
        line.unavailable((!sensitive).then_some(why).flatten());
        list.set_sensitive(sensitive);
        let mut parts = std::iter::successors(list.first_child(), |part| part.next_sibling());
        if let Some(opened) = parts.find(|part| part.is::<gtk::Popover>()) {
            self.follow_the_keys(&opened);
        }
        group.append(line.root());
        list
    }
    /// Gives the model a change and shows what it wrote.
    fn apply(self: &Rc<Self>, change: Change) {
        self.from_the_drawing.set(matches!(change, Change::Place { .. }));
        self.written(|monitors| monitors.change(change, Instant::now()), |_| {});
    }

    /// Has the model write, and says at the top of the page why it was not saved, now or later.
    fn saving<T>(
        self: &Rc<Self>,
        make: impl FnOnce(&mut Monitors) -> Result<T, FileError>,
        saved: impl Fn(&Rc<Self>) + 'static,
    ) -> Result<T, FileError> {
        *self.refused.borrow_mut() = None;
        let weak = Rc::downgrade(self);
        let saved = Rc::new(saved);
        let number = self.asked.get() + 1;
        let answer = {
            let saved = saved.clone();
            move |answer: Result<(), &FileError>| {
                let Some(view) = weak.upgrade() else {
                    return;
                };
                view.answered.set(view.answered.get().max(number));
                match answer {
                    Ok(()) => {
                        saved(&view);
                        view.say_saved();
                    }
                    Err(error) => {
                        view.moved_to.take();
                        view.not_saved(error);
                        view.monitors.borrow_mut().refused();
                        view.ask();
                    }
                }
            }
        };
        let (result, waits) = asking(|| make(&mut self.monitors.borrow_mut()), answer);
        if waits {
            self.asked.set(number);
        } else if result.is_ok() {
            saved(self);
            self.say_saved();
        }
        if let Err(error) = &result {
            // the change is in the model by now, and nothing was written
            self.monitors.borrow_mut().reload();
            self.not_saved(error);
        }
        result
    }

    fn not_saved(&self, error: &FileError) {
        *self.refused.borrow_mut() = Some(Refusal {
            reason: error.reason.clone(),
            left: self.monitors.borrow().in_the_file(),
        });
        note_refused(&self.notice, &error.reason);
        // the cards are made again even from the same model: the list the person chose in is not it
        self.made_from.borrow_mut().clear();
    }

    /// Told to a screen reader alone, after what the page is about to show: the keyboard moving to the
    /// question, or back from it, is read too, and would cut short what was said before it.
    fn say(&self, said: &str) {
        let (drawing, said) = (self.drawing.clone(), said.to_owned());
        glib::idle_add_local_full(glib::Priority::LOW, move || {
            koema_shell::accessibility::announce(&drawing, &said);
            glib::ControlFlow::Break
        });
    }

    fn say_back(&self) {
        self.say(&gettext("A configuração anterior voltou."));
    }

    /// Shows the model after it wrote, or why it could not; and counts down while a change
    /// waits.
    fn written(
        self: &Rc<Self>,
        make: impl FnOnce(&mut Monitors) -> Result<(), FileError>,
        done: impl Fn(&Rc<Self>) + 'static,
    ) {
        let saved = self.saving(make, done);
        if let Err(error) = &saved {
            eprintln!(
                "{} {error}",
                gettext("Painel de Configurações: o arranjo não foi gravado:")
            );
        }
        // not inside the handler of a widget the cards made again would take away
        let view = self.clone();
        glib::idle_add_local_once(move || view.show());
        if self.ticking.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(TICK, move || {
            let Some(view) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let now = Instant::now();
            let over = view.monitors.borrow().seconds_left(now) == Some(0);
            let went_back = match over {
                true => view.saving(|monitors| monitors.tick(now), |view| view.say_back()),
                false => Ok(false),
            };
            match went_back {
                Ok(true) | Err(_) => view.show(),
                Ok(false) => view.show_seconds(&view.monitors.borrow(), now),
            }
            if let Err(error) = went_back {
                eprintln!(
                    "{} {error}",
                    gettext("Painel de Configurações: o arranjo anterior não foi gravado:")
                );
            }
            let waiting = view.monitors.borrow().seconds_left(now).is_some();
            view.ticking.set(waiting);
            match waiting {
                true => glib::ControlFlow::Continue,
                false => glib::ControlFlow::Break,
            }
        });
    }

    fn draw(&self, area: &gtk::DrawingArea, cr: &gtk::cairo::Context, width: i32, height: i32) {
        let mut monitors = self.monitors.borrow().clone();
        let (width, height) = (f64::from(width), f64::from(height));
        let mut fit = match self.drag.get() {
            Some(drag) => {
                if let Some(at) = self.dragged.get() {
                    let screen = &mut monitors.layout[drag.monitor].monitor;
                    (screen.x, screen.y) = at;
                }
                monitors.fit_dragging(drag.fit, width, height)
            }
            None => monitors.fit(width, height),
        };
        let line = f64::from(area.create_pango_layout(Some("X")).pixel_size().1);
        fit.label = 3.0 * line + 2.0 * TEXT_MARGIN.1;
        let color = area.color();
        let (r, g, b) = (
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
        );
        let moving = self.drag.get().map(|drag| drag.monitor);
        let focused = area.has_focus().then(|| self.selected.get());
        for drawn in monitors.drawn(&fit) {
            let lit = Some(drawn.monitor) == moving || Some(drawn.monitor) == focused;
            cr.save().ok();
            cr.rectangle(
                drawn.x + 1.0,
                drawn.y + 1.0,
                drawn.width - 2.0,
                drawn.height - 2.0,
            );
            // a mirror is dimmed: it is drawn over its source
            cr.set_source_rgba(
                r,
                g,
                b,
                if drawn.mirror {
                    0.04
                } else if lit {
                    0.25
                } else {
                    0.1
                },
            );
            cr.fill_preserve().ok();
            cr.set_source_rgba(
                r,
                g,
                b,
                if drawn.mirror {
                    0.3
                } else if lit {
                    0.9
                } else {
                    0.5
                },
            );
            cr.set_line_width(2.0);
            cr.stroke_preserve().ok();
            cr.clip();
            cr.set_source_rgba(r, g, b, 1.0);
            // the lines there is room for, the connector first
            let mut top = drawn.y + TEXT_MARGIN.1;
            for (text, connector) in drawn.lines() {
                let line = area.create_pango_layout(Some(text));
                lay_out(&line, drawn.width - 2.0 * TEXT_MARGIN.0, connector);
                let height = f64::from(line.pixel_size().1);
                if top + height > drawn.y + drawn.text {
                    break;
                }
                cr.move_to(drawn.x + TEXT_MARGIN.0, top);
                pangocairo::functions::show_layout(cr, &line);
                top += height;
            }
            cr.restore().ok();
        }
    }

    fn drag_begin(&self, x: f64, y: f64) {
        let monitors = self.monitors.borrow();
        if monitors.dimmed.is_some() || monitors.fixed() {
            return;
        }
        let fit = monitors.fit(f64::from(self.drawing.width()), f64::from(self.drawing.height()));
        if let Some(monitor) = monitors.hit(&fit, x, y) {
            let screen = &monitors.layout[monitor].monitor;
            self.drag.set(Some(Drag {
                monitor,
                from: (screen.x, screen.y),
                fit,
            }));
            self.selected.set(monitor);
            self.say_selected();
            // the arrow keys move the monitor clicked
            self.drawing.grab_focus();
        }
    }

    /// The monitor dragged and where to, in logical pixels, `dx` and `dy` from where it began.
    fn dragged_to(&self, dx: f64, dy: f64) -> Option<(usize, i32, i32)> {
        let Drag {
            monitor,
            from: (x, y),
            fit,
        } = self.drag.get()?;
        let step = |d: f64| (d / fit.factor).round() as i32;
        Some((monitor, x + step(dx), y + step(dy)))
    }

    /// The monitors with a place of their own, which the keys choose from, and the one chosen.
    fn choices(&self) -> Option<(Vec<usize>, usize)> {
        let monitors = self.monitors.borrow();
        let on: Vec<usize> = (0..monitors.layout.len())
            .filter(|&index| {
                monitors.layout[index].monitor.enabled && monitors.layout[index].monitor.mirror.is_none()
            })
            .collect();
        let first = *on.first()?;
        let selected = Some(self.selected.get())
            .filter(|index| on.contains(index))
            .unwrap_or(first);
        Some((on, selected))
    }

    /// Has the screen reader know which monitor the arrow keys move. Gives its title.
    fn say_selected(&self) -> Option<String> {
        let (_, selected) = self.choices()?;
        let title = self.monitors.borrow().title(selected);
        self.drawing
            .update_property(&[gtk::accessible::Property::Description(&title)]);
        Some(title)
    }

    /// Space chooses the next monitor on; an arrow moves it that way, as [`Monitors::arrow`] says.
    fn key(self: &Rc<Self>, key: gtk::gdk::Key) -> glib::Propagation {
        let Some((on, selected)) = self.choices() else {
            return glib::Propagation::Proceed;
        };
        let (dx, dy) = match key {
            gtk::gdk::Key::space => {
                let next = on.iter().position(|&index| index == selected).unwrap_or(0) + 1;
                let next = on[next % on.len()];
                self.selected.set(next);
                let title = self.say_selected();
                // another one is read by itself, as the description of what has the keyboard changes
                if let Some(title) = title.filter(|_| next == selected) {
                    self.say(&title);
                }
                self.drawing.queue_draw();
                return glib::Propagation::Stop;
            }
            gtk::gdk::Key::Left => (-1, 0),
            gtk::gdk::Key::Right => (1, 0),
            gtk::gdk::Key::Up => (0, -1),
            gtk::gdk::Key::Down => (0, 1),
            _ => return glib::Propagation::Proceed,
        };
        self.selected.set(selected);
        let to = self.monitors.borrow().arrow(selected, dx, dy);
        if let Some((x, y)) = to {
            self.moved_from.borrow_mut().get_or_insert_with(|| self.places());
            self.apply(Change::Place {
                monitor: selected,
                x,
                y,
            });
        }
        glib::Propagation::Stop
    }

    fn places(&self) -> Vec<(i32, i32)> {
        let monitors = self.monitors.borrow();
        monitors
            .layout
            .iter()
            .map(|s| (s.monitor.x, s.monitor.y))
            .collect()
    }

    /// Says where an arrow took the monitor, when the key is let go: held, it moves it again and
    /// again, and only where it ends is news.
    fn let_go(&self, key: gtk::gdk::Key) {
        use gtk::gdk::Key;
        if !matches!(key, Key::Left | Key::Right | Key::Up | Key::Down) {
            return;
        }
        let Some(from) = self.moved_from.take() else {
            return;
        };
        if self.refused.borrow().is_some() || from == self.places() {
            return;
        }
        let Some((_, selected)) = self.choices() else {
            return;
        };
        let said = self.monitors.borrow().moved_to(selected);
        if let Some(said) = said {
            if self.asked.get() > self.answered.get() {
                *self.moved_to.borrow_mut() = Some(said);
            } else {
                self.say(&said);
            }
        }
    }

    /// Says what waited for the disk: the question of a countdown, once, then where a monitor went.
    fn say_saved(&self) {
        let now = Instant::now();
        let monitors = self.monitors.borrow();
        if monitors.seconds_left(now).is_some() && !self.question_said.replace(true) {
            self.show_seconds(&monitors, now);
            self.say(&self.seconds.label());
        }
        if self.asked.get() <= self.answered.get()
            && let Some(said) = self.moved_to.take()
        {
            self.say(&said);
        }
    }
}

/// The widget named `name`, `widget` or one under it.
fn named(widget: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if widget.widget_name() == name {
        return Some(widget.clone());
    }
    std::iter::successors(widget.first_child(), |w| w.next_sibling()).find_map(|child| named(&child, name))
}

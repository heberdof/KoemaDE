//! The volume's real source: the default output of the PulseAudio protocol's server, which
//! PipeWire offers as pipewire-pulse (and, for the Painel's Som page, its outputs, inputs and
//! streams of sound: [`Source::mixer`]), through libpulse on the thread-default GLib main context,
//! with no thread. Every call is asynchronous, so a server that does not answer never holds up
//! the loop; a connection that fails or ends is made anew every second. A server that hangs keeps its
//! connection, and says nothing just as one in which nothing changes: while someone watches the lists it
//! is asked for one of them every few seconds, and [`Mixer::silent`] says when no answer comes.
//! pipewire-pulse gives that answer from memory, so it says nothing of a PipeWire that hangs: while a
//! program is listed as recording, a second connection is made and let go of too ([`Probe`]), for who
//! asks for it ([`Source::prove`]).
//!
//! The server is the caller's: the shell passes none (libpulse's own lookup), tests a private
//! one.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Duration,
};

use libpulse_binding::{
    callbacks::ListResult,
    context::{
        Context, FlagSet, State,
        subscribe::{Facility, InterestMaskSet},
    },
    error::{Code, PAErr},
    volume::{ChannelVolumes, Volume},
};
use libpulse_glib_binding::Mainloop;

use super::{App, Device, Mixer, Output, Recorder, Stream};

/// How long after a failed or ended connection the next one starts.
const RETRY: Duration = Duration::from_secs(1);

/// How long after an answer the server is asked again who records, and how many seconds it then has to
/// say it. With the second that an answer may take to be seen, that is the time the privacy Widget waits
/// before it says that it cannot tell.
const ASK: Duration = Duration::from_secs(4);
const ANSWER: u32 = 5;

/// The longest wait before the server is asked again what it refused ([`ask_again`]).
const LONGEST: Duration = Duration::from_secs(8);

/// The protocol's names for the default output and the default input. A question by them is told when it
/// ends in an error; libpulse's binding does not tell it of the one for the server's names.
const DEFAULT_OUTPUT: &str = "@DEFAULT_SINK@";
const DEFAULT_INPUT: &str = "@DEFAULT_SOURCE@";

/// What the server is asked again when it did not answer.
#[derive(Clone, Copy, PartialEq)]
enum Question {
    List(Facility),
    /// The marks of the default ones on the lists.
    DefaultOutput,
    DefaultInput,
    /// The default output itself, for the Ilha.
    Output,
}

/// The default output of one server. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    server: Option<String>,
    context: glib::MainContext,
    // before the main loop it runs on, so it is dropped first
    connection: RefCell<Option<Context>>,
    /// The second connection, while one is waited for; before the main loop as well.
    probe: RefCell<Option<Probe>>,
    /// Whether [`Source::prove`] wants one now and then, and whether the last one made has shown nothing
    /// yet: it is ready, and who records was asked and told after that.
    proving: Cell<bool>,
    doubt: Cell<bool>,
    /// How many were made: what waits for an older one is done.
    probes: Cell<u64>,
    mainloop: Mainloop,
    /// Bumped by each connection and each failure: what an older one reports is dropped.
    generation: Cell<u64>,
    sink: RefCell<Option<Sink>>,
    changed: Box<dyn Fn(&Source)>,
    /// What the Som page lists, read only once [`Source::watch`] is called.
    raw: RefCell<Raw>,
    /// How many times the list of who records was read, and how many are asked for and not here yet.
    heard: Cell<u64>,
    asked: Cell<u32>,
    /// The questions that last ended in an error, how many times in a row, and whether one is about to be
    /// asked for again.
    refused: RefCell<Vec<(Question, u32, bool)>>,
    watcher: RefCell<Option<Watcher>>,
}

type Watcher = Rc<dyn Fn(&Source)>;

/// What the Som page lists as the server last told, with the volumes of each channel that the
/// setters scale (a volume change keeps the channels' balance).
#[derive(Default)]
struct Raw {
    outputs: Vec<(Device, ChannelVolumes)>,
    inputs: Vec<(Device, ChannelVolumes)>,
    apps: Vec<(App, ChannelVolumes)>,
    recorders: Vec<Recorder>,
    default_output: Option<String>,
    default_input: Option<String>,
    server: Option<bool>,
    silent: bool,
    /// Whether PipeWire did not answer behind a server that does.
    stale: bool,
}

/// The default output as the server last told it.
struct Sink {
    name: String,
    volume: ChannelVolumes,
    muted: bool,
}

impl Source {
    /// Follows the default output of `server` (libpulse's address, "unix:/path"; `None` for
    /// libpulse's own lookup), calling `changed` each time [`Source::output`] changes.
    pub fn start(server: Option<&str>, changed: impl Fn(&Source) + 'static) -> Self {
        let context = glib::MainContext::ref_thread_default();
        let source = Self(Rc::new(Inner {
            server: server.map(str::to_owned),
            mainloop: Mainloop::new(Some(&mut context.clone())).expect("libpulse's GLib main loop"),
            context,
            connection: RefCell::default(),
            probe: RefCell::default(),
            proving: Cell::new(false),
            doubt: Cell::new(false),
            probes: Cell::new(0),
            generation: Cell::new(0),
            sink: RefCell::default(),
            changed: Box::new(changed),
            raw: RefCell::default(),
            heard: Cell::new(0),
            asked: Cell::new(0),
            refused: RefCell::default(),
            watcher: RefCell::default(),
        }));
        source.connect();
        source
    }

    /// The default output; `None` without a server or a real output.
    pub fn output(&self) -> Option<Output> {
        let sink = self.0.sink.borrow();
        let sink = sink.as_ref()?;
        let channels: Vec<u32> = sink.volume.get().iter().map(|volume| volume.0).collect();
        super::output(&sink.name, &channels, sink.muted)
    }

    /// Sets the default output's loudest channel to `percent`, the others in proportion.
    pub fn set_percent(&self, percent: u32) {
        self.change(|sink, context| {
            sink.volume.scale(Volume(super::volume(percent)));
            context
                .introspect()
                .set_sink_volume_by_name(&sink.name, &sink.volume, None);
        });
    }

    pub fn set_mute(&self, muted: bool) {
        self.change(|sink, context| {
            sink.muted = muted;
            context
                .introspect()
                .set_sink_mute_by_name(&sink.name, muted, None);
        });
    }

    /// What the Som page lists; empty without a server, and until [`Source::watch`] is called
    /// and the server answers. Outputs and inputs come in the server's order.
    pub fn mixer(&self) -> Mixer {
        let raw = self.0.raw.borrow();
        let marked = |list: &[(Device, ChannelVolumes)], default: &Option<String>| {
            (list.iter())
                .map(|(device, _)| Device {
                    default: default.as_deref() == Some(&device.name),
                    ..device.clone()
                })
                .collect()
        };
        Mixer {
            server: raw.server,
            silent: raw.silent || raw.stale,
            outputs: marked(&raw.outputs, &raw.default_output),
            inputs: marked(&raw.inputs, &raw.default_input),
            apps: raw.apps.iter().map(|(app, _)| app.clone()).collect(),
            recorders: raw.recorders.clone(),
        }
    }

    /// Calls `changed` each time [`Source::mixer`] changes, and starts reading what it lists
    /// (the default output alone, for the Ilha, needs none of that). One watcher: a second
    /// call replaces the first.
    pub fn watch(&self, changed: impl Fn(&Source) + 'static) {
        let first = self.0.watcher.replace(Some(Rc::new(changed))).is_none();
        let ready = (self.0.connection.borrow().as_ref()).is_some_and(is_ready);
        if ready {
            if first {
                // it answers once the list of who records is read, as for who watched from the start
                self.0.raw.borrow_mut().server = None;
            }
            self.refresh(self.0.generation.get(), None);
        }
    }

    /// Whether [`Mixer::silent`] is to tell of a PipeWire that hangs behind the server too, which takes a
    /// second connection every few seconds while a program records: only while somebody can see it.
    pub fn prove(&self, on: bool) {
        if !self.0.proving.replace(on) && on {
            self.probe(self.0.generation.get());
        }
    }

    /// Makes the output `name` the server's default.
    pub fn set_default_output(&self, name: &str) {
        self.alter(|raw, context| {
            raw.default_output = Some(name.to_owned());
            context.set_default_sink(name, |_| {});
        });
    }

    /// Makes the input `name` the server's default.
    pub fn set_default_input(&self, name: &str) {
        self.alter(|raw, context| {
            raw.default_input = Some(name.to_owned());
            context.set_default_source(name, |_| {});
        });
    }

    /// Sets the loudest channel of the output `name` to `percent`, the others in proportion.
    pub fn set_output_percent(&self, name: &str, percent: u32) {
        self.alter(|raw, context| {
            if let Some(volume) = scaled(&mut raw.outputs, |d| d.name == name, percent) {
                context.introspect().set_sink_volume_by_name(name, &volume, None);
            }
        });
    }

    pub fn set_output_mute(&self, name: &str, muted: bool) {
        self.alter(|raw, context| {
            if let Some((device, _)) = (raw.outputs.iter_mut()).find(|(d, _)| d.name == name) {
                device.muted = muted;
                context.introspect().set_sink_mute_by_name(name, muted, None);
            }
        });
    }

    /// Sets the loudest channel of the input `name` to `percent`, the others in proportion.
    pub fn set_input_percent(&self, name: &str, percent: u32) {
        self.alter(|raw, context| {
            if let Some(volume) = scaled(&mut raw.inputs, |d| d.name == name, percent) {
                context
                    .introspect()
                    .set_source_volume_by_name(name, &volume, None);
            }
        });
    }

    pub fn set_input_mute(&self, name: &str, muted: bool) {
        self.alter(|raw, context| {
            if let Some((device, _)) = (raw.inputs.iter_mut()).find(|(d, _)| d.name == name) {
                device.muted = muted;
                context.introspect().set_source_mute_by_name(name, muted, None);
            }
        });
    }

    /// Sets the loudest channel of the stream `index` to `percent`, the others in proportion;
    /// nothing for a stream whose volume is not [`App::adjustable`], or that has ended.
    pub fn set_app_percent(&self, index: u32, percent: u32) {
        self.alter(|raw, context| {
            let found = |app: &App| app.index == index && app.adjustable;
            if let Some(volume) = scaled_app(&mut raw.apps, found, percent) {
                context.introspect().set_sink_input_volume(index, &volume, None);
            }
        });
    }

    pub fn set_app_mute(&self, index: u32, muted: bool) {
        self.alter(|raw, context| {
            if let Some((app, _)) = (raw.apps.iter_mut()).find(|(app, _)| app.index == index) {
                app.muted = muted;
                context.introspect().set_sink_input_mute(index, muted, None);
            }
        });
    }

    /// Asks the server for a change of what the page lists, kept at once like [`Source::change`].
    fn alter(&self, change: impl FnOnce(&mut Raw, &mut Context)) {
        let before = self.mixer();
        {
            let mut connection = self.0.connection.borrow_mut();
            let Some(context) = connection.as_mut().filter(|context| is_ready(context)) else {
                return;
            };
            change(&mut self.0.raw.borrow_mut(), context);
        }
        self.notify_if_changed(&before);
    }

    fn notify_if_changed(&self, before: &Mixer) {
        if self.mixer() == *before {
            return;
        }
        let watcher = self.0.watcher.borrow().clone();
        if let Some(watcher) = watcher {
            watcher(self);
        }
    }

    /// Edits what the page lists, for an answer of the server to the connection `generation`.
    fn edit_if_current(&self, generation: u64, edit: impl FnOnce(&mut Raw)) {
        if generation != self.0.generation.get() {
            return;
        }
        let before = self.mixer();
        edit(&mut self.0.raw.borrow_mut());
        self.notify_if_changed(&before);
    }

    /// Reads again what a change of `facility` (everything for `None`) may have changed, once
    /// someone watches.
    fn refresh(&self, generation: u64, facility: Option<Facility>) {
        if self.0.watcher.borrow().is_none() {
            return;
        }
        let connection = self.0.connection.borrow();
        let Some(context) = connection.as_ref().filter(|context| is_ready(context)) else {
            return;
        };
        let all = facility.is_none();
        let introspect = context.introspect();
        if all || facility == Some(Facility::Sink) {
            let (weak, mut items) = (Rc::downgrade(&self.0), Vec::new());
            introspect.get_sink_info_list(move |result| match result {
                ListResult::Item(sink) => {
                    let name = sink.name.as_deref().unwrap_or_default();
                    let device = super::device(
                        name,
                        sink.description.as_deref(),
                        &channels(&sink.volume),
                        sink.mute,
                        false,
                    )
                    .map(|device| {
                        let port = sink
                            .active_port
                            .as_ref()
                            .and_then(|port| port.description.as_deref());
                        device.found_at(port, card(&sink.proplist).as_deref())
                    });
                    items.extend(device.map(|device| (device, sink.volume)));
                }
                ListResult::End => {
                    if let Some(source) = current(&weak, generation) {
                        source.answered(Question::List(Facility::Sink));
                        source.edit_if_current(generation, |raw| raw.outputs = std::mem::take(&mut items));
                    }
                }
                ListResult::Error => ask_again(&weak, generation, Question::List(Facility::Sink)),
            });
        }
        if all || facility == Some(Facility::Source) {
            let (weak, mut items) = (Rc::downgrade(&self.0), Vec::new());
            introspect.get_source_info_list(move |result| match result {
                ListResult::Item(input) => {
                    let name = input.name.as_deref().unwrap_or_default();
                    let monitor = input.monitor_of_sink.is_some();
                    let device = super::device(
                        name,
                        input.description.as_deref(),
                        &channels(&input.volume),
                        input.mute,
                        monitor,
                    )
                    .map(|device| {
                        let port = input
                            .active_port
                            .as_ref()
                            .and_then(|port| port.description.as_deref());
                        device.found_at(port, card(&input.proplist).as_deref())
                    });
                    items.extend(device.map(|device| (device, input.volume)));
                }
                ListResult::End => {
                    if let Some(source) = current(&weak, generation) {
                        source.answered(Question::List(Facility::Source));
                        source.edit_if_current(generation, |raw| raw.inputs = std::mem::take(&mut items));
                    }
                }
                ListResult::Error => ask_again(&weak, generation, Question::List(Facility::Source)),
            });
        }
        if all || facility == Some(Facility::SinkInput) {
            let (weak, mut items) = (Rc::downgrade(&self.0), Vec::new());
            introspect.get_sink_input_info_list(move |result| match result {
                // a short sound of an event (a notification's) would only flash a row
                ListResult::Item(input)
                    if input.proplist.get_str("media.role").as_deref() == Some("event") => {}
                ListResult::Item(input) => {
                    let get = |key| input.proplist.get_str(key);
                    let (name, media, icon) = (
                        get("application.name"),
                        get("media.name"),
                        get("application.icon_name"),
                    );
                    let stream = Stream {
                        name: name.as_deref(),
                        media_name: media.as_deref(),
                        icon_name: icon.as_deref(),
                        has_volume: input.has_volume,
                        volume_writable: input.volume_writable,
                    };
                    items.push((
                        super::app(input.index, stream, &channels(&input.volume), input.mute),
                        input.volume,
                    ));
                }
                ListResult::End => {
                    if let Some(source) = current(&weak, generation) {
                        source.answered(Question::List(Facility::SinkInput));
                        source.edit_if_current(generation, |raw| raw.apps = std::mem::take(&mut items));
                    }
                }
                ListResult::Error => ask_again(&weak, generation, Question::List(Facility::SinkInput)),
            });
        }
        if all || facility == Some(Facility::SourceOutput) {
            let (weak, mut items) = (Rc::downgrade(&self.0), Vec::new());
            self.0.asked.set(self.0.asked.get() + 1);
            let proved = (self.0.probe.borrow().as_ref()).is_some_and(|probe| is_ready(&probe.0));
            introspect.get_source_output_info_list(move |result| match result {
                ListResult::Item(output) => {
                    let get = |key| output.proplist.get_str(key);
                    let (name, media, icon) = (
                        get("application.name"),
                        get("media.name"),
                        // a program of PipeWire's own writes the icon's key with a hyphen
                        get("application.icon_name").or_else(|| get("application.icon-name")),
                    );
                    let stream = Stream {
                        name: name.as_deref(),
                        media_name: media.as_deref(),
                        icon_name: icon.as_deref(),
                        ..Stream::default()
                    };
                    let monitor = super::listens_to_a_monitor(
                        get("stream.capture.sink").as_deref(),
                        get("stream.monitor").as_deref(),
                    );
                    items.push(super::recorder(output.index, stream, output.corked, monitor));
                }
                ListResult::End => {
                    if let Some(source) = upgrade(&weak) {
                        source.0.asked.set(source.0.asked.get().saturating_sub(1));
                        source.0.heard.set(source.0.heard.get() + 1);
                        source.answered(Question::List(Facility::SourceOutput));
                        if proved && source.0.generation.get() == generation {
                            source.0.doubt.set(false);
                        }
                        // only now, with someone watching, does the server count as answering: before
                        // the list, "nobody records" would be told of a program that never stopped
                        source.edit_if_current(generation, |raw| {
                            raw.recorders = std::mem::take(&mut items);
                            raw.server = Some(true);
                            raw.silent = false;
                            raw.stale &= !proved;
                        });
                    }
                }
                ListResult::Error => {
                    if let Some(source) = upgrade(&weak) {
                        source.0.asked.set(source.0.asked.get().saturating_sub(1));
                    }
                    ask_again(&weak, generation, Question::List(Facility::SourceOutput));
                }
            });
        }
        if all || facility == Some(Facility::Server) {
            self.ask_default_output(generation);
            self.ask_default_input(generation);
        }
    }

    /// Asks which output is the default, for the lists.
    fn ask_default_output(&self, generation: u64) {
        let connection = self.0.connection.borrow();
        let Some(context) = connection.as_ref().filter(|context| is_ready(context)) else {
            return;
        };
        let weak = Rc::downgrade(&self.0);
        (context.introspect()).get_sink_info_by_name(DEFAULT_OUTPUT, move |result| {
            if let Some((source, output)) = told(&weak, generation, Question::DefaultOutput, result) {
                let name = output.and_then(|output| output.name.as_deref().map(str::to_owned));
                source.edit_if_current(generation, |raw| raw.default_output = name);
            }
        });
    }

    /// Asks which input is the default, for the lists.
    fn ask_default_input(&self, generation: u64) {
        let connection = self.0.connection.borrow();
        let Some(context) = connection.as_ref().filter(|context| is_ready(context)) else {
            return;
        };
        let weak = Rc::downgrade(&self.0);
        (context.introspect()).get_source_info_by_name(DEFAULT_INPUT, move |result| {
            if let Some((source, input)) = told(&weak, generation, Question::DefaultInput, result) {
                let name = input.and_then(|input| input.name.as_deref().map(str::to_owned));
                source.edit_if_current(generation, |raw| raw.default_input = name);
            }
        });
    }

    /// Asks the server for a change, kept at once so that the next wheel step starts from it.
    fn change(&self, change: impl FnOnce(&mut Sink, &Context)) {
        {
            let connection = self.0.connection.borrow();
            let mut sink = self.0.sink.borrow_mut();
            let context = connection.as_ref().filter(|context| is_ready(context));
            let (Some(context), Some(sink)) = (context, sink.as_mut()) else {
                return;
            };
            change(sink, context);
        }
        (self.0.changed)(self);
    }

    fn connect(&self) {
        let generation = self.0.generation.get() + 1;
        self.0.generation.set(generation);
        let Some(mut context) = Context::new(&self.0.mainloop, "Koema Shell") else {
            return self.failed(generation);
        };
        let weak = Rc::downgrade(&self.0);
        // libpulse calls this inside connect() too, and twice for one failure: on the next turn
        // of the loop, once per generation
        context.set_state_callback(Some(Box::new(move || {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            let weak = weak.clone();
            inner.context.spawn_local(async move {
                if let Some(source) = upgrade(&weak) {
                    source.state_changed(generation);
                }
            });
        })));
        let connected = context.connect(self.0.server.as_deref(), FlagSet::NOAUTOSPAWN, None);
        *self.0.connection.borrow_mut() = Some(context);
        if connected.is_err() {
            self.failed(generation);
        }
    }

    fn state_changed(&self, generation: u64) {
        if generation != self.0.generation.get() {
            return;
        }
        let state = (self.0.connection.borrow().as_ref()).map_or(State::Failed, Context::get_state);
        match state {
            State::Ready => {
                let weak = Rc::downgrade(&self.0);
                let mut connection = self.0.connection.borrow_mut();
                let context = connection.as_mut().unwrap();
                // a change of default output comes only as the server's
                context.set_subscribe_callback(Some(Box::new(move |facility, _, _| {
                    if let Some(source) = upgrade(&weak) {
                        if matches!(facility, Some(Facility::Sink | Facility::Server)) {
                            source.read(generation);
                        }
                        source.refresh(generation, facility);
                    }
                })));
                let mask = InterestMaskSet::SINK
                    | InterestMaskSet::SOURCE
                    | InterestMaskSet::SINK_INPUT
                    | InterestMaskSet::SOURCE_OUTPUT
                    | InterestMaskSet::SERVER;
                context.subscribe(mask, |_| {});
                drop(connection);
                // with someone watching, once the list of who records is read
                if self.0.watcher.borrow().is_none() {
                    self.edit_if_current(generation, |raw| raw.server = Some(true));
                }
                self.read(generation);
                self.refresh(generation, None);
                self.keep_asking(generation);
            }
            State::Failed | State::Terminated => self.failed(generation),
            _ => {}
        }
    }

    /// Asks the server of the connection `generation` who records, again and again, while someone
    /// watches: it is silent when it does not say it in time. The seconds are counted one by one, so that
    /// time in which this program does not run is not the server's.
    fn keep_asking(&self, generation: u64) {
        let weak = Rc::downgrade(&self.0);
        self.0.context.spawn_local(async move {
            loop {
                glib::timeout_future(ASK).await;
                let Some(source) = current(&weak, generation) else {
                    return;
                };
                if source.0.watcher.borrow().is_none() {
                    continue;
                }
                let before = source.0.heard.get();
                source.ask(generation, Facility::SourceOutput);
                source.probe(generation);
                drop(source);
                let mut left = ANSWER;
                loop {
                    glib::timeout_future(Duration::from_secs(1)).await;
                    let Some(source) = current(&weak, generation) else {
                        return;
                    };
                    left -= 1;
                    let listed = source.0.heard.get() != before;
                    if listed || left == 0 {
                        source.edit_if_current(generation, |raw| raw.silent |= !listed);
                        break;
                    }
                }
            }
        });
    }

    /// Makes a second connection to the server, if what it lists as recording may be a memory and the last
    /// one is not still waited for. Once it is ready the list is asked for again: what was told before may
    /// be from the memory.
    fn probe(&self, generation: u64) {
        let raw = self.0.raw.borrow();
        let recording = (raw.recorders.iter()).any(|recorder| !recorder.corked && !recorder.monitor);
        if !self.0.proving.get() || !recording && !raw.stale {
            self.0.probe.take();
            self.0.doubt.set(false);
            return;
        }
        let waited = |probe: &Probe| {
            !matches!(
                probe.0.get_state(),
                State::Ready | State::Failed | State::Terminated
            )
        };
        if self.0.probe.borrow().as_ref().is_some_and(waited) {
            return;
        }
        let Some(mut context) = Context::new(&self.0.mainloop, "Koema Shell") else {
            return;
        };
        let weak = Rc::downgrade(&self.0);
        context.set_state_callback(Some(Box::new(move || {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            let weak = weak.clone();
            inner.context.spawn_local(async move {
                if let Some(source) = current(&weak, generation)
                    && source.0.doubt.get()
                    && (source.0.probe.borrow().as_ref()).is_some_and(|probe| is_ready(&probe.0))
                {
                    source.refresh(generation, Some(Facility::SourceOutput));
                }
            });
        })));
        // one that fails is never ready, which is what counts
        let _ = context.connect(self.0.server.as_deref(), FlagSet::NOAUTOSPAWN, None);
        *self.0.probe.borrow_mut() = Some(Probe(context));
        // the one before failed: its wait goes on for this one
        if self.0.doubt.replace(true) {
            return;
        }
        let number = self.0.probes.get() + 1;
        self.0.probes.set(number);
        let weak = Rc::downgrade(&self.0);
        self.0.context.spawn_local(async move {
            for _ in 0..ANSWER {
                glib::timeout_future(Duration::from_secs(1)).await;
                let Some(source) =
                    current(&weak, generation).filter(|source| source.0.probes.get() == number)
                else {
                    return;
                };
                if !source.0.doubt.get() {
                    source.0.probe.take();
                    return;
                }
            }
            // it stays, and is ready as soon as PipeWire goes on
            if let Some(source) = current(&weak, generation) {
                source.edit_if_current(generation, |raw| raw.stale = true);
            }
        });
    }

    /// The server answered `question`: the next error is the first again.
    fn answered(&self, question: Question) {
        (self.0.refused.borrow_mut()).retain(|(refused, ..)| *refused != question);
    }

    /// Asks for the list of `facility`; not for who records while an answer to that is still to come, or
    /// the questions to a server that hangs would pile up.
    fn ask(&self, generation: u64, facility: Facility) {
        if facility != Facility::SourceOutput || self.0.asked.get() == 0 {
            self.refresh(generation, Some(facility));
        }
    }

    /// No output until the next connection, a second from now.
    fn failed(&self, generation: u64) {
        if generation != self.0.generation.get() {
            return;
        }
        self.0.generation.set(generation + 1);
        self.0.asked.set(0);
        self.0.probe.take();
        self.0.doubt.set(false);
        self.0.refused.borrow_mut().clear();
        self.show(None);
        self.edit_if_current(generation + 1, |raw| {
            *raw = Raw {
                server: Some(false),
                ..Raw::default()
            }
        });
        let weak = Rc::downgrade(&self.0);
        self.0.context.spawn_local(async move {
            glib::timeout_future(RETRY).await;
            if let Some(source) = upgrade(&weak) {
                source.connect();
            }
        });
    }

    /// Reads the default output anew, by the server's own name for whichever it is.
    fn read(&self, generation: u64) {
        let connection = self.0.connection.borrow();
        let Some(context) = connection.as_ref().filter(|context| is_ready(context)) else {
            return;
        };
        let weak = Rc::downgrade(&self.0);
        (context.introspect()).get_sink_info_by_name(DEFAULT_OUTPUT, move |result| {
            if let Some((source, output)) = told(&weak, generation, Question::Output, result) {
                source.show(output.map(|output| Sink {
                    name: output.name.as_deref().unwrap_or_default().to_owned(),
                    volume: output.volume,
                    muted: output.mute,
                }));
            }
        });
    }

    fn show(&self, sink: Option<Sink>) {
        let before = self.output();
        *self.0.sink.borrow_mut() = sink;
        if self.output() != before {
            (self.0.changed)(self);
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(context) = self.connection.get_mut() {
            context.set_state_callback(None);
            context.disconnect();
        }
    }
}

fn channels(volume: &ChannelVolumes) -> Vec<u32> {
    volume.get().iter().map(|volume| volume.0).collect()
}

/// The name of the sound card a device belongs to, when its properties say.
fn card(properties: &libpulse_binding::proplist::Proplist) -> Option<String> {
    ["alsa.card_name", "device.product.name"]
        .iter()
        .find_map(|key| properties.get_str(key))
}

/// The volume of the device the test finds, scaled so its loudest channel is `percent`, and its
/// percent shown so; `None` when there is none, or the server gave it no channels.
fn scaled(
    list: &mut [(Device, ChannelVolumes)],
    found: impl Fn(&Device) -> bool,
    percent: u32,
) -> Option<ChannelVolumes> {
    let (device, volume) = list.iter_mut().find(|(device, _)| found(device))?;
    scale(volume, percent)?;
    device.percent = super::percent(volume.max().0);
    Some(*volume)
}

fn scaled_app(
    list: &mut [(App, ChannelVolumes)],
    found: impl Fn(&App) -> bool,
    percent: u32,
) -> Option<ChannelVolumes> {
    let (app, volume) = list.iter_mut().find(|(app, _)| found(app))?;
    scale(volume, percent)?;
    app.percent = super::percent(volume.max().0);
    Some(*volume)
}

fn scale(volume: &mut ChannelVolumes, percent: u32) -> Option<()> {
    (volume.len() > 0).then(|| volume.scale(Volume(super::volume(percent))))?;
    Some(())
}

fn upgrade(weak: &Weak<Inner>) -> Option<Source> {
    weak.upgrade().map(Source)
}

/// [`upgrade`], if the connection `generation` still stands.
fn current(weak: &Weak<Inner>, generation: u64) -> Option<Source> {
    upgrade(weak).filter(|source| source.0.generation.get() == generation)
}

/// What the server says of the one thing `question` is about, on the connection `generation`: `None` in it
/// when there is no such thing. An error of another kind says nothing, and it is asked again.
fn told<T>(
    weak: &Weak<Inner>,
    generation: u64,
    question: Question,
    result: ListResult<T>,
) -> Option<(Source, Option<T>)> {
    let source = current(weak, generation)?;
    let thing = match result {
        ListResult::Item(thing) => Some(thing),
        ListResult::End => return None,
        ListResult::Error => {
            let error = source.0.connection.borrow().as_ref().map(Context::errno);
            // the binding turns a code into a negative number, and this one is positive
            if error != Some(PAErr(Code::NoEntity as i32)) {
                ask_again(weak, generation, question);
                return None;
            }
            None
        }
    };
    source.answered(question);
    Some((source, thing))
}

/// Asks once more what ended in an error: the server did not answer in libpulse's time, or refused. The
/// connection may well stand, and nothing else would ask. The first time that is a second from now, then
/// twice as long each time, up to [`LONGEST`].
fn ask_again(weak: &Weak<Inner>, generation: u64, question: Question) {
    let Some(source) = current(weak, generation) else {
        return;
    };
    let times = {
        let mut refused = source.0.refused.borrow_mut();
        let known = refused.iter().position(|(refused, ..)| *refused == question);
        let known = known.unwrap_or_else(|| {
            refused.push((question, 0, false));
            refused.len() - 1
        });
        let (_, times, waiting) = &mut refused[known];
        // each change on the server asks too: one wait for all of them
        if std::mem::replace(waiting, true) {
            return;
        }
        *times += 1;
        *times
    };
    let wait = (RETRY * 2_u32.saturating_pow(times - 1)).min(LONGEST);
    let weak = weak.clone();
    source.0.context.spawn_local(async move {
        glib::timeout_future(wait).await;
        if let Some(source) = current(&weak, generation) {
            for (refused, _, waiting) in source.0.refused.borrow_mut().iter_mut() {
                *waiting &= *refused != question;
            }
            match question {
                Question::List(facility) => source.ask(generation, facility),
                Question::DefaultOutput => source.ask_default_output(generation),
                Question::DefaultInput => source.ask_default_input(generation),
                Question::Output => source.read(generation),
            }
        }
    });
}

/// Whether the server may be asked something: libpulse refuses it on a connection that has fallen, which
/// it has a moment before the source hears of it.
fn is_ready(context: &Context) -> bool {
    context.get_state() == State::Ready
}

/// A connection that is made only to see it made: pipewire-pulse says it is ready once PipeWire answered,
/// and what it says to one that is made already comes from memory.
struct Probe(Context);

impl Drop for Probe {
    fn drop(&mut self) {
        self.0.set_state_callback(None);
        self.0.disconnect();
    }
}

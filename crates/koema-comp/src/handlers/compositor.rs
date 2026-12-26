// Portions derived from Smithay's smallvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

use crate::{State, grabs::resize_grab, state::ClientState};
use smithay::{
    backend::{
        allocator::dmabuf::Dmabuf,
        renderer::{
            BufferType, buffer_type,
            utils::{on_commit_buffer_handler, with_renderer_surface_state},
        },
    },
    reexports::wayland_server::{
        Client,
        protocol::{wl_buffer, wl_surface::WlSurface},
    },
    wayland::{
        buffer::BufferHandler,
        compositor::{
            BufferAssignment, CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes,
            TraversalAction, get_parent, is_sync_subsurface, with_states, with_surface_tree_upward,
        },
        dmabuf::{DmabufFeedback, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        shell::xdg::XdgToplevelSurfaceData,
        shm::{ShmHandler, ShmState},
    },
    xwayland::XWaylandClientData,
};

use super::{layer_shell, xdg_shell};
use std::{cell::Cell, sync::OnceLock};

/// Whether the kind of memory each surface's pictures come in is said in the log
/// (`KOEMA_COMP_BUFFER_KINDS=1`): the video card's own (dmabuf) or ordinary memory (wl_shm). It is
/// how one sees whether a video's frames reach the screen with no copy on the way.
fn buffer_kinds_said() -> bool {
    static SAID: OnceLock<bool> = OnceLock::new();
    *SAID.get_or_init(|| std::env::var("KOEMA_COMP_BUFFER_KINDS").is_ok_and(|value| value == "1"))
}

/// The name of a buffer's kind, as the log says it.
fn kind_name(kind: Option<BufferType>) -> &'static str {
    match kind {
        Some(BufferType::Dma) => "dmabuf",
        Some(BufferType::Shm) => "wl_shm",
        Some(BufferType::SinglePixel) => "single pixel",
        Some(_) => "other",
        None => "unknown",
    }
}

/// The line to say when a surface now gets buffers of kind `now`, after `before`: none while the
/// kind stays the same, so a video says it once and not at every frame.
fn buffer_kind_line(surface: &str, app: &str, before: Option<&str>, now: &str) -> Option<String> {
    match before {
        Some(before) if before == now => None,
        Some(before) => Some(format!("buffer kind: {surface} of {app}: {before} -> {now}")),
        None => Some(format!("buffer kind: {surface} of {app}: {now}")),
    }
}

/// The kind of buffer a surface had last, kept on the surface.
struct LastKind(Cell<Option<&'static str>>);

/// Says the kind of the buffer each surface of the tree whose state `committed` applies just got,
/// when it is not the one it had. A synchronized subsurface's buffer is applied with its parent's
/// commit, so the whole tree is read then, as the renderer reads it.
fn say_buffer_kinds(committed: &WlSurface) {
    if is_sync_subsurface(committed) {
        return;
    }
    let root = root_surface(committed);
    let app = with_states(&root, |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .and_then(|data| data.lock().ok()?.app_id.clone())
    })
    .unwrap_or_else(|| "a surface with no app id".to_owned());
    let mut lines = Vec::new();
    with_surface_tree_upward(
        committed,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |surface, states, _| {
            let now = match &states.cached_state.get::<SurfaceAttributes>().current().buffer {
                Some(BufferAssignment::NewBuffer(buffer)) => kind_name(buffer_type(buffer)),
                _ => return,
            };
            let last = states.data_map.get_or_insert(|| LastKind(Cell::new(None)));
            let before = last.0.replace(Some(now));
            let which = if *surface == root {
                "the window"
            } else {
                "a subsurface"
            };
            lines.extend(buffer_kind_line(which, &app, before, now));
        },
        |_, _, _| true,
    );
    for line in lines {
        eprintln!("{line}");
    }
}

/// The surface at the top of `surface`'s subsurface parents, itself without one.
pub(crate) fn root_surface(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        if let Some(xwayland) = client.get_data::<XWaylandClientData>() {
            return &xwayland.compositor_state;
        }
        &client.get_data::<ClientState>().unwrap().compositor_state
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        crate::explicit_sync::surface_created(self, surface);
    }

    fn commit(&mut self, surface: &WlSurface) {
        // before the buffer is taken from the surface's state just below
        if buffer_kinds_said() {
            say_buffer_kinds(surface);
        }
        let drawn = || with_renderer_surface_state(surface, |s| s.buffer().is_some()).unwrap_or(false);
        let was_drawn = drawn();
        on_commit_buffer_handler::<Self>(surface);
        self.toplevel_drawn(surface, was_drawn, drawn());
        if !was_drawn && drawn() {
            self.first_picture(surface);
        }
        if let Some(import) = &mut self.early_import {
            import(surface);
        }
        if !is_sync_subsurface(surface)
            && let Some(window) = xdg_shell::window_for(&self.space, &root_surface(surface))
        {
            window.on_commit();
            self.window_committed(&window);
            self.tile_committed(&window);
        }
        if let Some(window) = xdg_shell::window_for(&self.space, surface)
            && window.toplevel().is_some_and(|t| !t.is_initial_configure_sent())
        {
            self.tile_at_first_commit(&window);
        }

        xdg_shell::handle_commit(&mut self.popups, &self.space, surface);
        resize_grab::handle_commit(&mut self.space, surface);
        layer_shell::handle_commit(self, surface);
        self.cursor.handle_commit(surface);
    }
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf_state
    }

    fn new_surface_feedback(
        &mut self,
        surface: &WlSurface,
        _global: &DmabufGlobal,
    ) -> Option<DmabufFeedback> {
        self.scanout.feedback_for(surface)
    }

    fn dmabuf_imported(&mut self, _global: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        if self.dmabuf_import.as_mut().is_some_and(|import| import(&dmabuf)) {
            // an error here means the app is already gone
            let _ = notifier.successful::<State>();
        } else {
            notifier.failed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::buffer_kind_line;

    #[test]
    fn a_kind_is_said_the_first_time_and_when_it_changes_never_at_every_frame() {
        assert_eq!(
            buffer_kind_line("a subsurface", "org.koema.Onda", None, "dmabuf").as_deref(),
            Some("buffer kind: a subsurface of org.koema.Onda: dmabuf")
        );
        assert_eq!(
            buffer_kind_line("the window", "org.koema.Onda", Some("dmabuf"), "dmabuf"),
            None
        );
        assert_eq!(
            buffer_kind_line("the window", "org.koema.Onda", Some("dmabuf"), "wl_shm").as_deref(),
            Some("buffer kind: the window of org.koema.Onda: dmabuf -> wl_shm")
        );
    }
}

// Portions derived from Smithay's anvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

//! `wlr-layer-shell`: surfaces anchored to the screen, such as the Koema Shell's Barra de Tarefas.

use smithay::{
    desktop::{LayerSurface, WindowSurfaceType, layer_map_for_output},
    output::Output,
    reexports::wayland_server::protocol::{wl_output::WlOutput, wl_surface::WlSurface},
    wayland::{
        compositor::with_states,
        shell::wlr_layer::{
            Layer, LayerSurface as WlrLayerSurface, LayerSurfaceData, WlrLayerShellHandler,
            WlrLayerShellState,
        },
        shell::xdg::PopupSurface,
    },
};

use crate::{State, handlers::compositor::root_surface};
use smithay::backend::input::InputTime;

impl WlrLayerShellHandler for State {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    fn new_layer_surface(
        &mut self,
        surface: WlrLayerSurface,
        output: Option<WlOutput>,
        _layer: Layer,
        namespace: String,
    ) {
        let named = output.is_some();
        let output = match output {
            Some(output) => Output::from_resource(&output),
            None => self.space.outputs().next().cloned(),
        };
        // a monitor that went away, whose wl_output the client still had
        let output = output.filter(|output| self.space.outputs().any(|o| o == output));
        let Some(output) = output else {
            surface.send_close();
            return;
        };
        // the capture bar is the Koema Shell's alone: it is drawn above the dimming and gets the
        // pointer and the keyboard of a choice, which no other client may have
        let from_the_shell = smithay::reexports::wayland_server::Resource::client(surface.wl_surface())
            .is_some_and(|client| crate::koema_shell::is_koema_shell(&client));
        if namespace == crate::screenshot::CAPTURE_BAR && !from_the_shell {
            surface.send_close();
            return;
        }
        self.layer_made(surface.wl_surface(), named);
        let _ = layer_map_for_output(&output).map_layer(&LayerSurface::new(surface, namespace));
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        let layer = self.space.outputs().find_map(|output| {
            let map = layer_map_for_output(output);
            map.layers().find(|l| l.layer_surface() == &surface).cloned()
        });
        if let Some(layer) = layer {
            // destroyed while showing, not hidden first by a commit with no buffer
            if State::layer_showing(&layer) {
                self.panel_hides(&layer);
            }
            self.layer_closes(&layer);
        }
        let mut freed = false;
        for output in self.space.outputs() {
            let mut map = layer_map_for_output(output);
            let layer = map.layers().find(|l| l.layer_surface() == &surface).cloned();
            if let Some(layer) = layer {
                let before = map.non_exclusive_zone();
                map.unmap_layer(&layer);
                freed |= map.non_exclusive_zone() != before;
            }
        }
        self.fit_maximized_windows();
        if freed {
            self.place_open_menus_again();
        }
        self.point_again();
    }

    /// A menu of the surface (`xdg_popup` given to it by `get_popup`), placed on its monitor.
    fn new_popup(&mut self, _parent: WlrLayerSurface, popup: PopupSurface) {
        self.unconstrain_popup(&popup);
    }
}

impl State {
    /// Says again where a still pointer is, when something came, went or moved under it (a menu
    /// closed by Esc, a window, an Aviso sliding down as the one below is dismissed): the next
    /// click goes to what is under the pointer now. Only then: a motion with nothing changed
    /// would wake the app under the pointer at every commit of the bar. A program's menu that went
    /// elsewhere under it, whoever moved it, is told too: a click with no motion chooses the item
    /// seen there. One that moves itself at every motion could go back and forth, a step at each
    /// answer of its program.
    pub(crate) fn point_again(&mut self) {
        let pointer = self.seat.get_pointer().unwrap();
        let menu = self.menu_with_the_pointer();
        if pointer.is_grabbed() && menu.is_none() {
            return;
        }
        let location = pointer.current_location();
        let mut under = self.pointer_is_for(location);
        // an open menu keeps the pointer from every other program, as its grab does
        if menu.is_some_and(|menu| !menu.has_ended()) {
            under = under.filter(|(under, _)| self.of_the_menus_program(under));
        }
        // only a menu: a program that moves a surface of its own as the pointer moves would never end
        let menu_moved = under != self.pointed_at
            && (under.as_ref().and_then(|(under, _)| under.surface()))
                .is_some_and(|surface| self.popups.find_popup(&root_surface(&surface)).is_some());
        if menu_moved || under.map(|(under, _)| under) != pointer.current_focus() {
            self.pointer_motion(location, InputTime::now());
        }
    }

    /// The layer surface whose main surface is `surface`, and its monitor.
    pub(crate) fn layer_for(&self, surface: &WlSurface) -> Option<(Output, LayerSurface)> {
        self.space.outputs().find_map(|output| {
            let map = layer_map_for_output(output);
            let layer = map
                .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)?
                .clone();
            Some((output.clone(), layer))
        })
    }
}

/// Should be called on `WlSurface::commit`: lays the output's layers out again, since the
/// commit may have changed anchors, size or exclusive zone, and answers the first commit.
pub fn handle_commit(state: &mut State, surface: &WlSurface) {
    let Some(output) = state
        .space
        .outputs()
        .find(|o| {
            layer_map_for_output(o)
                .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
                .is_some()
        })
        .cloned()
    else {
        return;
    };
    let mut map = layer_map_for_output(&output);
    // arrange before the initial configure, so it carries the size the client asked for
    let before = map.non_exclusive_zone();
    map.arrange();
    let reserves_anew = map.non_exclusive_zone() != before;
    let initial_configure_sent = with_states(surface, |states| {
        states
            .data_map
            .get::<LayerSurfaceData>()
            .unwrap()
            .lock()
            .unwrap()
            .initial_configure_sent
    });
    let layer = map
        .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
        .unwrap()
        .clone();
    if !initial_configure_sent {
        layer.layer_surface().send_configure();
    }
    drop(map);
    state.layer_committed(&layer);
    state.fit_maximized_windows();
    if reserves_anew {
        state.place_open_menus_again();
    }
    state.point_again();
}

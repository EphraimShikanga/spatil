use smithay::delegate_layer_shell;
use smithay::desktop::{self, PopupKind, layer_map_for_output};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::wayland::shell::wlr_layer::{
    Layer, LayerSurface, WlrLayerShellHandler, WlrLayerShellState,
};
use smithay::wayland::shell::xdg::PopupSurface;

use crate::state::SpatilState;

impl WlrLayerShellHandler for SpatilState {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    fn new_layer_surface(
        &mut self,
        surface: LayerSurface,
        output: Option<WlOutput>,
        layer: Layer,
        namespace: String,
    ) {
        self.wake("a panel");
        if matches!(layer, Layer::Background | Layer::Bottom) {
            tracing::warn!(
                %namespace,
                ?layer,
                "background/bottom layer surfaces are arranged but not composited"
            );
        }

        let bound = output.as_ref().and_then(smithay::output::Output::from_resource).filter(|o| self.outputs.by_output(o).is_some());
        if let Some(bound) = &bound {
            self.outputs.bound_layers.insert(surface.wl_surface().id(), bound.name());
        }
        let mapped = desktop::LayerSurface::new(surface, namespace);
        // One that named no output goes on the primary.
        let Some(output) = bound.or_else(|| self.primary_output()) else {
            return;
        };
        crate::state::frame_callbacks::prefer_output(mapped.wl_surface(), &output);
        let mut map = layer_map_for_output(&output);
        if let Err(err) = map.map_layer(&mapped) {
            tracing::warn!("failed to map layer surface: {err}");
        }
    }

    fn layer_destroyed(&mut self, surface: LayerSurface) {
        self.wake("a panel");
        let wl_surface = surface.wl_surface().clone();
        self.outputs.bound_layers.remove(&wl_surface.id());
        self.despawn_layer_popups(&wl_surface);
        for output in self.outputs.iter().map(|s| s.output.clone()).collect::<Vec<_>>() {
            let mut map = layer_map_for_output(&output);
            let mapped = map
                .layers()
                .find(|l| l.layer_surface() == &surface)
                .cloned();
            if let Some(mapped) = mapped {
                map.unmap_layer(&mapped);
            }
        }
        self.wgpu_state.remove_texture(&wl_surface.id());
        self.refresh_layer_focus();
    }

    fn new_popup(&mut self, _parent: LayerSurface, popup: PopupSurface) {
        self.wake("a panel's menu");
        let popup = PopupKind::Xdg(popup);
        if let Err(err) = self.popups.track_popup(popup.clone()) {
            tracing::warn!("failed to track layer popup: {err}");
            return;
        }
        if let PopupKind::Xdg(surface) = &popup
            && let Err(err) = surface.send_configure()
        {
            tracing::warn!("failed to configure layer popup: {err:?}");
        }
    }
}

delegate_layer_shell!(SpatilState);

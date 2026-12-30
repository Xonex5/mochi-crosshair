//! The crosshair on screen: a small layer-shell surface on the overlay
//! layer of each screen that shows it, above fullscreen games. It takes no
//! input, so clicks and keys go to the game under it, and it ignores the
//! space other surfaces reserve, like the island's, so it sits on the
//! screen's real center.
//!
//! It runs on a thread of its own with a calloop loop, and gets each new
//! [`Frame`] over a channel.
//!
//! With `wp_fractional_scale_v1` and `wp_viewporter`, it draws at the scale
//! the compositor prefers for each surface, like 1.25 or 1.5, so the
//! compositor doesn't resample it. Without them it draws at the output's
//! whole scale.

use std::collections::HashMap;

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_registry, delegate_shm,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{
            EventLoop,
            channel::{self, Channel, Sender},
        },
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, Dispatch, QueueHandle, delegate_noop,
            globals::registry_queue_init,
            protocol::{wl_output, wl_shm, wl_surface},
        },
        protocols::wp::{
            fractional_scale::v1::client::{
                wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
                wp_fractional_scale_v1::{self, WpFractionalScaleV1},
            },
            viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{
        Shm, ShmHandler,
        slot::{Buffer, SlotPool},
    },
};
use tokio::sync::mpsc;

use crate::look::{self, Image, Look, SCALE_ONE};

/// What to show, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub look: Look,
    /// From the screen's center, in logical pixels; right and down are
    /// positive.
    pub offset: (i32, i32),
    /// The screens to show it on, by connector name; none hides it.
    pub screens: Vec<String>,
}

/// Starts the overlay on a thread of its own and waits until it reaches the
/// compositor. Once started, the thread sends `(generation, why)` on
/// `stopped` if it stops on its own, after which the sender it returned
/// goes nowhere. It stops quietly when that sender is dropped.
pub fn start(
    generation: u64,
    stopped: mpsc::UnboundedSender<(u64, String)>,
) -> Result<Sender<Frame>, String> {
    let (frames, receiver) = channel::channel();
    let (ready, started) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("crosshair-overlay".to_owned())
        .spawn(move || {
            let mut ready = Some(ready);
            if let Err(error) = run(receiver, &mut ready) {
                match ready {
                    // It never started: `start` reports it.
                    Some(ready) => {
                        let _ = ready.send(Err(error));
                    }
                    None => {
                        let _ = stopped.send((generation, error));
                    }
                }
            }
        })
        .map_err(|error| format!("cannot start the overlay: {error}"))?;
    started
        .recv()
        .map_err(|_| "the overlay stopped while starting".to_owned())??;
    Ok(frames)
}

fn run(
    frames: Channel<Frame>,
    ready: &mut Option<std::sync::mpsc::Sender<Result<(), String>>>,
) -> Result<(), String> {
    let connection = Connection::connect_to_env()
        .map_err(|error| format!("cannot connect to the Wayland display: {error}"))?;
    let (globals, queue) = registry_queue_init::<Overlay>(&connection)
        .map_err(|error| format!("cannot read the Wayland globals: {error}"))?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|_| "the compositor has no wl_compositor".to_owned())?;
    let layer_shell = LayerShell::bind(&globals, &qh)
        .map_err(|_| "the compositor doesn't support wlr-layer-shell".to_owned())?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "the compositor has no wl_shm".to_owned())?;
    let pool = SlotPool::new(64 * 64 * 4, &shm)
        .map_err(|error| format!("cannot share memory with the compositor: {error}"))?;
    // Fractional scales need both: the scale to draw at, and a viewport to
    // show the larger buffer at the surface's logical size.
    let fractional = globals
        .bind::<WpFractionalScaleManagerV1, _, _>(&qh, 1..=1, ())
        .ok();
    let viewporter = globals.bind::<WpViewporter, _, _>(&qh, 1..=1, ()).ok();
    let fractional = fractional.zip(viewporter);

    let mut event_loop: EventLoop<Overlay> =
        EventLoop::try_new().map_err(|error| format!("cannot start the event loop: {error}"))?;
    WaylandSource::new(connection.clone(), queue)
        .insert(event_loop.handle())
        .map_err(|error| format!("cannot watch the Wayland socket: {error}"))?;
    event_loop
        .handle()
        .insert_source(frames, |event, _, overlay| match event {
            channel::Event::Msg(frame) => overlay.show(frame),
            channel::Event::Closed => overlay.exit = true,
        })
        .map_err(|error| format!("cannot listen for the crosshair: {error}"))?;

    let mut overlay = Overlay {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        shm,
        pool,
        fractional,
        qh,
        connection,
        failed: None,
        frame: None,
        images: HashMap::new(),
        shown: Vec::new(),
        exit: false,
    };
    if let Some(ready) = ready.take() {
        let _ = ready.send(Ok(()));
    }
    while !overlay.exit {
        event_loop
            .dispatch(None, &mut overlay)
            .map_err(|error| format!("lost the Wayland connection: {error}"))?;
    }
    overlay.failed.map_or(Ok(()), Err)
}

/// Where a surface goes on its screen, and at what scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Placement {
    side: i32,
    left: i32,
    top: i32,
    /// In 120ths, see [`SCALE_ONE`].
    scale: u32,
}

/// The crosshair on one screen.
struct Shown {
    screen: String,
    layer: LayerSurface,
    placement: Placement,
    configured: bool,
    /// The look it shows, to redraw only on a change.
    drawn: Option<Look>,
    /// Kept until the next one replaces it: the compositor may still read it.
    _buffer: Option<Buffer>,
    /// With fractional scaling: the surface's preferred scale, and its
    /// viewport.
    fractional: Option<(WpFractionalScaleV1, WpViewport)>,
    /// The scale the compositor prefers for it, in 120ths, once it said.
    preferred: Option<u32>,
}

impl Drop for Shown {
    fn drop(&mut self) {
        if let Some((scale, viewport)) = self.fractional.take() {
            scale.destroy();
            viewport.destroy();
        }
    }
}

struct Overlay {
    registry: RegistryState,
    outputs: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pool: SlotPool,
    /// When the compositor has both.
    fractional: Option<(WpFractionalScaleManagerV1, WpViewporter)>,
    qh: QueueHandle<Self>,
    connection: Connection,
    /// Why it stopped, when something went wrong.
    failed: Option<String>,
    frame: Option<Frame>,
    /// The current look, drawn once per scale.
    images: HashMap<u32, Image>,
    shown: Vec<Shown>,
    exit: bool,
}

impl Overlay {
    fn show(&mut self, frame: Frame) {
        if self.frame.as_ref().map(|f| &f.look) != Some(&frame.look) {
            self.images.clear();
        }
        self.frame = Some(frame);
        self.sync();
    }

    fn image(&mut self, scale: u32) -> &Image {
        let look = self
            .frame
            .as_ref()
            .map(|f| f.look.clone())
            .unwrap_or_default();
        self.images
            .entry(scale)
            .or_insert_with(|| look::render(&look, scale))
    }

    /// The screen's output, its logical size and its whole scale, in 120ths.
    fn screen(&self, name: &str) -> Option<(wl_output::WlOutput, (i32, i32), u32)> {
        self.outputs.outputs().find_map(|output| {
            let info = self.outputs.info(&output)?;
            if info.name.as_deref() != Some(name) {
                return None;
            }
            let scale = info.scale_factor.max(1);
            let size = info.logical_size.or_else(|| {
                let mode = info.modes.iter().find(|mode| mode.current)?;
                Some((mode.dimensions.0 / scale, mode.dimensions.1 / scale))
            })?;
            Some((output, size, scale.unsigned_abs() * SCALE_ONE))
        })
    }

    /// Brings the surfaces in line with the frame: one per screen that
    /// shows it, each in its place and with the current look.
    fn sync(&mut self) {
        let Some(frame) = self.frame.clone() else {
            return;
        };
        self.shown
            .retain(|shown| frame.screens.contains(&shown.screen));
        for name in &frame.screens {
            let Some((output, (width, height), scale)) = self.screen(name) else {
                // Not plugged in, or not described yet.
                self.shown.retain(|shown| &shown.screen != name);
                continue;
            };
            let index = self.shown.iter().position(|shown| &shown.screen == name);
            // The surface's own scale once the compositor gave one.
            let scale = index.and_then(|i| self.shown[i].preferred).unwrap_or(scale);
            let (side, center) = {
                let image = self.image(scale);
                (image.side, image.center())
            };
            let placement = Placement {
                side,
                left: width / 2 - center + frame.offset.0,
                top: height / 2 - center + frame.offset.1,
                scale,
            };
            if let Some(index) = index {
                let shown = &mut self.shown[index];
                let before = shown.placement;
                if before != placement {
                    shown.placement = placement;
                    place(&shown.layer, placement);
                }
                if before.side != placement.side || !shown.configured {
                    // The configure that answers the new size draws it.
                    shown.drawn = None;
                    shown.layer.commit();
                } else if before.scale != placement.scale
                    || shown.drawn.as_ref() != Some(&frame.look)
                {
                    self.draw(index);
                } else if before != placement {
                    // Moved only: the new margins apply with this commit.
                    shown.layer.commit();
                }
            } else {
                self.create(name.clone(), &output, placement);
            }
        }
        if let Err(error) = self.connection.flush() {
            self.failed = Some(format!("lost the Wayland connection: {error}"));
            self.exit = true;
        }
    }

    fn create(&mut self, screen: String, output: &wl_output::WlOutput, placement: Placement) {
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(
            &self.qh,
            surface,
            Layer::Overlay,
            Some("mochi-crosshair"),
            Some(output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        // Placed from the screen's edges, whatever the island reserves.
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        // An empty input region: every click goes through.
        if let Ok(region) = Region::new(&self.compositor) {
            layer
                .wl_surface()
                .set_input_region(Some(region.wl_region()));
        }
        let fractional = self.fractional.as_ref().map(|(manager, viewporter)| {
            let surface = layer.wl_surface();
            (
                manager.get_fractional_scale(surface, &self.qh, ()),
                viewporter.get_viewport(surface, &self.qh, ()),
            )
        });
        place(&layer, placement);
        layer.commit();
        self.shown.push(Shown {
            screen,
            layer,
            placement,
            configured: false,
            drawn: None,
            _buffer: None,
            fractional,
            preferred: None,
        });
    }

    fn draw(&mut self, index: usize) {
        let Some(look) = self.frame.as_ref().map(|f| f.look.clone()) else {
            return;
        };
        let scale = self.shown[index].placement.scale;
        let image = self.image(scale).clone();
        let pixels = image.buffer;
        let (buffer, canvas) =
            match self
                .pool
                .create_buffer(pixels, pixels, pixels * 4, wl_shm::Format::Argb8888)
            {
                Ok(created) => created,
                Err(error) => {
                    eprintln!("cannot make a buffer for the crosshair: {error}");
                    return;
                }
            };
        canvas[..image.pixels.len()].copy_from_slice(&image.pixels);
        let shown = &mut self.shown[index];
        let surface = shown.layer.wl_surface();
        match &shown.fractional {
            // The buffer at the scale, shown at the logical size.
            Some((_, viewport)) => {
                surface.set_buffer_scale(1);
                viewport.set_destination(image.side, image.side);
            }
            // Only whole scales come without a viewport.
            None => surface.set_buffer_scale((scale / SCALE_ONE).max(1) as i32),
        }
        surface.damage_buffer(0, 0, pixels, pixels);
        if let Err(error) = buffer.attach_to(surface) {
            eprintln!("cannot show the crosshair: {error}");
            return;
        }
        shown.layer.commit();
        shown.drawn = Some(look);
        shown._buffer = Some(buffer);
    }
}

impl Overlay {
    /// The compositor prefers another scale for a surface: draw it again at
    /// that scale.
    fn preferred_scale(&mut self, proxy: &WpFractionalScaleV1, scale: u32) {
        let Some(shown) = self.shown.iter_mut().find(|shown| {
            shown
                .fractional
                .as_ref()
                .is_some_and(|(own, _)| own == proxy)
        }) else {
            return;
        };
        if shown.preferred != Some(scale) {
            shown.preferred = Some(scale.max(1));
            self.sync();
        }
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for Overlay {
    fn event(
        overlay: &mut Self,
        proxy: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            overlay.preferred_scale(proxy, scale);
        }
    }
}

// These have no events.
delegate_noop!(Overlay: WpFractionalScaleManagerV1);
delegate_noop!(Overlay: WpViewporter);
delegate_noop!(Overlay: WpViewport);

fn place(layer: &LayerSurface, placement: Placement) {
    layer.set_size(placement.side as u32, placement.side as u32);
    layer.set_margin(placement.top, 0, 0, placement.left);
}

impl LayerShellHandler for Overlay {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.shown
            .retain(|shown| shown.layer.wl_surface() != layer.wl_surface());
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        _: LayerSurfaceConfigure,
        _: u32,
    ) {
        if let Some(index) = self
            .shown
            .iter()
            .position(|shown| shown.layer.wl_surface() == layer.wl_surface())
        {
            self.shown[index].configured = true;
            self.draw(index);
        }
    }
}

impl OutputHandler for Overlay {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.sync();
    }

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.sync();
    }

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.sync();
    }
}

impl CompositorHandler for Overlay {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl ShmHandler for Overlay {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Overlay {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState];
}

delegate_compositor!(Overlay);
delegate_output!(Overlay);
delegate_shm!(Overlay);
delegate_layer!(Overlay);
delegate_registry!(Overlay);

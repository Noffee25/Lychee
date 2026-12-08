//! Bringing a Wayland window to the front with an xdg-activation token.
//!
//! winit can't do this for a window that already exists (its `focus_window` does nothing on
//! Wayland), so this binds `xdg_activation_v1` on the app's own Wayland connection and asks for
//! the window's surface to be activated. The token has to come from a recent user action: the
//! drop-down player gets one from a click (see [`crate::tray::x11::Display::startup_id`]).

use std::ffi::c_void;

use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::{self, XdgActivationV1};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

struct State;

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut State, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<State>) {
    }
}

impl Dispatch<XdgActivationV1, ()> for State {
    fn event(_: &mut State, _: &XdgActivationV1, _: xdg_activation_v1::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {
    }
}

/// Activate the window whose `wl_surface` is `surface` on the connection `display` (both from the
/// window's raw handles) with `token`.
///
/// # Safety
/// `display` must be the live `wl_display` the surface belongs to and `surface` a live `wl_surface`
/// proxy, as the window's raw window handle gives them. Call it on the thread that runs the window.
pub unsafe fn activate(display: *mut c_void, surface: *mut c_void, token: &str) -> Result<()> {
    // SAFETY: the caller guarantees a live wl_display; a foreign display is never disconnected by us.
    let backend = unsafe { Backend::from_foreign_display(display.cast()) };
    let conn = Connection::from_backend(backend);
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let activation: XdgActivationV1 = globals.bind(&queue.handle(), 1..=1, ())?;
    // SAFETY: the caller guarantees a live wl_surface proxy on this display.
    let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.cast())? };
    let surface = WlSurface::from_id(&conn, id)?;
    activation.activate(token.to_string(), &surface);
    activation.destroy();
    queue.roundtrip(&mut State)?;
    Ok(())
}

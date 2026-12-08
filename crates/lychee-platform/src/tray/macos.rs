//! The macOS menu bar icon: an `NSStatusItem`. It lives on the main thread, whose run loop (run by
//! Slint's event loop) delivers its clicks.

use std::cell::RefCell;
use std::ptr::NonNull;

use block2::RcBlock;
use crossbeam_channel::Sender;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSBitmapFormat, NSBitmapImageRep, NSDeviceRGBColorSpace, NSEvent, NSEventMask, NSImage, NSScreen, NSStatusBar,
    NSStatusBarButton, NSStatusItem, NSSquareStatusItemLength,
};
use objc2_foundation::{NSRect, NSSize, NSString};

use super::{Icon, Rect, TrayEvent};

/// The icon's size in the menu bar, in points.
const POINTS: f64 = 18.0;

pub struct Tray {
    item: Retained<NSStatusItem>,
    /// The button's target (buttons don't keep theirs).
    _target: Retained<Target>,
    events: Sender<TrayEvent>,
    /// The global mouse monitor while the drop-down is open.
    monitor: RefCell<Option<Retained<AnyObject>>>,
    mtm: MainThreadMarker,
}

impl Tray {
    pub fn start(icon: Icon, tooltip: &str, events: Sender<TrayEvent>) -> Option<Tray> {
        let mtm = MainThreadMarker::new()?;
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength);
        let target = Target::new(mtm, events.clone());
        let button = item.button(mtm)?;
        if let Some(image) = template_image(&icon) {
            button.setImage(Some(&image));
        }
        button.setToolTip(Some(&NSString::from_str(tooltip)));
        let target_object: &AnyObject = &target;
        unsafe {
            button.setTarget(Some(target_object));
            button.setAction(Some(sel!(clicked:)));
        }
        // On the press, like the menus next to it; the right button too (there's no menu).
        button.sendActionOn(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown);
        let _ = events.send(TrayEvent::Shown(true));
        Some(Tray { item, _target: target, events, monitor: RefCell::new(None), mtm })
    }

    pub fn set_tooltip(&self, text: &str) {
        if let Some(button) = self.item.button(self.mtm) {
            button.setToolTip(Some(&NSString::from_str(text)));
        }
    }

    /// While the drop-down is open, report clicks in other apps: opening it doesn't take the focus
    /// from the app in front, so it can't rely on losing the focus.
    pub fn watch_outside_clicks(&self, on: bool) {
        let mut monitor = self.monitor.borrow_mut();
        if on && monitor.is_none() {
            let events = self.events.clone();
            let handler = RcBlock::new(move |_event: NonNull<NSEvent>| {
                let _ = events.send(TrayEvent::ClickedOutside);
            });
            *monitor = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
                NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown,
                &handler,
            );
        } else if !on {
            if let Some(m) = monitor.take() {
                unsafe { NSEvent::removeMonitor(&m) };
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.watch_outside_clicks(false);
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Target` doesn't implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LycheeTrayTarget"]
    #[ivars = Sender<TrayEvent>]
    struct Target;

    impl Target {
        #[unsafe(method(clicked:))]
        fn clicked(&self, sender: Option<&NSStatusBarButton>) {
            if let Some(event) = sender.and_then(|button| click(button, self.mtm())) {
                let _ = self.ivars().send(event);
            }
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker, events: Sender<TrayEvent>) -> Retained<Target> {
        let this = Target::alloc(mtm).set_ivars(events);
        unsafe { msg_send![super(this), init] }
    }
}

/// Where the button is and the usable part of its screen, in points from the top-left corner of
/// the main screen (the one with the menu bar), as winit places windows.
fn click(button: &NSStatusBarButton, mtm: MainThreadMarker) -> Option<TrayEvent> {
    let window = button.window()?;
    let frame = window.convertRectToScreen(button.convertRect_toView(button.bounds(), None));
    let main = NSScreen::screens(mtm).firstObject()?;
    let top = main.frame().size.height;
    let flip = |r: NSRect| {
        Rect::new(
            r.origin.x.round() as i32,
            (top - r.origin.y - r.size.height).round() as i32,
            r.size.width.round() as i32,
            r.size.height.round() as i32,
        )
    };
    let area = window.screen().unwrap_or(main).visibleFrame();
    Some(TrayEvent::Clicked { icon: flip(frame), area: flip(area), scale: 1.0 })
}

/// The icon as a template image (macOS tints it for the menu bar), drawn 18 points tall.
fn template_image(icon: &Icon) -> Option<Retained<NSImage>> {
    let side = icon.size as isize;
    if side == 0 || icon.rgba.len() < (side * side * 4) as usize {
        return None;
    }
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bitmapFormat_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            side,
            side,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            NSBitmapFormat::AlphaNonpremultiplied,
            side * 4,
            32,
        )
    }?;
    let data = rep.bitmapData();
    if data.is_null() {
        return None;
    }
    // SAFETY: the rep made room for `side` rows of `side * 4` bytes.
    unsafe { std::ptr::copy_nonoverlapping(icon.rgba.as_ptr(), data, (side * side * 4) as usize) };
    let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(POINTS, POINTS));
    image.addRepresentation(&rep);
    image.setTemplate(true);
    Some(image)
}

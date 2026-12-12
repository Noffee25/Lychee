//! Cover images for the UI: decoded on a background thread, kept in small LRU caches.
//!
//! `slint::Image` must be created on the UI thread, so the worker sends back raw pixel buffers
//! and the UI thread wraps them. Grids only ask for the covers of rows actually on screen.
//!
//! FemtoVG draws images without mipmaps, so one drawn at less than half its size skips pixels and
//! a detailed cover sparkles (the 720 px cover in the drop-down's 64 px box did). Covers that are
//! always drawn at one size are therefore scaled to it here, in physical pixels: see `Size`.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use crossbeam_channel::{Receiver, Sender};
use image::imageops::FilterType;
use lru::LruCache;
use lychee_library::{Library, THUMB};
use slint::{Image, Rgb8Pixel, SharedPixelBuffer};

/// How big a cover is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Size {
    /// The 320 px thumbnail as it is, for album tiles: they're 168–231 px wide, depending on the window.
    Thumb,
    /// This many logical pixels wide: scaled to that many times the window's scale factor.
    Px(u16),
}

// Covers with a fixed size, in logical pixels. Keep them in step with the `.slint` files.
#[cfg(not(phone_ui))]
impl Size {
    /// A playlist in the sidebar (`NavItem`, widgets.slint).
    pub const SIDEBAR: Size = Size::Px(18);
    /// Song rows (views/tracks.slint).
    pub const SONG_ROW: Size = Size::Px(36);
    /// Results in the Ctrl+K palette (views/overlays.slint).
    pub const PALETTE: Size = Size::Px(36);
    /// Queue rows (views/right-panel.slint).
    pub const QUEUE_ROW: Size = Size::Px(40);
    /// The tag editor's album picker (views/editor.slint).
    pub const PICKER_ROW: Size = Size::Px(40);
    /// Rows on the Artists page (views/browse.slint).
    pub const ARTIST_ROW: Size = Size::Px(44);
    /// The player bar (views/player-bar.slint).
    pub const PLAYER_BAR: Size = Size::Px(52);
    /// The mini player (mini.slint).
    pub const MINI: Size = Size::Px(60);
    /// The tray's drop-down (tray.slint).
    pub const DROP_DOWN: Size = Size::Px(64);
    /// The tilted cover on a genre tile (views/browse.slint): 0.48 of the tile's width, at most this.
    pub const GENRE: Size = Size::Px(112);
    /// A playlist's header (views/tracks.slint).
    pub const PLAYLIST_HEADER: Size = Size::Px(132);
    /// An artist's header (views/browse.slint).
    pub const ARTIST_HEADER: Size = Size::Px(168);
    /// An album's header (views/album.slint).
    pub const ALBUM_HEADER: Size = Size::Px(212);
    /// The big cover above the queue (views/right-panel.slint): the panel's width less its padding.
    pub const PANEL: Size = Size::Px(308);
}

// The phone interface (ui/phone/) draws the same models at its own sizes. Keep these in step with its
// `.slint` files in the same way. Skia (Android's renderer) has no mipmaps either.
#[cfg(phone_ui)]
#[cfg_attr(target_os = "android", allow(dead_code))]
impl Size {
    /// A playlist in the Library tab (`PlaylistItem`, library.slint; 44 px in the "Add to playlist" sheet).
    pub const SIDEBAR: Size = Size::Px(54);
    /// Song rows (`TrackItem`, kit.slint).
    pub const SONG_ROW: Size = Size::Px(46);
    /// Search results (search.slint).
    pub const PALETTE: Size = Size::Px(48);
    /// The queue in Now Playing (player.slint).
    pub const QUEUE_ROW: Size = Size::Px(44);
    /// Rows on the Artists tab (`ArtistItem`, library.slint).
    pub const ARTIST_ROW: Size = Size::Px(50);
    /// The mini player above the tabs (48 px, player.slint) and Now Playing's sheet (52 px, sheets.slint).
    pub const PLAYER_BAR: Size = Size::Px(52);
    /// The album in a sheet's header (sheets.slint), for an album page and its songs.
    pub const SHEET: Size = Size::Px(52);
    /// The tilted cover on a genre tile (library.slint): 0.47 of the tile's width, which stays under 233 px.
    pub const GENRE: Size = Size::Px(110);
    /// A playlist's header (library.slint).
    pub const PLAYLIST_HEADER: Size = Size::Px(116);
    /// An artist's header (library.slint).
    pub const ARTIST_HEADER: Size = Size::Px(168);
    /// An album's header (library.slint): the page's width less 112 px, at most this.
    pub const ALBUM_HEADER: Size = Size::Px(300);
    /// Now Playing's cover (player.slint): as large as fits, at most 600 px wide. Covers are never
    /// enlarged, so on most phones this is the 720 px cover as it is.
    pub const PANEL: Size = Size::Px(600);
    /// Not on a phone: the desktop's tag editor, mini player and tray drop-down.
    pub const PICKER_ROW: Size = Size::Px(40);
    pub const MINI: Size = Size::Px(60);
    pub const DROP_DOWN: Size = Size::Px(64);
}

impl Size {
    /// A cover in a 2×2 mosaic this big (playlists).
    pub fn mosaic_tile(self) -> Size {
        match self {
            Size::Px(px) => Size::Px(px.div_ceil(2)),
            Size::Thumb => Size::Thumb,
        }
    }

    /// How many physical pixels wide the cover is at this scale factor, rounded up so a cover is
    /// never stretched (`None`: the thumbnail as it is).
    pub fn physical(self, scale: f32) -> Option<u32> {
        match self {
            Size::Thumb => None,
            Size::Px(px) => Some((f32::from(px) * scale).ceil().max(1.0) as u32),
        }
    }
}

/// A cover at one size: its key and, when it's scaled, its size in physical pixels.
type Slot = (String, Option<u32>);
type Decoded = (Slot, Option<SharedPixelBuffer<Rgb8Pixel>>);

pub struct ImageCache {
    library: Arc<Library>,
    /// Album tiles and rows.
    small: RefCell<LruCache<Slot, Image>>,
    /// Headers and the side panel's cover.
    large: RefCell<LruCache<Slot, Image>>,
    pending: RefCell<HashSet<Slot>>,
    missing: RefCell<HashSet<String>>,
    requests: Sender<(Slot, PathBuf)>,
    results: Receiver<Decoded>,
    /// The main window's scale factor.
    scale: Cell<f32>,
    /// Decode on the calling thread instead (used for headless screenshots).
    synchronous: bool,
}

impl ImageCache {
    pub fn new(library: Arc<Library>, synchronous: bool) -> ImageCache {
        let (req_tx, req_rx) = crossbeam_channel::unbounded::<(Slot, PathBuf)>();
        let (res_tx, res_rx) = crossbeam_channel::unbounded::<Decoded>();
        for i in 0..2 {
            let rx = req_rx.clone();
            let tx = res_tx.clone();
            let _ = thread::Builder::new().name(format!("lychee-images-{i}")).spawn(move || {
                while let Ok((slot, path)) = rx.recv() {
                    let buf = decode(&path, slot.1);
                    let _ = tx.send((slot, buf));
                }
            });
        }
        ImageCache {
            library,
            small: RefCell::new(LruCache::new(NonZeroUsize::new(360).unwrap())),
            large: RefCell::new(LruCache::new(NonZeroUsize::new(16).unwrap())),
            pending: RefCell::default(),
            missing: RefCell::default(),
            requests: req_tx,
            results: res_rx,
            scale: Cell::new(1.0),
            synchronous,
        }
    }

    /// The main window's scale factor, for covers asked for from now on. Returns whether it changed:
    /// the covers on screen are then the wrong size.
    pub fn set_scale(&self, scale: f32) -> bool {
        if !scale.is_finite() || scale <= 0.0 || scale == self.scale.get() {
            return false;
        }
        self.scale.set(scale);
        true
    }

    fn slot(&self, key: &str, size: Size) -> Slot {
        (key.to_string(), size.physical(self.scale.get()))
    }

    fn path(&self, slot: &Slot) -> PathBuf {
        match slot.1 {
            Some(px) if px > THUMB => self.library.artwork_large(&slot.0),
            _ => self.library.artwork_thumb(&slot.0),
        }
    }

    fn cache(&self, slot: &Slot) -> &RefCell<LruCache<Slot, Image>> {
        match slot.1 {
            Some(px) if px > 160 => &self.large,
            _ => &self.small,
        }
    }

    /// The image if it is ready; otherwise schedule it and return `None`.
    pub fn get(&self, key: &str, size: Size) -> Option<Image> {
        let slot = self.slot(key, size);
        if let Some(img) = self.cache(&slot).borrow_mut().get(&slot) {
            return Some(img.clone());
        }
        if self.missing.borrow().contains(key) {
            return None;
        }
        if self.synchronous {
            return self.get_now(key, size);
        }
        if !self.pending.borrow().contains(&slot) {
            let path = self.path(&slot);
            self.pending.borrow_mut().insert(slot.clone());
            let _ = self.requests.send((slot, path));
        }
        None
    }

    /// Decode right away on this thread (one-off images such as the now-playing cover).
    pub fn get_now(&self, key: &str, size: Size) -> Option<Image> {
        let slot = self.slot(key, size);
        if let Some(img) = self.cache(&slot).borrow_mut().get(&slot) {
            return Some(img.clone());
        }
        match decode(&self.path(&slot), slot.1) {
            Some(buf) => {
                let img = Image::from_rgb8(buf);
                self.cache(&slot).borrow_mut().put(slot, img.clone());
                Some(img)
            }
            None => {
                self.missing.borrow_mut().insert(key.to_string());
                None
            }
        }
    }

    /// Collect finished decodes. Returns the keys that just became available.
    pub fn poll(&self) -> Vec<String> {
        let mut ready = Vec::new();
        while let Ok((slot, buf)) = self.results.try_recv() {
            self.pending.borrow_mut().remove(&slot);
            match buf {
                Some(buf) => {
                    self.cache(&slot).borrow_mut().put(slot.clone(), Image::from_rgb8(buf));
                    ready.push(slot.0);
                }
                None => {
                    self.missing.borrow_mut().insert(slot.0);
                }
            }
        }
        ready
    }

    /// Forget negative lookups after a rescan (new art may exist now).
    pub fn clear_missing(&self) {
        self.missing.borrow_mut().clear();
    }
}

/// Decode a cover. With `px`, scale it so its shorter side is that many pixels: covers fill their
/// box and crop the rest. Smaller images aren't enlarged (Slint would blur them the same way).
pub fn decode(path: &Path, px: Option<u32>) -> Option<SharedPixelBuffer<Rgb8Pixel>> {
    let mut img = image::open(path).ok()?.into_rgb8();
    let side = img.width().min(img.height());
    if let Some(px) = px.filter(|px| side > *px) {
        let fit = |n: u32| (u64::from(n) * u64::from(px)).div_ceil(u64::from(side)) as u32;
        img = image::imageops::resize(&img, fit(img.width()), fit(img.height()), FilterType::Lanczos3);
    }
    Some(SharedPixelBuffer::clone_from_slice(img.as_raw(), img.width(), img.height()))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The desktop's sizes (the phone interface has its own).
    #[cfg(not(phone_ui))]
    #[test]
    fn physical_sizes_round_up() {
        assert_eq!(Size::DROP_DOWN.physical(1.0), Some(64));
        assert_eq!(Size::PLAYER_BAR.physical(2.0), Some(104));
        assert_eq!(Size::SONG_ROW.physical(1.25), Some(45));
        assert_eq!(Size::Px(10).physical(1.15), Some(12));
        assert_eq!(Size::SIDEBAR.physical(0.0), Some(1));
        assert_eq!(Size::Thumb.physical(2.0), None);
        assert_eq!(Size::SIDEBAR.mosaic_tile(), Size::Px(9));
    }

    #[test]
    fn covers_are_scaled_down_to_their_box() {
        let dir = std::env::temp_dir().join(format!("lychee-images-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cover.png");
        image::RgbImage::from_fn(320, 300, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 0]))
            .save(&path)
            .unwrap();
        let size = |px| decode(&path, px).map(|b| (b.width(), b.height()));
        // The shorter side fills the box; the other keeps the shape.
        assert_eq!(size(Some(64)), Some((69, 64)));
        assert_eq!(size(Some(300)), Some((320, 300)));
        // Never enlarged, and unscaled without a size.
        assert_eq!(size(Some(600)), Some((320, 300)));
        assert_eq!(size(None), Some((320, 300)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

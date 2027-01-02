//! What happens to a region once the user has taken it: cut it out of the captured pictures, make the formats, put them on the clipboard
//! and, when the setting says so, write the file (PNG, JPEG or WebP, as the setting says) to the save folder. All of it runs on a thread
//! of its own, after the overlay is gone ([`run`]); the steps are in [`process`], over a clipboard trait, so that the tests run them
//! against a fake clipboard and a folder of their own and the real clipboard is never touched by a test.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::RenderImage;

use super::plan::Outcome;
use crate::annot::model::Item;
use crate::rect::Rect;
use crate::settings::{Format, Settings};
use crate::snip::clip::{ClipApi, SystemClipboard, Written, copy_file, write};
use crate::snip::encode::{Formats, file_bytes};
use crate::snip::frame::{Part, crop_parts};
use crate::snip::kept;
use crate::snip::save::{LocalTime, file_name, save_file};
use crate::snip::tone::Linear;

/// One captured monitor as the overlay holds it: its place on the virtual screen and the picture, which the overlay draws and the cut
/// reads. The pixels live once, inside the picture (B G R A, top row first).
#[derive(Clone)]
pub struct Source {
    pub rect: Rect,
    pub width: u32,
    pub height: u32,
    pub image: Arc<RenderImage>,
    /// The monitor in light values, when it has HDR highlights: the cut takes them from here.
    pub light: Option<Arc<Linear>>,
}

impl Source {
    /// The captured monitor as the overlay holds it. The bytes move into the picture (no second copy of a screen). `None` when the
    /// frame's bytes are not its size.
    pub fn from_frame(rect: Rect, f: crate::snip::frame::Frame) -> Option<Source> {
        let (width, height) = (f.width, f.height);
        let buf = image::RgbaImage::from_raw(width, height, f.bgra)?;
        Some(Source { rect, width, height, image: Arc::new(RenderImage::new(vec![image::Frame::new(buf)])), light: None })
    }

    pub(super) fn part(&self) -> Part<'_> {
        // (a picture without bytes makes a part of the wrong size, which the cut refuses)
        Part { rect: self.rect, width: self.width, height: self.height, bgra: self.image.as_bytes(0).unwrap_or(&[]), light: self.light.as_deref() }
    }
}

/// How a snip becomes a file: the format, the JPEG quality, and the start of the name (the word for a snip in the interface's language).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub format: Format,
    pub quality: u8,
    pub stem: String,
    /// `Some`: the clipboard gets the snip as a file and no picture; the file is kept in this folder (`kept`).
    pub copy_file: Option<PathBuf>,
}

impl Output {
    pub fn of(s: &Settings) -> Output {
        Output { format: s.format, quality: s.quality, stem: crate::text::snip_name().to_string(), copy_file: s.copy_file.then(kept::dir) }
    }
}

/// The bytes `Save` writes, in the format of the setting.
#[derive(Clone)]
pub struct FileBytes {
    pub bytes: Arc<Vec<u8>>,
    pub ext: &'static str,
    /// The file name for the moment of the snip.
    pub name: String,
}

/// What [`process`] made: the notice's facts and the file `Save` writes.
pub struct Made {
    pub outcome: Outcome,
    pub file: Option<FileBytes>,
    /// The kept copy the clipboard points to, when the snip was copied as a file.
    kept: Option<(u64, PathBuf)>,
}

impl Made {
    /// The kept copy a notification leads back to: its id and its path. Made now if the clipboard did not need one. Blocking.
    pub fn keep(&self) -> Option<(u64, PathBuf)> {
        self.kept.clone().or_else(|| self.file.as_ref().and_then(|f| kept::keep(&kept::dir(), &f.bytes, &f.name).ok()))
    }

    /// A snip that came to nothing before there was a picture: the notice says it could not be taken. `why` goes to the log, not the user.
    pub fn failed(why: &str) -> Made {
        Made { outcome: Outcome { size: None, copied: Err(why.to_string()), saved: None, has_png: false }, file: None, kept: None }
    }
}

/// The steps without annotations (what the tests of the cut, the formats and the file run).
#[cfg(test)]
pub fn process(parts: &[Part<'_>], region: Rect, save_dir: Option<&Path>, clip: &mut dyn ClipApi, now: &LocalTime, out: &Output) -> Made {
    process_items(parts, region, &[], false, save_dir, clip, now, out)
}

/// The steps. `items`: the annotations, drawn onto the cut at the capture's own pixels before anything is made of it. `save_dir`:
/// `Some` writes the file there too (the setting that saves every snip).
#[allow(clippy::too_many_arguments)]
pub fn process_items(parts: &[Part<'_>], region: Rect, items: &[Item], connect_steps: bool, save_dir: Option<&Path>, clip: &mut dyn ClipApi, now: &LocalTime, out: &Output) -> Made {
    let Some(mut frame) = crop_parts(parts, region) else {
        return Made { outcome: Outcome { size: None, copied: Err("the region could not be cut".into()), saved: None, has_png: false }, file: None, kept: None };
    };
    if !crate::annot::raster::render(&mut frame, (region.left, region.top), items, connect_steps) {
        log::warn!("snip: the annotations could not be drawn; the picture goes without them");
    }
    let size = (frame.width, frame.height);
    let formats = out.copy_file.is_none().then(|| Formats::of(&frame));
    // (the file is made while the frame is still here: PNG is the clipboard's bytes already, the others are made from the pixels)
    let bytes = match (&formats, out.format) {
        (Some(f), Format::Png) => f.png.clone(),
        (_, format) => file_bytes(&frame, format, out.quality),
    };
    let ext = out.format.extension();
    let file = (!bytes.is_empty()).then(|| FileBytes { bytes: Arc::new(bytes), ext, name: file_name(&out.stem, ext, now) });
    drop(frame);
    let mut kept = None;
    let copied = match (&formats, &file, &out.copy_file) {
        (Some(f), _, _) => write(clip, f),
        (None, Some(f), Some(dir)) => kept::keep(dir, &f.bytes, &f.name).map_err(|e| format!("{}: {e}", dir.display())).and_then(|k| {
            let path = &kept.insert(k).1;
            copy_file(clip, path).map(|()| Written::All)
        }),
        _ => Err("the picture could not be encoded".to_string()),
    };
    let saved = match (save_dir, &file) {
        (Some(dir), Some(f)) => Some(save_file(dir, &f.bytes, &out.stem, f.ext, now).map_err(|e| e.to_string())),
        _ => None,
    };
    Made { outcome: Outcome { size: Some(size), copied, saved, has_png: file.is_some() }, file, kept }
}

/// A clipboard that could not even be made: every step says why.
struct NoClipboard(String);

impl ClipApi for NoClipboard {
    fn open(&mut self) -> Result<(), String> {
        Err(self.0.clone())
    }
    fn empty(&mut self) -> Result<(), String> {
        Err(self.0.clone())
    }
    fn set(&mut self, _: crate::snip::clip::Format, _: &[u8]) -> Result<(), String> {
        Err(self.0.clone())
    }
    fn close(&mut self) {}
}

/// A clipboard that takes everything and keeps nothing (the debug build's `HYPERSNIP_TEST_NOCLIP=1`: a test run must not touch the
/// user's own clipboard).
#[cfg(debug_assertions)]
struct NullClipboard;

#[cfg(debug_assertions)]
impl ClipApi for NullClipboard {
    fn open(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn empty(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn set(&mut self, _: crate::snip::clip::Format, _: &[u8]) -> Result<(), String> {
        Ok(())
    }
    fn close(&mut self) {}
}

/// Crops `region` from `sources` and rasterises `items` onto it with full connector styling (used by Pin).
pub fn crop_annotated_connect(
    sources: &[Source],
    region: Rect,
    items: &[Item],
    connect_steps: bool,
    cfg: crate::annot::raster::ConnectConfig,
) -> Option<crate::snip::frame::Frame> {
    let parts: Vec<Part<'_>> = sources.iter().map(Source::part).collect();
    let mut frame = crop_parts(&parts, region)?;
    if !crate::annot::raster::render_with_connect(&mut frame, (region.left, region.top), items, connect_steps, cfg) {
        log::warn!("snip: the annotations could not be drawn; pinning without them");
    }
    Some(frame)
}

/// Crops `region` from `sources` and rasterises `items` onto it with styled step connectors (used by Pin).
pub fn crop_annotated_styled(
    sources: &[Source],
    region: Rect,
    items: &[Item],
    connect_steps: bool,
    connect_head: crate::annot::model::ArrowEnds,
    connect_style: crate::annot::model::StrokeStyle,
) -> Option<crate::snip::frame::Frame> {
    crop_annotated_connect(sources, region, items, connect_steps, crate::annot::raster::ConnectConfig { ends: connect_head, style: connect_style, ..Default::default() })
}

/// The real thing, for a thread of its own with full connector styling.
pub fn run_connect(
    sources: &[Source],
    region: Rect,
    items: &[Item],
    connect_steps: bool,
    cfg: crate::annot::raster::ConnectConfig,
    settings: &Settings,
    out: &Output,
) -> Made {
    let parts: Vec<Part<'_>> = sources.iter().map(Source::part).collect();
    let dir = if settings.autosave { settings.save_folder() } else { None };
    let now = crate::snip::save::local_time();
    #[cfg(debug_assertions)]
    if crate::testhook::no_clipboard() {
        let made = process_items_connect(&parts, region, items, connect_steps, cfg, dir.as_deref(), &mut NullClipboard, &now, out);
        if let (Some(path), Some(f)) = (std::env::var_os("HYPERSNIP_TEST_OUT"), &made.file) {
            let _ = std::fs::write(path, &*f.bytes);
        }
        return made;
    }
    match SystemClipboard::new() {
        Ok(mut clip) => process_items_connect(&parts, region, items, connect_steps, cfg, dir.as_deref(), &mut clip, &now, out),
        Err(e) => process_items_connect(&parts, region, items, connect_steps, cfg, dir.as_deref(), &mut NoClipboard(e), &now, out),
    }
}

/// The real thing, for a thread of its own with styled step connectors.
pub fn run_styled(
    sources: &[Source],
    region: Rect,
    items: &[Item],
    connect_steps: bool,
    connect_head: crate::annot::model::ArrowEnds,
    connect_style: crate::annot::model::StrokeStyle,
    settings: &Settings,
    out: &Output,
) -> Made {
    run_connect(sources, region, items, connect_steps, crate::annot::raster::ConnectConfig { ends: connect_head, style: connect_style, ..Default::default() }, settings, out)
}

/// The steps with full `ConnectConfig` step connector styling.
#[allow(clippy::too_many_arguments)]
pub fn process_items_connect(
    parts: &[Part<'_>],
    region: Rect,
    items: &[Item],
    connect_steps: bool,
    cfg: crate::annot::raster::ConnectConfig,
    save_dir: Option<&Path>,
    clip: &mut dyn ClipApi,
    now: &LocalTime,
    out: &Output,
) -> Made {
    let Some(mut frame) = crop_parts(parts, region) else {
        return Made { outcome: Outcome { size: None, copied: Err("the region could not be cut".into()), saved: None, has_png: false }, file: None, kept: None };
    };
    if !crate::annot::raster::render_with_connect(&mut frame, (region.left, region.top), items, connect_steps, cfg) {
        log::warn!("snip: the annotations could not be drawn; the picture goes without them");
    }
    let size = (frame.width, frame.height);
    let formats = out.copy_file.is_none().then(|| Formats::of(&frame));
    let bytes = match (&formats, out.format) {
        (Some(f), Format::Png) => f.png.clone(),
        (_, format) => file_bytes(&frame, format, out.quality),
    };
    let ext = out.format.extension();
    let file = (!bytes.is_empty()).then(|| FileBytes { bytes: Arc::new(bytes), ext, name: file_name(&out.stem, ext, now) });
    drop(frame);
    let mut kept = None;
    let copied = match (&formats, &file, &out.copy_file) {
        (Some(f), _, _) => write(clip, f),
        (None, Some(f), Some(dir)) => kept::keep(dir, &f.bytes, &f.name).map_err(|e| format!("{}: {e}", dir.display())).and_then(|k| {
            let path = &kept.insert(k).1;
            copy_file(clip, path).map(|()| Written::All)
        }),
        _ => Err("the picture could not be encoded".to_string()),
    };
    let saved = match (save_dir, &file) {
        (Some(dir), Some(f)) => Some(save_file(dir, &f.bytes, &out.stem, f.ext, now).map_err(|e| e.to_string())),
        _ => None,
    };
    Made { outcome: Outcome { size: Some(size), copied, saved, has_png: file.is_some() }, file, kept }
}

/// The steps with custom step connector arrow head and stroke style.
#[allow(clippy::too_many_arguments)]
pub fn process_items_styled(
    parts: &[Part<'_>],
    region: Rect,
    items: &[Item],
    connect_steps: bool,
    connect_head: crate::annot::model::ArrowEnds,
    connect_style: crate::annot::model::StrokeStyle,
    save_dir: Option<&Path>,
    clip: &mut dyn ClipApi,
    now: &LocalTime,
    out: &Output,
) -> Made {
    process_items_connect(parts, region, items, connect_steps, crate::annot::raster::ConnectConfig { ends: connect_head, style: connect_style, ..Default::default() }, save_dir, clip, now, out)
}

/// Crops `region` from `sources` and rasterises `items` onto it (used by Pin to open a floating window).
pub fn crop_annotated(sources: &[Source], region: Rect, items: &[Item], connect_steps: bool) -> Option<crate::snip::frame::Frame> {
    crop_annotated_connect(sources, region, items, connect_steps, crate::annot::raster::ConnectConfig::default())
}

/// The real thing, for a thread of its own: the clipboard, the folder and the clock are the system's.
pub fn run(sources: &[Source], region: Rect, items: &[Item], connect_steps: bool, settings: &Settings, out: &Output) -> Made {
    let parts: Vec<Part<'_>> = sources.iter().map(Source::part).collect();
    let dir = if settings.autosave { settings.save_folder() } else { None };
    let now = crate::snip::save::local_time();
    #[cfg(debug_assertions)]
    if crate::testhook::no_clipboard() {
        let made = process_items(&parts, region, items, connect_steps, dir.as_deref(), &mut NullClipboard, &now, out);
        // (a test run reads the result from a file it names: the clipboard is not touched)
        if let (Some(path), Some(f)) = (std::env::var_os("HYPERSNIP_TEST_OUT"), &made.file) {
            let _ = std::fs::write(path, f.bytes.as_slice());
        }
        return made;
    }
    match SystemClipboard::new() {
        Ok(mut clip) => process_items(&parts, region, items, connect_steps, dir.as_deref(), &mut clip, &now, out),
        Err(e) => process_items(&parts, region, items, connect_steps, dir.as_deref(), &mut NoClipboard(e), &now, out),
    }
}

/// `Save`: writes the file to the save folder under the name for this moment. Runs on a thread of its own.
pub fn save_now(file: &FileBytes, settings: &Settings, stem: &str) -> Result<std::path::PathBuf, String> {
    let dir = settings.save_folder().ok_or_else(|| "the Pictures folder could not be found".to_string())?;
    save_file(&dir, &file.bytes, stem, file.ext, &crate::snip::save::local_time()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snip::clip::{Format, file_drop};
    use crate::snip::frame::Frame;

    /// A fake clipboard that keeps what it is given.
    #[derive(Default)]
    struct Fake {
        stored: Vec<(Format, Vec<u8>)>,
        fail_open: bool,
    }
    impl ClipApi for Fake {
        fn open(&mut self) -> Result<(), String> {
            if self.fail_open { Err("busy".into()) } else { Ok(()) }
        }
        fn empty(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn set(&mut self, f: Format, b: &[u8]) -> Result<(), String> {
            self.stored.push((f, b.to_vec()));
            Ok(())
        }
        fn close(&mut self) {}
    }

    const NOW: LocalTime = LocalTime { year: 2026, month: 11, day: 13, hour: 3, minute: 4, second: 5 };
    fn out() -> Output {
        Output { format: crate::settings::Format::Png, quality: 90, stem: "Screen snip".into(), copy_file: None }
    }

    /// A frame whose pixel at (x, y) says where it is.
    fn marked(w: u32, h: u32, tag: u8) -> Frame {
        let mut v = Vec::new();
        for y in 0..h {
            for x in 0..w {
                v.extend_from_slice(&[x as u8, y as u8, tag, 255]);
            }
        }
        Frame { width: w, height: h, bgra: v }
    }

    fn two_monitors<'a>(a: &'a Frame, b: &'a Frame) -> Vec<Part<'a>> {
        vec![
            Part { rect: Rect::new(0, 0, 200, 100), width: 200, height: 100, bgra: &a.bgra, light: None },
            Part { rect: Rect::new(-120, -50, 0, 250), width: 120, height: 300, bgra: &b.bgra, light: None },
        ]
    }

    struct Scratch(std::path::PathBuf);
    impl Scratch {
        fn new(tag: &str) -> Scratch {
            let p = std::env::temp_dir().join(format!("rf-snip-finish-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            Scratch(p)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_source_made_from_a_captured_frame_hands_the_cut_the_same_bytes_in_the_same_order() {
        // Frame -> RenderImage (what the overlay draws) -> Source::part (what the cut reads): the bytes, their order and the size survive
        let f = marked(7, 5, 9);
        let want = f.bgra.clone();
        let src = Source::from_frame(Rect::new(-7, 10, 0, 15), f).expect("a frame of its own size");
        let part = src.part();
        assert_eq!((part.width, part.height, part.rect), (7, 5, Rect::new(-7, 10, 0, 15)));
        assert_eq!(part.bgra, &want[..], "B G R A, top row first, no padding, no swapped channels");
        // and the cut out of it, through the whole chain, has the pixel the frame had there
        let made = process(&[part], Rect::new(-5, 11, -2, 13), None, &mut Fake::default(), &NOW, &out());
        assert_eq!(made.outcome.size, Some((3, 2)));
        let png = made.file.unwrap().bytes;
        let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap().to_rgb8();
        // frame pixel (2, 1) = [x, y, tag] in B G R order = r 9, g 1, b 2
        assert_eq!(img.get_pixel(0, 0).0, [9, 1, 2]);
        assert_eq!(img.get_pixel(2, 1).0, [9, 2, 4]);
    }

    #[test]
    fn annotations_are_drawn_onto_the_cut_in_the_pixels_of_the_file_whatever_the_origin() {
        use crate::annot::model::{Color, Doc, FRect, Kind, Tool};
        // a monitor left of the primary one: its pixels are at negative coordinates
        let f = Frame::filled(100, 80, [10, 20, 30, 255]);
        let part = Part { rect: Rect::new(-100, 0, 0, 80), width: 100, height: 80, bgra: &f.bgra, light: None };
        let region = Rect::new(-90, 10, -30, 60);
        let mut d = Doc::new(region, Rect::new(-100, 0, 0, 80), 1.0, Color(255, 0, 0));
        d.tool = Tool::Rect;
        let mut it = d.new_item(Kind::Rect { r: FRect { l: -80.0, t: 20.0, r: -40.0, b: 50.0 }, shape: crate::annot::model::ShapeKind::Rect, sides: 4, radius: 0.0, style: crate::annot::model::StrokeStyle::Solid, dash_scale: 1.0, fill: None });
        it.width = 4.0;
        let mut clip = Fake::default();
        let made = process_items(&[part], region, &[it], false, None, &mut clip, &NOW, &out());
        assert_eq!(made.outcome.size, Some((60, 50)), "the file is the size of the region: annotations do not grow it");
        let png = made.file.unwrap().bytes;
        let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap().to_rgb8();
        // the rectangle's top edge is at y = 20 - 10 = 10, its left edge at x = -80 + 90 = 10
        assert_eq!(img.get_pixel(30, 10).0, [255, 0, 0]);
        assert_eq!(img.get_pixel(10, 25).0, [255, 0, 0]);
        assert_eq!(img.get_pixel(30, 25).0, [30, 20, 10], "inside the outline the picture is as captured (R G B of B G R 10 20 30)");
        assert_eq!(img.get_pixel(5, 5).0, [30, 20, 10]);
        // the clipboard got the same picture: its PNG is the file's bytes
        let stored_png = clip.stored.iter().find(|(f, _)| matches!(f, Format::Png)).map(|(_, b)| b.clone());
        assert_eq!(stored_png.as_deref(), Some(&png[..]));
    }

    #[test]
    fn a_frame_whose_bytes_are_not_its_size_makes_no_source() {
        let bad = Frame { width: 10, height: 10, bgra: vec![0; 12] };
        assert!(Source::from_frame(Rect::new(0, 0, 10, 10), bad).is_none());
    }

    #[test]
    fn a_snip_that_failed_before_a_picture_exists_says_so_and_offers_nothing() {
        use crate::shot::plan::{Headline, headline, offers_save};
        let m = Made::failed("BitBlt failed");
        assert_eq!(headline(&m.outcome), Headline::Failed);
        assert!(!offers_save(&m.outcome) && m.file.is_none());
    }

    #[test]
    fn a_region_across_two_monitors_reaches_the_clipboard_in_all_three_formats_and_decodes_to_the_pixels() {
        let (a, b) = (marked(200, 100, 1), marked(120, 300, 2));
        let parts = two_monitors(&a, &b);
        let region = Rect::new(-20, 0, 30, 40);
        let mut clip = Fake::default();
        let made = process(&parts, region, None, &mut clip, &NOW, &out());
        assert_eq!(made.outcome.size, Some((50, 40)));
        assert!(matches!(made.outcome.copied, Ok(Written::All)));
        assert_eq!(made.outcome.saved, None);
        assert_eq!(clip.stored.iter().map(|(f, _)| *f).collect::<Vec<_>>(), [Format::Png, Format::DibV5, Format::Dib]);
        // the PNG on the clipboard is the region: the left 20 columns are the left monitor's, the rest the primary's
        let png = &clip.stored[0].1;
        let img = image::load_from_memory_with_format(png, image::ImageFormat::Png).unwrap().to_rgb8();
        assert_eq!((img.width(), img.height()), (50, 40));
        assert_eq!(img.get_pixel(0, 0).0, [2, 50, 100], "r g b of the left monitor's pixel (100, 50)");
        assert_eq!(img.get_pixel(20, 0).0, [1, 0, 0], "the primary's first column");
        assert_eq!(img.get_pixel(49, 39).0, [1, 39, 29]);
        // the old DIB has the same size in its header, and the kept PNG is the same bytes
        assert_eq!(i32::from_le_bytes(clip.stored[2].1[4..8].try_into().unwrap()), 50);
        assert_eq!(made.file.as_ref().map(|f| f.bytes.as_slice()), Some(png.as_slice()));
    }

    #[test]
    fn with_the_setting_on_the_png_is_written_too_and_with_it_off_nothing_is_written() {
        let (a, b) = (marked(200, 100, 1), marked(120, 300, 2));
        let parts = two_monitors(&a, &b);
        let s = Scratch::new("auto");
        let dir = s.0.join("Screenshots");
        let made = process(&parts, Rect::new(10, 10, 60, 40), Some(&dir), &mut Fake::default(), &NOW, &out());
        let path = made.outcome.saved.clone().unwrap().unwrap();
        assert_eq!(path, dir.join("Screen snip 2026-11-13 030405.png"));
        assert_eq!(std::fs::read(&path).unwrap(), **made.file.as_ref().unwrap().bytes, "the file is the PNG of the clipboard");
        // off: no folder is even made
        let s2 = Scratch::new("off");
        let made = process(&parts, Rect::new(10, 10, 60, 40), None, &mut Fake::default(), &NOW, &out());
        assert_eq!(made.outcome.saved, None);
        assert!(!s2.0.exists());
    }

    #[test]
    fn a_clipboard_that_is_busy_still_leaves_the_file_and_the_kept_png() {
        let (a, b) = (marked(200, 100, 1), marked(120, 300, 2));
        let parts = two_monitors(&a, &b);
        let s = Scratch::new("busy");
        let mut clip = Fake { fail_open: true, ..Default::default() };
        let made = process(&parts, Rect::new(10, 10, 60, 40), Some(&s.0), &mut clip, &NOW, &out());
        assert!(made.outcome.copied.is_err());
        assert!(matches!(made.outcome.saved, Some(Ok(_))));
        assert!(made.file.is_some() && made.outcome.has_png, "Save can still be offered");
        assert!(clip.stored.is_empty());
    }

    #[test]
    fn a_failed_save_is_reported_and_does_not_undo_the_copy() {
        let (a, b) = (marked(200, 100, 1), marked(120, 300, 2));
        let parts = two_monitors(&a, &b);
        let s = Scratch::new("blocked");
        std::fs::create_dir_all(&s.0).unwrap();
        let file = s.0.join("not-a-folder");
        std::fs::write(&file, b"x").unwrap();
        let made = process(&parts, Rect::new(10, 10, 60, 40), Some(&file), &mut Fake::default(), &NOW, &out());
        assert!(matches!(made.outcome.copied, Ok(Written::All)));
        assert!(matches!(made.outcome.saved, Some(Err(_))));
        assert_eq!(std::fs::read(&file).unwrap(), b"x");
    }

    #[test]
    fn a_region_that_cannot_be_cut_touches_neither_the_clipboard_nor_the_disk() {
        let (a, b) = (marked(200, 100, 1), marked(120, 300, 2));
        let parts = two_monitors(&a, &b);
        let s = Scratch::new("nothing");
        let mut clip = Fake::default();
        let made = process(&parts, Rect::new(5, 5, 5, 50), Some(&s.0), &mut clip, &NOW, &out());
        assert_eq!(made.outcome.size, None);
        assert!(made.file.is_none() && clip.stored.is_empty() && !s.0.exists());
        // a part whose bytes are not its size
        let short = [Part { rect: Rect::new(0, 0, 10, 10), width: 10, height: 10, bgra: &[0; 12], light: None }];
        assert_eq!(process(&short, Rect::new(0, 0, 5, 5), None, &mut clip, &NOW, &out()).outcome.size, None);
    }

    #[test]
    fn a_clipboard_that_could_not_be_made_says_why_on_every_step() {
        let mut n = NoClipboard("no window".into());
        assert_eq!(n.open(), Err("no window".into()));
        let f = Frame { width: 1, height: 1, bgra: vec![1, 2, 3, 255] };
        let e = write(&mut n, &Formats::of(&f)).unwrap_err();
        assert!(e.contains("no window"), "{e}");
    }

    #[test]
    fn the_file_is_in_the_chosen_format_while_the_clipboard_keeps_the_png() {
        let (a, b) = (marked(200, 100, 1), marked(120, 300, 2));
        let parts = two_monitors(&a, &b);
        let s = Scratch::new("jpeg");
        let mut clip = Fake::default();
        let jpeg = Output { format: crate::settings::Format::Jpeg, quality: 80, stem: "Screen snip".into(), copy_file: None };
        let made = process(&parts, Rect::new(10, 10, 110, 60), Some(&s.0), &mut clip, &NOW, &jpeg);
        let path = made.outcome.saved.clone().unwrap().unwrap();
        assert_eq!(path, s.0.join("Screen snip 2026-11-13 030405.jpg"));
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(&[0xFF, 0xD8]), "a JPEG file");
        assert_eq!(made.file.as_ref().unwrap().ext, "jpg");
        assert_eq!(*made.file.as_ref().unwrap().bytes, bytes, "Save writes the same bytes");
        assert!(clip.stored[0].1.starts_with(b"\x89PNG"), "the clipboard still gets a PNG first");
        let webp = Output { format: crate::settings::Format::Webp, ..jpeg };
        let made = process(&parts, Rect::new(10, 10, 110, 60), None, &mut Fake::default(), &NOW, &webp);
        assert!(made.file.unwrap().bytes.starts_with(b"RIFF"));
    }

    #[test]
    fn copied_as_a_file_the_clipboard_gets_the_kept_file_in_the_chosen_format_and_no_picture() {
        let (a, b) = (marked(200, 100, 1), marked(120, 300, 2));
        let parts = two_monitors(&a, &b);
        let region = Rect::new(10, 10, 110, 60);
        let s = Scratch::new("copy-file");
        let as_file = Output { format: crate::settings::Format::Jpeg, copy_file: Some(s.0.join("snips")), ..out() };
        // (a folder to save in that is a file: the save fails and does not take the copy with it)
        std::fs::create_dir_all(&s.0).unwrap();
        std::fs::write(s.0.join("no-folder"), b"x").unwrap();
        for save_dir in [None, Some(s.0.join("saves")), Some(s.0.join("no-folder"))] {
            let mut clip = Fake::default();
            let made = process(&parts, region, save_dir.as_deref(), &mut clip, &NOW, &as_file);
            let (_, path) = made.keep().unwrap();
            assert_eq!(made.outcome.copied, Ok(Written::All));
            assert_eq!(clip.stored, [(Format::FileDrop, file_drop(&path))]);
            assert!(path.starts_with(s.0.join("snips")) && path.ends_with("Screen snip 2026-11-13 030405.jpg"), "never the saved file, which may be moved");
            assert_eq!(std::fs::read(&path).unwrap(), *made.file.unwrap().bytes);
            assert_eq!(made.outcome.saved.map(|r| r.is_ok()), save_dir.map(|d| d.ends_with("saves")));
        }
        assert_eq!(std::fs::read_dir(s.0.join("snips")).unwrap().count(), 3, "one copy of each snip");
    }
}

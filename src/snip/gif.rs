//! Short GIF recordings of a region (asked for on 2026-12-23: "short GIFs of a set length"). Longer recordings, sound and video files
//! belong to a separate recording add-on; this is the quick clip to show a bug or a movement.
//!
//! HOW. One thread copies the region from the screen fifteen times a second (`BitBlt` of the screen into a DIB section kept for the
//! whole recording, the pointer drawn in), scales it so its longer side is at most [`MAX_SIDE`], and hands it to a second thread that
//! writes the GIF as the frames come in. Nothing waits for the whole recording in memory: a frame is written and dropped once the next
//! one has come (its delay is the time between the two). When the writer falls behind, the frames it has no room for are skipped and
//! the one before simply stays on longer, so the clip keeps its real speed.
//!
//! WHY SO SMALL. A GIF frame can cover only part of the picture and leave the rest as it was. Each frame is cut to the rectangle that
//! changed since the one before, and inside that rectangle the pixels that did not change are left transparent; a still screen with a
//! moving pointer is then a few hundred bytes a frame instead of the whole picture again. The colours of each frame are chosen for that
//! frame (NeuQuant, from the `gif` crate), so a frame with few colours keeps them exactly.
//!
//! WHY NO `CAPTUREBLT`. The snip's one picture uses it (layered windows); taken fifteen times a second it makes the pointer flicker on
//! some machines, and with the desktop composed (every supported Windows) the screen's device context already holds layered windows.
//! Windows that are kept out of capture (`WDA_EXCLUDEFROMCAPTURE`, the recording's own indicator) stay out of the clip.
//!
//! WITH HDR ON the screen's device context is blown out (`tone.rs`): the part of the region on such a monitor comes from a capture
//! session (`hdr.rs`) that runs as long as the recording. Its highlights are cut off at white and not rolled off as a snip's are: that
//! depends on the brightest pixel, and the whole clip would flicker with it.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Frames a second.
pub const FPS: u32 = 15;
/// The longer side of the clip at most, px: a full-HD region becomes 960 x 540, which reads well and stays a few megabytes.
pub const MAX_SIDE: u32 = 960;
/// The lengths the toolbar offers, seconds.
pub const LENGTHS: [u8; 5] = [3, 5, 10, 15, 30];
/// The shortest and longest length the settings file may hold.
pub const MIN_SECONDS: u8 = 1;
pub const MAX_SECONDS: u8 = 30;
/// NeuQuant's speed: 10 is the quality the `gif` crate calls its default; higher is faster and coarser.
const SPEED: i32 = 10;

/// The length after `now` in the toolbar's list (round: after the last comes the first).
pub fn next_length(now: u8) -> u8 {
    LENGTHS.iter().copied().find(|&l| l > now).unwrap_or(LENGTHS[0])
}

/// The clip's size for a region of `w` x `h`: the same shape, the longer side at most `max`.
pub fn out_size(w: u32, h: u32, max: u32) -> (u32, u32) {
    let (w, h) = (w.max(1), h.max(1));
    let long = w.max(h);
    if long <= max {
        return (w, h);
    }
    let s = max as f64 / long as f64;
    (((w as f64 * s).round() as u32).max(1), ((h as f64 * s).round() as u32).max(1))
}

/// The rectangle (x, y, w, h) of the pixels that differ between two RGBA pictures of `w` x `h`; `None` when they are the same.
pub fn changed(a: &[u8], b: &[u8], w: u32, h: u32) -> Option<(u32, u32, u32, u32)> {
    let row = w as usize * 4;
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
    for y in 0..h as usize {
        let (ra, rb) = (&a[y * row..(y + 1) * row], &b[y * row..(y + 1) * row]);
        if ra == rb {
            continue;
        }
        for x in 0..w as usize {
            if ra[x * 4..x * 4 + 4] != rb[x * 4..x * 4 + 4] {
                x0 = x0.min(x as u32);
                x1 = x1.max(x as u32);
            }
        }
        y0 = y0.min(y as u32);
        y1 = y1.max(y as u32);
    }
    (x0 != u32::MAX).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// `cur`'s pixels inside `r` (RGBA), with the ones equal to `prev` made transparent: they show the frame before.
pub fn delta(prev: &[u8], cur: &[u8], w: u32, r: (u32, u32, u32, u32)) -> Vec<u8> {
    let (rx, ry, rw, rh) = r;
    let mut out = Vec::with_capacity(rw as usize * rh as usize * 4);
    for y in ry..ry + rh {
        for x in rx..rx + rw {
            let i = (y as usize * w as usize + x as usize) * 4;
            let (p, c) = (&prev[i..i + 4], &cur[i..i + 4]);
            if p == c {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
    }
    out
}

/// A GIF frame's delay in hundredths of a second for `d`; at least two (browsers slow anything shorter down to a tenth of a second).
pub fn centis(d: Duration) -> u16 {
    ((d.as_millis() + 5) / 10).clamp(2, u16::MAX as u128) as u16
}

/// A frame waiting for the next one, which decides how long it stays.
struct Pending {
    pixels: Vec<u8>,
    rect: (u32, u32, u32, u32),
    at: Duration,
}

/// Writes the clip frame by frame.
pub struct Writer<W: Write> {
    enc: gif::Encoder<W>,
    w: u32,
    h: u32,
    prev: Option<Vec<u8>>,
    pending: Option<Pending>,
    frames: u32,
}

impl<W: Write> Writer<W> {
    pub fn new(out: W, w: u32, h: u32) -> Result<Writer<W>, String> {
        let (gw, gh) = (u16::try_from(w).map_err(|_| "too wide")?, u16::try_from(h).map_err(|_| "too tall")?);
        let mut enc = gif::Encoder::new(out, gw, gh, &[]).map_err(|e| e.to_string())?;
        enc.set_repeat(gif::Repeat::Infinite).map_err(|e| e.to_string())?;
        Ok(Writer { enc, w, h, prev: None, pending: None, frames: 0 })
    }

    /// The picture at `at` from the start (RGBA, `w` x `h`). A picture the same as the one before only lengthens that one.
    pub fn push(&mut self, rgba: Vec<u8>, at: Duration) -> Result<(), String> {
        let next = match &self.prev {
            None => Pending { pixels: rgba.clone(), rect: (0, 0, self.w, self.h), at },
            Some(prev) => match changed(prev, &rgba, self.w, self.h) {
                None => return Ok(()),
                Some(r) => Pending { pixels: delta(prev, &rgba, self.w, r), rect: r, at },
            },
        };
        if let Some(p) = self.pending.take() {
            self.write(p, at)?;
        }
        self.pending = Some(next);
        self.prev = Some(rgba);
        Ok(())
    }

    /// The clip ends at `end`: the last frame is written. The frames written.
    pub fn finish(mut self, end: Duration) -> Result<u32, String> {
        if let Some(p) = self.pending.take() {
            let end = end.max(p.at + Duration::from_millis(20));
            self.write(p, end)?;
        }
        Ok(self.frames)
    }

    fn write(&mut self, mut p: Pending, until: Duration) -> Result<(), String> {
        let (x, y, w, h) = p.rect;
        let mut f = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut p.pixels, SPEED);
        f.left = x as u16;
        f.top = y as u16;
        f.delay = centis(until.saturating_sub(p.at));
        // (what a frame does not cover stays as the frame before left it)
        f.dispose = gif::DisposalMethod::Keep;
        self.enc.write_frame(&f).map_err(|e| e.to_string())?;
        self.frames += 1;
        Ok(())
    }
}

/// What the recording and the window that shows it share.
#[derive(Default)]
pub struct Progress {
    /// Set by the Stop button: the recording ends at the next frame.
    pub stop: AtomicBool,
    /// Milliseconds recorded so far.
    pub elapsed_ms: AtomicU32,
    /// The picture-taking is over; the last frames are being written.
    pub writing: AtomicBool,
}

/// How a recording went.
pub struct Recorded {
    pub frames: u32,
    pub seconds: f32,
    /// Pictures the writer had no room for (the frame before stayed on longer).
    pub skipped: u32,
}

/// Records `region` (device px of the virtual screen) for `seconds` or until `progress.stop`, into `out`. Blocking: run it on a thread
/// of its own.
#[cfg(windows)]
pub fn record(region: crate::rect::Rect, seconds: u32, progress: Arc<Progress>, out: std::fs::File) -> Result<Recorded, String> {
    use std::sync::mpsc;

    let (rw, rh) = (region.width().max(1) as u32, region.height().max(1) as u32);
    let (ow, oh) = out_size(rw, rh, MAX_SIDE);
    let mut grab = Grabber::new(region)?;
    enum Msg {
        Frame(Vec<u8>, Duration),
        End(Duration),
    }
    // (a few frames of room: past that the writer is behind and a frame is skipped rather than held)
    let (tx, rx) = mpsc::sync_channel::<Msg>(6);
    let writer = std::thread::Builder::new()
        .name("hypersnip-gif-write".into())
        .spawn(move || -> Result<u32, String> {
            let mut w = Writer::new(std::io::BufWriter::new(out), ow, oh)?;
            for m in rx {
                match m {
                    Msg::Frame(px, at) => w.push(px, at)?,
                    Msg::End(at) => return w.finish(at),
                }
            }
            Err("the recording ended without its end".to_string())
        })
        .map_err(|e| e.to_string())?;

    let start = Instant::now();
    let limit = Duration::from_secs(u64::from(seconds));
    let tick = Duration::from_secs(1) / FPS;
    let mut skipped = 0u32;
    let mut n = 0u32;
    let failure = loop {
        let at = start.elapsed();
        if at >= limit || progress.stop.load(Ordering::Relaxed) {
            break None;
        }
        match grab.take() {
            Ok(bgra) => {
                let rgba = to_rgba(bgra, rw, rh, ow, oh);
                match tx.try_send(Msg::Frame(rgba, at)) {
                    Ok(()) => {}
                    Err(mpsc::TrySendError::Full(_)) => skipped += 1,
                    Err(mpsc::TrySendError::Disconnected(_)) => break Some("the GIF writer stopped".to_string()),
                }
            }
            Err(e) => break Some(e),
        }
        progress.elapsed_ms.store(at.as_millis() as u32, Ordering::Relaxed);
        n += 1;
        let next = tick * n;
        if let Some(wait) = next.checked_sub(start.elapsed()) {
            std::thread::sleep(wait);
        }
    };
    let end = start.elapsed().min(limit.max(Duration::from_millis(100)));
    progress.elapsed_ms.store(end.as_millis() as u32, Ordering::Relaxed);
    progress.writing.store(true, Ordering::Relaxed);
    drop(grab);
    let _ = tx.send(Msg::End(end));
    drop(tx);
    let frames = writer.join().map_err(|_| "the GIF writer panicked".to_string())??;
    if let Some(e) = failure {
        return Err(e);
    }
    Ok(Recorded { frames, seconds: end.as_secs_f32(), skipped })
}

/// BGRA pixels of `w` x `h` to RGBA of `ow` x `oh` (opaque).
fn to_rgba(mut px: Vec<u8>, w: u32, h: u32, ow: u32, oh: u32) -> Vec<u8> {
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        p[3] = 255;
    }
    if (ow, oh) == (w, h) {
        return px;
    }
    match image::RgbaImage::from_raw(w, h, px) {
        Some(img) => image::imageops::resize(&img, ow, oh, image::imageops::FilterType::Triangle).into_raw(),
        None => vec![0; ow as usize * oh as usize * 4],
    }
}

/// The part of the region on a monitor with HDR on.
#[cfg(windows)]
struct Light {
    at: crate::rect::Rect,
    session: super::hdr::Session,
    table: super::tone::Table,
    /// The last picture (none comes while nothing changes).
    bgra: Vec<u8>,
}

#[cfg(windows)]
impl Light {
    fn open(m: &super::hdr::HdrMonitor, at: crate::rect::Rect) -> Result<Light, String> {
        let session = super::hdr::Session::open(m, at)?;
        let first = session.still()?;
        let table = super::tone::Table::new(first.white);
        Ok(Light { at, bgra: first.to_bgra(&table), session, table })
    }

    fn refresh(&mut self) -> Result<(), String> {
        if let Some(l) = self.session.take()? {
            self.bgra = l.to_bgra(&self.table);
        }
        Ok(())
    }
}

/// The screen's device context, a memory one and a DIB section the size of the region, kept for the whole recording.
#[cfg(windows)]
struct Grabber {
    region: crate::rect::Rect,
    screen: windows::Win32::Graphics::Gdi::HDC,
    mem: windows::Win32::Graphics::Gdi::HDC,
    dib: windows::Win32::Graphics::Gdi::HBITMAP,
    old: windows::Win32::Graphics::Gdi::HGDIOBJ,
    bits: *mut u8,
    lights: Vec<Light>,
}

#[cfg(windows)]
impl Grabber {
    fn new(region: crate::rect::Rect) -> Result<Grabber, String> {
        use windows::Win32::Graphics::Gdi::*;
        let (w, h) = (region.width(), region.height());
        if w <= 0 || h <= 0 {
            return Err("empty region".to_string());
        }
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err("GetDC".to_string());
            }
            let mem = CreateCompatibleDC(Some(screen));
            if mem.is_invalid() {
                ReleaseDC(None, screen);
                return Err("CreateCompatibleDC".to_string());
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    // (negative: top row first)
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let dib = match CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(d) if !bits.is_null() => d,
                _ => {
                    let _ = DeleteDC(mem);
                    ReleaseDC(None, screen);
                    return Err("CreateDIBSection".to_string());
                }
            };
            let old = SelectObject(mem, dib.into());
            let lights = super::hdr::monitors()
                .iter()
                .filter_map(|m| {
                    let at = m.rect.intersect(&region);
                    if at.is_empty() {
                        return None;
                    }
                    Light::open(m, at).inspect_err(|e| log::warn!("gif: no HDR picture of a monitor, its colours will be blown out: {e}")).ok()
                })
                .collect();
            Ok(Grabber { region, screen, mem, dib, old, bits: bits as *mut u8, lights })
        }
    }

    /// The region now, with the pointer drawn in: BGRA, top row first.
    fn take(&mut self) -> Result<Vec<u8>, String> {
        use windows::Win32::Graphics::Gdi::{BitBlt, GdiFlush, SRCCOPY};
        let (w, h) = (self.region.width(), self.region.height());
        self.lights.retain_mut(|l| l.refresh().inspect_err(|e| log::warn!("gif: the HDR picture of a monitor ended, its colours will be blown out: {e}")).is_ok());
        unsafe {
            if !self.lights.iter().any(|l| l.at == self.region) {
                BitBlt(self.mem, 0, 0, w, h, Some(self.screen), self.region.left, self.region.top, SRCCOPY).map_err(|e| format!("BitBlt: {e}"))?;
            }
            let _ = GdiFlush();
            let len = w as usize * h as usize * 4;
            self.lay_lights(std::slice::from_raw_parts_mut(self.bits, len));
            self.draw_pointer();
            let _ = GdiFlush();
            Ok(std::slice::from_raw_parts(self.bits, len).to_vec())
        }
    }

    /// Lays the HDR monitors' parts into the region's picture.
    fn lay_lights(&self, out: &mut [u8]) {
        let row = self.region.width() as usize * 4;
        for l in &self.lights {
            let (x, y) = ((l.at.left - self.region.left) as usize * 4, (l.at.top - self.region.top) as usize);
            let run = l.at.width() as usize * 4;
            for (from, to) in l.bgra.chunks_exact(run).zip(out.chunks_exact_mut(row).skip(y)) {
                to[x..x + run].copy_from_slice(from);
            }
        }
    }

    /// The pointer as the user sees it (the screen's picture does not have it).
    unsafe fn draw_pointer(&self) {
        use windows::Win32::Graphics::Gdi::DeleteObject;
        use windows::Win32::UI::WindowsAndMessaging::{CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetIconInfo, HICON, ICONINFO};
        let mut ci = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
        if unsafe { GetCursorInfo(&mut ci) }.is_err() || ci.flags.0 & CURSOR_SHOWING.0 == 0 || ci.hCursor.is_invalid() {
            return;
        }
        let icon = HICON(ci.hCursor.0);
        let mut ii = ICONINFO::default();
        if unsafe { GetIconInfo(icon, &mut ii) }.is_err() {
            return;
        }
        let x = ci.ptScreenPos.x - self.region.left - ii.xHotspot as i32;
        let y = ci.ptScreenPos.y - self.region.top - ii.yHotspot as i32;
        unsafe {
            let _ = DrawIconEx(self.mem, x, y, icon, 0, 0, 0, None, DI_NORMAL);
            // (GetIconInfo hands out copies of the pointer's bitmaps)
            if !ii.hbmMask.is_invalid() {
                let _ = DeleteObject(ii.hbmMask.into());
            }
            if !ii.hbmColor.is_invalid() {
                let _ = DeleteObject(ii.hbmColor.into());
            }
        }
    }
}

#[cfg(windows)]
impl Drop for Grabber {
    fn drop(&mut self) {
        use windows::Win32::Graphics::Gdi::{DeleteDC, DeleteObject, ReleaseDC, SelectObject};
        unsafe {
            SelectObject(self.mem, self.old);
            let _ = DeleteObject(self.dib.into());
            let _ = DeleteDC(self.mem);
            ReleaseDC(None, self.screen);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let f = &f;
        (0..h).flat_map(|y| (0..w).flat_map(move |x| f(x, y))).collect()
    }

    #[test]
    fn the_clip_keeps_the_shape_and_its_longer_side_fits() {
        assert_eq!(out_size(1920, 1080, 960), (960, 540));
        assert_eq!(out_size(600, 1200, 960), (480, 960));
        assert_eq!(out_size(400, 300, 960), (400, 300), "a small region is not enlarged");
        assert_eq!(out_size(0, 0, 960), (1, 1));
    }

    #[test]
    fn the_lengths_go_round() {
        assert_eq!(next_length(3), 5);
        assert_eq!(next_length(15), 30);
        assert_eq!(next_length(30), 3);
        assert_eq!(next_length(7), 10, "a length from the file that is not in the list goes to the next one");
    }

    #[test]
    fn only_the_changed_rectangle_is_found() {
        let a = pic(10, 8, |_, _| [1, 2, 3, 255]);
        let b = pic(10, 8, |x, y| if (3..6).contains(&x) && (2..4).contains(&y) { [9, 9, 9, 255] } else { [1, 2, 3, 255] });
        assert_eq!(changed(&a, &a, 10, 8), None);
        assert_eq!(changed(&a, &b, 10, 8), Some((3, 2, 3, 2)));
    }

    #[test]
    fn unchanged_pixels_inside_the_rectangle_are_transparent() {
        let a = pic(4, 1, |_, _| [1, 1, 1, 255]);
        let b = pic(4, 1, |x, _| if x == 1 || x == 3 { [7, 7, 7, 255] } else { [1, 1, 1, 255] });
        let d = delta(&a, &b, 4, (1, 0, 3, 1));
        assert_eq!(d, vec![7, 7, 7, 255, 0, 0, 0, 0, 7, 7, 7, 255]);
    }

    #[test]
    fn a_delay_is_in_hundredths_and_never_below_two() {
        assert_eq!(centis(Duration::from_millis(67)), 7);
        assert_eq!(centis(Duration::from_millis(5)), 2);
        assert_eq!(centis(Duration::from_secs(1)), 100);
    }

    #[test]
    fn a_still_picture_is_one_frame_that_lasts_the_whole_clip() {
        let mut out = Vec::new();
        let mut w = Writer::new(&mut out, 8, 6).unwrap();
        let still = pic(8, 6, |x, y| [(x * 30) as u8, (y * 40) as u8, 0, 255]);
        for i in 0..10 {
            w.push(still.clone(), Duration::from_millis(i * 66)).unwrap();
        }
        assert_eq!(w.finish(Duration::from_secs(1)).unwrap(), 1);
        let mut d = gif::DecodeOptions::new().read_info(&out[..]).unwrap();
        let f = d.read_next_frame().unwrap().unwrap();
        assert_eq!((f.width, f.height, f.delay), (8, 6, 100));
        assert!(d.read_next_frame().unwrap().is_none());
    }

    #[test]
    fn a_moving_dot_writes_only_where_it_moved_and_the_timing_adds_up() {
        let mut out = Vec::new();
        let mut w = Writer::new(&mut out, 20, 10).unwrap();
        for i in 0..5u32 {
            let p = pic(20, 10, move |x, y| if x == i * 3 && y == 4 { [255, 0, 0, 255] } else { [20, 20, 20, 255] });
            w.push(p, Duration::from_millis(u64::from(i) * 100)).unwrap();
        }
        assert_eq!(w.finish(Duration::from_millis(500)).unwrap(), 5);
        let mut d = gif::DecodeOptions::new().read_info(&out[..]).unwrap();
        let mut total = 0u32;
        let mut sizes = Vec::new();
        while let Some(f) = d.read_next_frame().unwrap() {
            total += u32::from(f.delay);
            sizes.push((f.left, f.top, f.width, f.height, f.dispose));
        }
        assert_eq!(total, 50, "the delays add up to the clip's length");
        assert_eq!(sizes[0], (0, 0, 20, 10, gif::DisposalMethod::Keep), "the first frame is the whole picture");
        assert_eq!(sizes[1], (0, 4, 4, 1, gif::DisposalMethod::Keep), "then only the old and the new place of the dot");
    }
}

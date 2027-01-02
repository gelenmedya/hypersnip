//! The buffer: the last [`KEEP`] pictures saved from a snip, to be laid on a later one. A folder of PNG files named by the time they
//! were saved, `<milliseconds>.png`, under the LOCAL app data: screenshots should not leave the computer, and `%APPDATA%` may roam.
//! The folder is the only truth: there is no index to get out of step. A file that is not one of ours, or that cannot be read as a
//! picture, is neither shown, counted nor removed.
//!
//! Everything here touches the disk and is called from a thread of its own.

use std::io::{Error, Result};
use std::path::{Path, PathBuf};

use super::frame::Frame;

pub const KEEP: usize = 10;

/// A saved picture as the panel shows it.
pub struct Entry {
    pub id: u64,
    /// The saved picture's size, and it scaled to fit the box asked for (never enlarged).
    pub size: (u32, u32),
    pub thumb: Frame,
}

/// `HYPERSNIP_CONFIG_DIR` takes the buffer along, so that a test run keeps to its own folder.
pub fn dir() -> Option<PathBuf> {
    dir_from(std::env::var_os("HYPERSNIP_CONFIG_DIR"), std::env::var_os("LOCALAPPDATA"))
}

fn dir_from(config: Option<std::ffi::OsString>, local: Option<std::ffi::OsString>) -> Option<PathBuf> {
    match config.filter(|d| !d.is_empty()) {
        Some(d) => Some(PathBuf::from(d).join("buffer")),
        None => local.filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("hypersnip").join("buffer")),
    }
}

fn file(dir: &Path, id: u64) -> PathBuf {
    dir.join(format!("{id}.png"))
}

/// The ids of the files named as ours, newest first.
fn named(dir: &Path) -> Result<Vec<u64>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut ids: Vec<u64> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let digits = name.to_str()?.strip_suffix(".png")?;
            // (only a name that we would write: `007.png` is somebody else's)
            digits.parse::<u64>().ok().filter(|id| id.to_string() == digits)
        })
        .collect();
    ids.sort_unstable_by(|a, b| b.cmp(a));
    Ok(ids)
}

/// Saves `f` as the newest picture and removes the oldest beyond [`KEEP`]. Returns its id.
pub fn save(dir: &Path, f: &Frame) -> Result<u64> {
    save_at(dir, f, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64))
}

fn save_at(dir: &Path, f: &Frame, now: u64) -> Result<u64> {
    let bytes = super::encode::png(f);
    if bytes.is_empty() {
        return Err(Error::other("the picture could not be encoded"));
    }
    std::fs::create_dir_all(dir)?;
    // (after the newest that is there, also when two come in the same millisecond or the clock was set back)
    let id = named(dir)?.first().map_or(now, |newest| now.max(newest.saturating_add(1)));
    // (whole or not at all: a half written file would count as damaged for good)
    let part = dir.join(format!("{id}.tmp"));
    let written = std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, file(dir, id)));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    prune(dir);
    Ok(id)
}

fn prune(dir: &Path) {
    let Ok(ids) = named(dir) else { return };
    if ids.len() <= KEEP {
        return;
    }
    for id in ids.into_iter().filter(|id| read(dir, *id).is_ok()).skip(KEEP) {
        if let Err(e) = std::fs::remove_file(file(dir, id)) {
            log::warn!("snip: an old picture of the buffer could not be removed: {e}");
        }
    }
}

/// The picture `id`, B G R A and opaque.
pub fn read(dir: &Path, id: u64) -> Result<Frame> {
    let bytes = std::fs::read(file(dir, id))?;
    let picture = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).map_err(Error::other)?.into_rgba8();
    let (width, height) = picture.dimensions();
    let mut bgra = picture.into_raw();
    for p in bgra.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        p[3] = 255;
    }
    Ok(Frame { width, height, bgra })
}

/// The pictures that can be read, newest first, at most [`KEEP`], each with a thumbnail that fits `fit`.
pub fn list(dir: &Path, fit: (u32, u32)) -> Result<Vec<Entry>> {
    let entry = |id: u64| {
        let f = read(dir, id).ok()?;
        let size = (f.width, f.height);
        let scale = (fit.0 as f32 / size.0 as f32).min(fit.1 as f32 / size.1 as f32).min(1.0);
        let (w, h) = (((size.0 as f32 * scale).round() as u32).max(1), ((size.1 as f32 * scale).round() as u32).max(1));
        let full = image::RgbaImage::from_raw(size.0, size.1, f.bgra)?;
        let small = image::imageops::resize(&full, w, h, image::imageops::FilterType::Triangle);
        Some(Entry { id, size, thumb: Frame { width: w, height: h, bgra: small.into_raw() } })
    };
    Ok(named(dir)?.into_iter().filter_map(entry).take(KEEP).collect())
}

pub fn remove(dir: &Path, id: u64) -> Result<()> {
    std::fs::remove_file(file(dir, id))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty folder of the test's own.
    fn folder(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hypersnip-buffer-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn picture(tag: u8) -> Frame {
        Frame::filled(8, 6, [tag, 2, 3, 0])
    }

    #[test]
    fn a_saved_picture_is_there_again_opaque_with_a_thumbnail_no_larger_than_it() {
        let dir = folder("persist");
        let id = save(&dir, &picture(9)).unwrap();
        assert_eq!(read(&dir, id).unwrap().pixel(7, 5), [9, 2, 3, 255]);
        let all = list(&dir, (188, 128)).unwrap();
        assert_eq!((all.len(), all[0].id, all[0].size, all[0].thumb.width), (1, id, (8, 6), 8));
        assert_eq!(list(&dir, (4, 4)).unwrap()[0].thumb.height, 3);
        remove(&dir, id).unwrap();
        assert!(list(&dir, (4, 4)).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_eleventh_takes_the_oldest_away_and_the_clock_may_stand_or_go_back() {
        let dir = folder("keep");
        let ids: Vec<u64> = (0..11).map(|i| save_at(&dir, &picture(i), if i < 5 { 1000 } else { 900 }).unwrap()).collect();
        assert!(ids.windows(2).all(|w| w[1] == w[0] + 1), "{ids:?}");
        let there: Vec<u64> = list(&dir, (8, 8)).unwrap().iter().map(|e| e.id).collect();
        assert_eq!(there, ids[1..].iter().rev().copied().collect::<Vec<_>>());
        assert!(!file(&dir, ids[0]).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn foreign_and_damaged_files_are_skipped_and_left_alone() {
        let dir = folder("foreign");
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["notes.txt", "holiday.png", "007.png", "5.png"] {
            std::fs::write(dir.join(name), b"not a picture").unwrap();
        }
        for i in 0..11 {
            save_at(&dir, &picture(i), 1000).unwrap();
        }
        assert_eq!(list(&dir, (8, 8)).unwrap().len(), KEEP);
        for name in ["notes.txt", "holiday.png", "007.png", "5.png"] {
            assert!(dir.join(name).is_file(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_that_cannot_be_used_is_an_error() {
        let dir = folder("failing");
        // (a file where the folder should be)
        std::fs::write(&dir, b"x").unwrap();
        assert!(save(&dir, &picture(0)).is_err());
        assert!(list(&dir.join("buffer"), (8, 8)).map_or(true, |v| v.is_empty()));
        let _ = std::fs::remove_file(&dir);
    }

    #[test]
    fn the_folder_follows_the_test_override_and_else_stays_on_this_computer() {
        assert_eq!(dir_from(Some("t".into()), Some("l".into())), Some(PathBuf::from("t").join("buffer")));
        assert_eq!(dir_from(Some("".into()), Some("l".into())), Some(PathBuf::from("l").join("hypersnip").join("buffer")));
        assert_eq!(dir_from(None, None), None);
    }
}

//! The Windows half of the snip: the geometry and the choices of the overlay as pure code, the capture, the picture formats, the
//! clipboard and the file; the windows themselves are `shot/`'s. Taken from rustyfiles' built-in snip (`rf-win/src/snip/`, MIT, the
//! same author), adapted: no dependency on rustyfiles' crates, the file formats of the setting, three keys instead of Escape alone.
//!
//! | file | what | tested how |
//! |---|---|---|
//! | `geom.rs` | the region a drag makes, across monitors of different scales and negative origins; the monitor and the window under a point | pure |
//! | `model.rs` | the three modes, the drag, what is shown undimmed, what a click, a release or a key takes | pure |
//! | `frame.rs` | the captured monitors in memory and the cut of a region across them | pure |
//! | `encode.rs` | `CF_DIB`, `CF_DIBV5`, PNG, JPEG and WebP bytes from a frame | pure, decoded again |
//! | `save.rs` | `<Screen snip> YYYY-MM-DD HHmmss.<ext>` in the chosen folder, never overwriting | a folder of the test's own |
//! | `clip.rs` | the order of clipboard calls over a small trait | a fake that records; the real clipboard is never touched by a test |
//! | `capture.rs` | `BitBlt` of every monitor (and the window list), why GDI | the pure window filter; the capture itself by a run |
//! | `hdr.rs` | the monitors with HDR on, their white level and their picture in half floats (a capture session) | by a run |
//! | `tone.rs` | those half floats as the sRGB bytes of a snip | pure |
//! | `keys.rs` | Escape, Tab and F, and while annotating the tool, text and edit keys, taken away from the program under the overlay (a hook for those keys, only while the overlay is up) | the pure state machine and the decision |
//! | `kept.rs` | the copies a Windows notification opens again, and the `hypersnip:snip/<id>` address it opens | a folder of the test's own; the address parser |
//! | `buffer.rs` | the last ten pictures saved from a snip, to insert into a later one | a folder of the test's own |
//! | `copy.rs` | `--copy <address>`: a kept snip or a GIF on the clipboard again, without a window (HyperIsland's Copy button) | the address parser |
//! | `gif.rs` | the short GIF recording of a region: the frames taken fifteen times a second and written as only what changed | the pure parts (size, changed rectangle, delays) and a clip decoded again; the screen by a run |
//! | `place.rs` | turns a toolkit window into a topmost cover of one monitor and holds its rectangle | the pure guard; the placing by a run |
//!
//! WHAT RUNS WHEN. Nothing exists until a snip is asked for: no thread, no hook of its own, no window, no memory. A snip costs one
//! screenshot of every monitor in memory (width x height x 4 bytes each, about 33 MB for a 4K monitor) from the key to the end of the
//! overlay, and nothing after it.

pub mod buffer;
pub mod capture;
pub mod clip;
pub mod copy;
pub mod encode;
pub mod frame;
pub mod geom;
pub mod gif;
pub mod hdr;
pub mod keys;
pub mod kept;
pub mod model;
pub mod pattern;
pub mod place;
pub mod save;
pub mod tone;

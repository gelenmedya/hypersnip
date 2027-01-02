//! Annotating a snip in place: the model of the drawings (pure), what the pointer and the keys do to it (pure), and the export that
//! draws them onto the captured pixels. The overlay's drawing of the same items and the tool bar are `shot/annotate.rs` and
//! `shot/annot_bar.rs`.
//!
//! | file | what | tested how |
//! |---|---|---|
//! | `model.rs` | items with ids and z-order, the snip's rectangle, selection, hit-testing, grips, undo and redo, the typing of text | pure |
//! | `line.rs` | the course, the ends and the dashes of lines and arrows, and what they are bent by | pure |
//! | `boxed.rs` | a rectangle's looks: its outline, border dashes, patterns and turning | pure |
//! | `gesture.rs` | press / move / release by tool: draw, pick, move, resize, crop, number, type, pick a colour | pure, through the model |
//! | `input.rs` | a key (virtual-key code, Ctrl, Shift, typed characters) to a command | pure |
//! | `edit.rs` | the text being typed: caret, selection, deletion, its own undo and redo | pure |
//! | `markup.rs` | which bytes of a text are shown, in which style, and what each line is | pure |
//! | `text_layout.rs` | styled lines and a width to placed rows and runs, caret, points, selection | pure, with fixed widths |
//! | `censor.rs` | pixelate, blur, solid over a rectangle of BGRA bytes | pure |
//! | `recolour.rs` | which pixels a background fill changes, soft edges included | pure |
//! | `raster.rs` | the export: censors on the captured pixels, then tiny-skia for the shapes and a GDI mask for the text | pixels checked |
//! | `gdi_text.rs` | the text's coverage mask and width from Windows' GDI | the mask's ink |
//!
//! HOW THE KEYS REACH IT. The overlay never takes the foreground (`shot/mod.rs`), so there is no focused window to send a key to. While
//! a snip is being annotated the low-level keyboard hook that already took Escape, Tab and F (`snip::keys`) takes more: the keys that
//! mean something here (tool letters, Enter, Delete, Backspace, Escape, Ctrl+Z / Y / C / S / X / V / 0 / Plus / Minus) and, while a text is being typed, every
//! plain key, each reported with the characters it makes in the keyboard layout of the program the user was in (`ToUnicodeEx`, without
//! changing the layout's dead-key state). The decision and the reasons are in `snip/keys.rs`.
//!
//! The other way (letting the overlay take the activation once the user starts annotating, and give it back on close) was not taken:
//! an activated overlay changes the foreground window, which the program the user was in may answer by closing a menu, a pop-up, a
//! search box or the full-screen video the snip was taken of, and giving the activation back reliably is the very thing the "never
//! take the foreground" rule exists to avoid. The cost of the hook way is that input methods (Chinese or Japanese
//! input) do not work in the text tool, which the README says; dead keys are put together by the hook itself (`snip::keys`).

// (byte buffers walked a pixel at a time: `chunks_exact(4)` reads as what it is; the same walk in `snip/encode.rs` uses `as_chunks`)
#![allow(clippy::chunks_exact_to_as_chunks)]

pub mod boxed;
pub mod censor;
pub mod edit;
pub mod gdi_text;
pub mod gesture;
pub mod input;
pub mod line;
pub mod markup;
pub mod model;
pub mod raster;
pub mod recolour;
pub mod shapes;
pub mod text_layout;

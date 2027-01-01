//! Everything that talks to Windows and is not the snip itself: the monitors, the Pictures folder, the global hotkey,
//! "start with Windows", the single-instance pipe, rustyfiles' HyperIsland door.

pub mod activator;
pub mod autostart;
pub mod dialog;
pub mod island;
pub mod known;
pub mod monitors;
pub mod ocr;
pub mod pdf;
pub mod pointer;
pub mod registry;
pub mod single;
pub mod sound;
pub mod toast;
pub mod hotkey_host;

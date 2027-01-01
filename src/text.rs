//! Every string the interface shows, in one place. Each goes through `t!` (see `i18n.rs`); the keys are English and are listed in
//! `i18n_en.rs` and `locales/_source.json` (a test checks the three agree).

use crate::annot::model::{CensorMode, Tool};
use crate::i18n::{fill, t};

// The toolbar
pub fn mode_region() -> &'static str {
    t!("Region")
}
pub fn mode_region_tip() -> &'static str {
    t!("Drag a region, or click a window. Tab turns snapping to windows off")
}
pub fn mode_window() -> &'static str {
    t!("Window")
}
pub fn mode_window_tip() -> &'static str {
    t!("Click a window")
}
pub fn mode_screen() -> &'static str {
    t!("Screen")
}
pub fn mode_screen_tip() -> &'static str {
    t!("Click a screen. F takes the screen under the pointer")
}
pub fn close() -> &'static str {
    t!("Close")
}

// The notice
pub fn copied() -> &'static str {
    t!("Copied to the clipboard")
}
pub fn copied_and_saved() -> &'static str {
    t!("Copied to the clipboard and saved")
}
pub fn saved() -> &'static str {
    t!("Saved")
}
pub fn not_copied() -> &'static str {
    t!("Not copied to the clipboard")
}
pub fn not_taken() -> &'static str {
    t!("The snip could not be taken")
}
/// The Windows notification's last line: a click opens the snip again (`snip::kept`).
pub fn click_to_edit() -> &'static str {
    t!("Click to draw on it or save it")
}
/// A click on an old Windows notification whose snip is no longer kept.
pub fn no_longer_kept() -> &'static str {
    t!("That snip is no longer kept")
}
pub fn saving() -> &'static str {
    t!("Saving…")
}
pub fn save_failed() -> &'static str {
    t!("Could not save the file")
}
pub fn save() -> &'static str {
    t!("Save")
}
/// The start of a saved snip's name, in the interface's language.
pub fn snip_name() -> &'static str {
    t!("Screen snip")
}

pub fn snip_loupe() -> &'static str {
    t!("Magnifying glass while choosing a region")
}
pub fn snip_loupe_hint() -> &'static str {
    t!("Shows the pixels around the pointer, large, to put the corners exactly. The arrow keys move the pointer by a pixel either way.")
}

// The settings window
pub fn settings_title() -> &'static str {
    t!("hypersnip settings")
}
pub fn save_folder() -> &'static str {
    t!("Save folder")
}
pub fn sub_folders() -> &'static str {
    t!("Sort into sub folders")
}
pub fn sub_folders_hint() -> &'static str {
    t!("Saved snips and GIFs go into a folder inside the save folder, named by a pattern")
}
pub fn sub_folder_pattern() -> &'static str {
    t!("Sub folder pattern")
}
pub fn insert() -> &'static str {
    t!("Insert")
}
pub fn date_and_time() -> &'static str {
    t!("Date and time")
}
pub fn incremental() -> &'static str {
    t!("Incremental")
}
pub fn random() -> &'static str {
    t!("Random")
}
pub fn computer() -> &'static str {
    t!("Computer")
}
/// What a part of the sub folder pattern stands for, in the insert menu.
pub fn pattern_part(token: &str) -> &'static str {
    match token {
        "%y" => t!("Year"),
        "%yy" => t!("Year (2 digits)"),
        "%mo" => t!("Month"),
        "%mon" => t!("Month name (local language)"),
        "%mon2" => t!("Month name (English)"),
        "%w" => t!("Day name (local language)"),
        "%w2" => t!("Day name (English)"),
        "%wy" => t!("Week of year"),
        "%d" => t!("Day"),
        "%h" => t!("Hour"),
        "%mi" => t!("Minute"),
        "%s" => t!("Second"),
        "%pm" => t!("AM or PM"),
        "%i" => t!("Running number (%i{4} gives 0042)"),
        "%ia" => t!("Running number with letters"),
        "%ix" => t!("Running number, hexadecimal"),
        "%rn" => t!("Random digit (%rn{4} gives four)"),
        "%ra" => t!("Random letter or digit"),
        "%rx" => t!("Random hexadecimal digit"),
        "%guid" => t!("Random identifier (GUID)"),
        "%cn" => t!("Computer name"),
        "%un" => t!("User name"),
        _ => "",
    }
}
pub fn example_folder(folder: &str) -> String {
    fill(t!("Example: {folder}"), &[("folder", folder)])
}
pub fn save_folder_hint() -> &'static str {
    t!("Empty: the Screenshots folder in Pictures")
}
pub fn autosave() -> &'static str {
    t!("Save every snip automatically")
}
pub fn autosave_hint() -> &'static str {
    t!("Off: a snip is only copied to the clipboard, and its notice offers Save")
}
pub fn sound() -> &'static str {
    t!("Play a sound when a snip is done")
}
pub fn sound_hint() -> &'static str {
    t!("A short chime once a snip is copied or a GIF is saved; silent under Windows' No Sounds scheme")
}
pub fn instant() -> &'static str {
    t!("Copy as soon as a region is drawn")
}
pub fn instant_hint() -> &'static str {
    t!("Skips the drawing tools: the snip goes straight to the clipboard")
}
pub fn tools_on() -> &'static str {
    t!("Drawing tools after a region: on")
}
pub fn tools_off() -> &'static str {
    t!("Drawing tools after a region: off. A region is copied as soon as it is drawn")
}
pub fn open_settings() -> &'static str {
    t!("Settings")
}
pub fn after_snip() -> &'static str {
    t!("After a snip")
}
pub fn after_snip_hint() -> &'static str {
    t!("A snip that goes wrong always says so")
}
pub fn after_snip_windows_hint() -> &'static str {
    t!("A Windows notification has no Save button. A snip that goes wrong always says so")
}
pub fn after_snip_label(a: crate::settings::AfterSnip) -> &'static str {
    match a {
        crate::settings::AfterSnip::Notice => t!("Show the notice"),
        crate::settings::AfterSnip::Windows => t!("Windows notification"),
        crate::settings::AfterSnip::Nothing => t!("Nothing"),
    }
}
pub fn picture_format() -> &'static str {
    t!("Picture format")
}
pub fn jpeg_quality() -> &'static str {
    t!("JPEG quality")
}
pub fn webp_note() -> &'static str {
    t!("WebP is saved without loss, so the quality does not apply to it")
}
pub fn copy_file() -> &'static str {
    t!("Copy snips as files")
}
pub fn copy_file_hint() -> &'static str {
    t!("In the picture format above. Off: copied as a full-size picture. Some programs, like Paint, can't paste a file")
}
pub fn hotkey() -> &'static str {
    t!("Hotkey")
}
pub fn hotkey_none() -> &'static str {
    t!("None")
}
pub fn hotkey_prompt() -> &'static str {
    t!("Press the keys…")
}
pub fn hotkey_hint() -> &'static str {
    t!("A global shortcut for a snip. hypersnip then keeps running without a window to hold it, and can start with Windows. With none it ends when this window closes. While rustyfiles runs in place of Explorer, Win+Shift+S starts a snip too")
}
pub fn hotkey_taken() -> &'static str {
    t!("Another program has this shortcut")
}
/// The button beside the waiting shortcut field: Print Screen never reaches the field as a key press (Windows hands programs only
/// its release, and the toolkit has no name for the key). The field polls the key itself; the button picks it too.
pub fn print_screen() -> &'static str {
    t!("Print Screen")
}
pub fn hotkey_print_screen_hint() -> &'static str {
    t!("Windows also uses Print Screen for its own screen capture. Turn off “Use the Print screen key to open screen capture” in Windows Settings > Accessibility > Keyboard so the key comes to hypersnip")
}
pub fn windows_setting() -> &'static str {
    t!("Open Windows setting")
}
pub fn clear() -> &'static str {
    t!("Clear")
}
pub fn autostart() -> &'static str {
    t!("Start with Windows")
}
pub fn autostart_hint() -> &'static str {
    t!("Starts hypersnip hidden when you sign in, to hold the hotkey. Off by default")
}
pub fn snip_after() -> &'static str {
    t!("Snip after a delay")
}
pub fn snip_after_hint() -> &'static str {
    t!("This window steps aside, then a snip starts after the wait: arrange the screen first, menus included")
}
pub fn seconds(n: u32) -> String {
    fill(t!("{n} seconds"), &[("n", &n.to_string())])
}

// HyperIsland's buttons on hypersnip's notice
pub fn island_copy() -> &'static str {
    t!("Copy")
}
pub fn island_show() -> &'static str {
    t!("Show in folder")
}

// The GIF recording
pub fn gif_on() -> &'static str {
    t!("Record a GIF of the region chosen next: on")
}
pub fn gif_off() -> &'static str {
    t!("Record a GIF of the region chosen next: off")
}
pub fn gif_length_tip() -> &'static str {
    t!("How long the GIF records. Click for the next length; Stop ends it sooner")
}
pub fn gif_recording() -> &'static str {
    t!("Recording a GIF")
}
pub fn gif_writing() -> &'static str {
    t!("Writing the GIF")
}
pub fn gif_copied_and_saved() -> &'static str {
    t!("GIF copied and saved")
}
pub fn gif_saved() -> &'static str {
    t!("GIF saved")
}
pub fn gif_failed() -> &'static str {
    t!("The GIF could not be made")
}
pub fn gif_stop() -> &'static str {
    t!("Stop")
}
pub fn gif_show() -> &'static str {
    t!("Show")
}
pub fn recording_name() -> &'static str {
    t!("Screen recording")
}
pub fn gif_length() -> &'static str {
    t!("GIF length")
}
pub fn gif_length_hint() -> &'static str {
    t!("The toolbar's GIF button records the chosen region this long. Stop ends it sooner")
}
pub fn seconds_short(n: u8) -> String {
    fill(t!("{n} s"), &[("n", &n.to_string())])
}

// The annotation bar
pub fn tool_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Select => t!("Select"),
        Tool::Area => t!("Cut out an area"),
        Tool::Arrow => t!("Arrow"),
        Tool::Line => t!("Line"),
        Tool::Rect => t!("Rectangle"),
        Tool::Ellipse => t!("Ellipse"),
        Tool::Text => t!("Text"),
        Tool::Pencil => t!("Pencil"),
        Tool::Marker => t!("Marker"),
        Tool::Number => t!("Numbered marker"),
        Tool::Censor => t!("Censor"),
        Tool::Eraser => t!("Eraser"),
        Tool::Fill => t!("Fill"),
        Tool::Lens => t!("Magnifying glass"),
        Tool::Spotlight => t!("Spotlight"),
        Tool::Crop => t!("Crop"),
        Tool::Picker => t!("Pick a colour"),
    }
}
pub fn cut_tip() -> &'static str {
    t!("Cut the area (Ctrl+X)")
}
pub fn copy_piece_tip() -> &'static str {
    t!("Copy the area (Ctrl+C)")
}
pub fn paste_tip() -> &'static str {
    t!("Paste (Ctrl+V)")
}
/// "Arrow (A)": the tool's name and the key that picks it.
pub fn tool_tip(tool: Tool) -> String {
    format!("{} ({})", tool_name(tool), tool.letter())
}
pub fn censor_name(mode: CensorMode) -> &'static str {
    match mode {
        CensorMode::Pixelate => t!("Pixelate"),
        CensorMode::Blur => t!("Blur"),
        CensorMode::Solid => t!("Solid block"),
    }
}
pub fn background_tip() -> &'static str {
    t!("Filled background")
}
pub fn number_connect_tip() -> &'static str {
    t!("Connect steps")
}
pub fn size_name(ix: usize) -> &'static str {
    match ix {
        0 => t!("Thin"),
        1 => t!("Medium"),
        _ => t!("Thick"),
    }
}
pub fn accent_colour() -> &'static str {
    t!("Accent colour")
}
pub fn picked_colour() -> &'static str {
    t!("Picked colour")
}
pub fn undo() -> &'static str {
    t!("Undo (Ctrl+Z)")
}
pub fn redo() -> &'static str {
    t!("Redo (Ctrl+Shift+Z)")
}
pub fn copy() -> &'static str {
    t!("Copy (Ctrl+C)")
}
pub fn save_tip() -> &'static str {
    t!("Copy and save (Ctrl+S)")
}
pub fn save_as_tip() -> &'static str {
    t!("Save to another folder…")
}
pub fn pin() -> &'static str {
    t!("Pin to the screen")
}
pub fn ocr_tip() -> &'static str {
    t!("Recognize text (OCR)")
}
pub fn close_tip() -> &'static str {
    t!("Close (Esc)")
}

// The OCR preview window
pub fn ocr_title() -> &'static str {
    t!("Recognized text")
}
pub fn ocr_running() -> &'static str {
    t!("Recognizing text…")
}
pub fn ocr_empty() -> &'static str {
    t!("No text found")
}
pub fn ocr_system_lang() -> &'static str {
    t!("System")
}
pub fn ocr_copy() -> &'static str {
    t!("Copy text")
}
pub fn ocr_copied() -> &'static str {
    t!("Text copied to clipboard")
}
pub fn ocr_save_txt() -> &'static str {
    t!("Save .txt…")
}
pub fn ocr_save_pdf() -> &'static str {
    t!("Save PDF…")
}
pub fn auto_ocr() -> &'static str {
    t!("Run OCR automatically after each snip")
}
pub fn auto_ocr_hint() -> &'static str {
    t!("Opens the recognized text window after copying the snip. Off by default")
}
pub fn pin_borderless() -> &'static str {
    t!("No line around a pinned picture")
}
pub fn pin_borderless_hint() -> &'static str {
    t!("Off: a pinned picture has a thin white line around it, so it stands out on a background of its own colour")
}
pub fn markdown() -> &'static str {
    t!("Markdown in texts")
}
pub fn markdown_hint() -> &'static str {
    t!("**bold** (Ctrl+B), *italic* (Ctrl+I), ~~struck~~ (Ctrl+Shift+X), `code` (Ctrl+E), # headers and - bullets")
}
pub fn style_tip(button: crate::annot::markup::Button) -> &'static str {
    use crate::annot::markup::{Button, LineKind, Mark};
    match button {
        Button::Mark(Mark::Bold) => t!("Bold (Ctrl+B)"),
        Button::Mark(Mark::Italic) => t!("Italic (Ctrl+I)"),
        Button::Mark(Mark::Strike) => t!("Strikethrough (Ctrl+Shift+X)"),
        Button::Mark(Mark::Code) => t!("Code (Ctrl+E)"),
        Button::Block(LineKind::Header(1)) => t!("Large header"),
        Button::Block(LineKind::Header(2)) => t!("Medium header"),
        Button::Block(LineKind::Header(_)) => t!("Small header"),
        Button::Block(_) => t!("Bullet list"),
    }
}
pub fn ocr_saved() -> &'static str {
    t!("Saved")
}
pub fn ocr_no_languages() -> &'static str {
    t!("No Windows OCR language packs are installed")
}

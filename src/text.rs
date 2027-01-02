//! Every string the interface shows, in one place. Each goes through `t!` (see `i18n.rs`); the keys are English and are listed in
//! `i18n_en.rs` and `locales/_source.json` (a test checks the three agree).

use crate::annot::boxed::{BoxChoice, Pattern, TextSize};
use crate::annot::shapes::Heading;
use crate::annot::text_layout::{Align, TextFont};
use crate::annot::line::{Choice, Dash, End, Route, LabelChoice, Place, Side};
use crate::annot::model::Layer;
use crate::annot::model::{CensorMode, Tool};
use crate::i18n::{fill, t};
use crate::settings::{NameError, Project};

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

// Projects, in the toolbar and in the settings window
pub fn no_project() -> &'static str {
    t!("No project")
}
pub fn project_tip(project: Option<&Project>) -> String {
    match project {
        Some(p) => fill(t!("Project: {project}"), &[("project", &p.name)]),
        None => t!("Project: none, saved files go to the normal save folder").to_string(),
    }
}
/// A missing folder in the list of projects.
pub fn missing(folder: &str) -> String {
    fill(t!("Missing: {folder}"), &[("folder", folder)])
}
pub fn projects() -> &'static str {
    t!("Projects")
}
pub fn projects_hint() -> &'static str {
    t!("Saved snips and GIFs go into the folder of the project chosen in the toolbar. A project does not turn on saving")
}
pub fn new_project() -> &'static str {
    t!("Name of a new project")
}
pub fn add_project() -> &'static str {
    t!("Choose folder and add")
}
pub fn choose_folder() -> &'static str {
    t!("Choose another folder")
}
pub fn remove_project() -> &'static str {
    t!("Remove the project; its files stay")
}
pub fn project_name_error(e: NameError, name: &str) -> String {
    match e {
        NameError::Empty => t!("Enter a name for the project").to_string(),
        NameError::Taken => fill(t!("“{project}” is already used"), &[("project", name.trim())]),
    }
}
pub fn project_added(name: &str) -> String {
    fill(t!("“{project}” is added. Choose it in the toolbar to use it"), &[("project", name)])
}
pub fn project_removed(name: &str) -> String {
    fill(t!("“{project}” is removed. Its folder and files are untouched"), &[("project", name)])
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
pub fn not_saved_missing(project: &Project) -> String {
    fill(t!("Not saved, folder missing: {project} ({folder})"), &[("folder", &project.folder), ("project", &project.name)])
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
pub fn open_after_save() -> &'static str {
    t!("Open the folder after saving")
}
pub fn open_after_save_hint() -> &'static str {
    t!("Shows the saved file in its folder, also for GIFs and for every snip that is saved automatically")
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
pub fn gif_only_copied() -> &'static str {
    t!("GIF copied, but not saved")
}
/// Neither saved nor copied: the temporary copy is all there is.
pub fn gif_only_kept() -> &'static str {
    t!("GIF not saved or copied")
}
pub fn folder_missing(project: &Project) -> String {
    fill(t!("Folder missing: {project} ({folder})"), &[("folder", &project.folder), ("project", &project.name)])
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
        Tool::Shape => t!("Shapes"),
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
pub fn save_to_buffer_tip() -> &'static str {
    t!("Save to buffer (Shift+K)")
}
pub fn buffer_tip() -> &'static str {
    t!("Insert from buffer (K)")
}
pub fn buffer_title() -> &'static str {
    t!("Buffer: click a picture to insert it")
}
pub fn buffer_empty() -> &'static str {
    t!("The buffer is empty. Press Shift+K to keep the snip, a marked area or a piece.")
}
pub fn remove_from_buffer() -> &'static str {
    t!("Remove from buffer")
}
pub fn crop_piece() -> &'static str {
    t!("Crop the picture")
}

pub fn keep_in_buffer() -> &'static str {
    t!("Keep in buffer")
}
pub fn buffer_error(e: crate::shot::ShelfError) -> &'static str {
    use crate::shot::ShelfError;
    match e {
        ShelfError::Save => t!("The picture could not be saved"),
        ShelfError::Read => t!("The picture could not be read"),
        ShelfError::Remove => t!("The picture could not be removed"),
    }
}
pub fn piece_choice(choice: crate::annot::model::PieceChoice) -> &'static str {
    use crate::annot::line::Dash;
    use crate::annot::model::PieceChoice;
    match choice {
        PieceChoice::Border(None) => t!("No border"),
        PieceChoice::Border(Some(Dash::Solid)) => t!("Solid border"),
        PieceChoice::Border(Some(Dash::Dashed)) => t!("Dashed border"),
        PieceChoice::Border(Some(Dash::Dotted)) => t!("Dotted border"),
        PieceChoice::Shadow(_) => t!("Drop shadow"),
        PieceChoice::Opacity(_) => t!("Opacity"),
    }
}
pub fn less_opaque() -> &'static str {
    t!("Less opaque")
}
pub fn more_opaque() -> &'static str {
    t!("More opaque")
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
pub fn line_options() -> &'static str {
    t!("Line options")
}
pub fn line_route() -> &'static str {
    t!("Route")
}
pub fn line_style() -> &'static str {
    t!("Style")
}
pub fn line_start() -> &'static str {
    t!("Start")
}
pub fn line_end() -> &'static str {
    t!("End")
}
pub fn line_choice(choice: Choice) -> &'static str {
    match choice {
        Choice::Route(Route::Straight) => t!("Straight"),
        Choice::Route(Route::Elbow) => t!("Elbow"),
        Choice::Route(Route::Curved) => t!("Curved"),
        Choice::Dash(Dash::Solid) => t!("Solid"),
        Choice::Dash(Dash::Dashed) => t!("Dashed"),
        Choice::Dash(Dash::Dotted) => t!("Dotted"),
        Choice::Start(end) | Choice::End(end) => match end {
            End::None => t!("None"),
            End::Arrow => t!("Arrow"),
            End::OpenArrow => t!("Open arrow"),
            End::Triangle => t!("Hollow triangle"),
            End::Diamond => t!("Diamond"),
            End::HollowDiamond => t!("Hollow diamond"),
            End::Circle => t!("Circle"),
            End::Bar => t!("Bar"),
        },
    }
}
/// A button of the strip at a line's text. On a steep line above and below are left and right of it.
pub fn label_choice(choice: LabelChoice, steep: bool) -> &'static str {
    match choice {
        LabelChoice::Side(Side::Above) if steep => t!("Left of the line"),
        LabelChoice::Side(Side::Above) => t!("Above the line"),
        LabelChoice::Side(Side::On) => t!("On the line"),
        LabelChoice::Side(Side::Below) if steep => t!("Right of the line"),
        LabelChoice::Side(Side::Below) => t!("Below the line"),
        LabelChoice::Place(Place::Left) => t!("Along the line: left"),
        LabelChoice::Place(Place::Right) => t!("Along the line: right"),
        LabelChoice::Place(_) => t!("Along the line: centred"),
        LabelChoice::Turn(_) => t!("Turn with line"),
        LabelChoice::Font(font) => box_choice(BoxChoice::Font(font)),
        LabelChoice::Size(_) => box_text_size(),
    }
}
pub fn font_and_size() -> &'static str {
    t!("Font and size")
}
pub fn box_options() -> &'static str {
    t!("Rectangle options")
}
pub fn box_border() -> &'static str {
    t!("Border")
}
pub fn box_corners() -> &'static str {
    t!("Corners")
}
pub fn box_fill() -> &'static str {
    t!("Fill")
}
pub fn box_fill_colour() -> &'static str {
    t!("Fill colour")
}
pub fn box_ground() -> &'static str {
    t!("Background colour")
}
/// The same in front of its row, where there is room for one word.
pub fn box_ground_short() -> &'static str {
    t!("Background")
}
pub fn shape_options() -> &'static str {
    t!("Shape options")
}
pub fn box_font() -> &'static str {
    t!("Font")
}
pub fn box_text_size() -> &'static str {
    t!("Text size")
}
pub fn box_align() -> &'static str {
    t!("Align")
}
pub fn box_layer() -> &'static str {
    t!("Layer")
}
pub fn opacity() -> &'static str {
    t!("Opacity")
}
pub fn box_choice(choice: BoxChoice) -> &'static str {
    match choice {
        BoxChoice::Dash(d) => line_choice(Choice::Dash(d)),
        BoxChoice::Corners(0) => t!("Sharp corners"),
        BoxChoice::Corners(1) => t!("Small corners"),
        BoxChoice::Corners(_) => t!("Large corners"),
        BoxChoice::Pattern(None) => t!("No fill"),
        BoxChoice::Pattern(Some(p)) => match p {
            Pattern::Hachure => t!("Hachure"),
            Pattern::Solid => t!("Solid fill"),
            Pattern::Zigzag => t!("Zigzag"),
            Pattern::CrossHatch => t!("Cross-hatch"),
            Pattern::Dots => t!("Dots"),
            Pattern::Sunburst => t!("Sunburst"),
            Pattern::Dashed => t!("Dashed fill"),
            Pattern::ZigzagLine => t!("Zigzag lines"),
        },
        BoxChoice::Paint(None) => t!("Same as the border"),
        BoxChoice::Paint(Some(_)) => box_fill_colour(),
        BoxChoice::Ground(None) => t!("No background colour"),
        BoxChoice::Ground(Some(_)) => box_ground(),
        BoxChoice::Opacity(_) => opacity(),
        BoxChoice::Across(Align::Start) => t!("Align left"),
        BoxChoice::Across(Align::Middle) => t!("Align centre"),
        BoxChoice::Across(Align::End) => t!("Align right"),
        BoxChoice::Down(Align::Start) => t!("Align top"),
        BoxChoice::Down(Align::Middle) => t!("Align middle"),
        BoxChoice::Down(Align::End) => t!("Align bottom"),
        BoxChoice::Size(TextSize::S) => t!("Small text"),
        BoxChoice::Size(TextSize::M) => t!("Medium text"),
        BoxChoice::Size(TextSize::L) => t!("Large text"),
        BoxChoice::Size(TextSize::XL) => t!("Very large text"),
        BoxChoice::Font(TextFont::Normal) => t!("Normal font"),
        BoxChoice::Font(TextFont::Hand) => t!("Hand-drawn font"),
        BoxChoice::Font(TextFont::Code) => t!("Code font"),
        BoxChoice::Font(TextFont::Serif) => t!("Serif font"),
    }
}
pub fn heading(h: Heading) -> &'static str {
    match h {
        Heading::Basic => t!("Basic"),
        Heading::Arrows => t!("Arrows"),
        Heading::Flowchart => t!("Flowchart"),
        Heading::Callouts => t!("Call-outs"),
    }
}
/// The name of a picker entry; empty for an id that is none.
pub fn shape_name(id: &str) -> &'static str {
    match id {
        "rect" => t!("Rectangle"),
        "roundrect" => t!("Rounded Rectangle"),
        "oval" => t!("Oval"),
        "snip1" => t!("Snip Single Corner"),
        "snip2" => t!("Snip Same Side Corners"),
        "snipdiag" => t!("Snip Diagonal Corners"),
        "sniproundrect" => t!("Snip and Round Single Corner"),
        "round1" => t!("Round Single Corner"),
        "round2" => t!("Round Same Side Corners"),
        "rounddiag" => t!("Round Diagonal Corners"),
        "triangle" => t!("Triangle"),
        "righttriangle" => t!("Right Triangle"),
        "parallelogram" => t!("Parallelogram"),
        "trapezoid" => t!("Trapezoid"),
        "diamond" => t!("Diamond"),
        "pentagon" => t!("Regular Pentagon"),
        "hexagon" => t!("Hexagon"),
        "heptagon" => t!("Heptagon"),
        "octagon" => t!("Octagon"),
        "decagon" => t!("Decagon"),
        "dodecagon" => t!("Dodecagon"),
        "pie" => t!("Pie"),
        "chord" => t!("Chord"),
        "teardrop" => t!("Teardrop"),
        "frame" => t!("Frame"),
        "halfframe" => t!("Half Frame"),
        "lshape" => t!("L-Shape"),
        "diagstripe" => t!("Diagonal Stripe"),
        "cross" => t!("Cross"),
        "plaque" => t!("Plaque"),
        "can" => t!("Can"),
        "cube" => t!("Cube"),
        "bevel" => t!("Bevel"),
        "rightarrow" => t!("Right Arrow"),
        "leftarrow" => t!("Left Arrow"),
        "uparrow" => t!("Up Arrow"),
        "downarrow" => t!("Down Arrow"),
        "leftrightarrow" => t!("Left-Right Arrow"),
        "updownarrow" => t!("Up-Down Arrow"),
        "quadarrow" => t!("Quad Arrow"),
        "leftrightuparrow" => t!("Left-Right-Up Arrow"),
        "bentarrow" => t!("Bent Arrow"),
        "uturnarrow" => t!("U-Turn Arrow"),
        "leftuparrow" => t!("Left-Up Arrow"),
        "bentuparrow" => t!("Bent-Up Arrow"),
        "curvedright" => t!("Curved Right Arrow"),
        "curvedleft" => t!("Curved Left Arrow"),
        "curvedup" => t!("Curved Up Arrow"),
        "curveddown" => t!("Curved Down Arrow"),
        "stripedarrow" => t!("Striped Right Arrow"),
        "notchedarrow" => t!("Notched Right Arrow"),
        "homeplate" => t!("Pentagon Arrow"),
        "chevron" => t!("Chevron"),
        "circulararrow" => t!("Circular Arrow"),
        "rightarrowbox" => t!("Right Arrow Box"),
        "leftarrowbox" => t!("Left Arrow Box"),
        "uparrowbox" => t!("Up Arrow Box"),
        "downarrowbox" => t!("Down Arrow Box"),
        "leftrightarrowbox" => t!("Left-Right Arrow Box"),
        "quadarrowbox" => t!("Quad Arrow Box"),
        "process" => t!("Process"),
        "alternateProcess" => t!("Alternate Process"),
        "decision" => t!("Decision"),
        "data" => t!("Data"),
        "predefined" => t!("Predefined Process"),
        "internalstorage" => t!("Internal Storage"),
        "document" => t!("Document"),
        "multidocument" => t!("Multidocument"),
        "terminator" => t!("Terminator"),
        "preparation" => t!("Preparation"),
        "manualinput" => t!("Manual Input"),
        "manualoperation" => t!("Manual Operation"),
        "connector" => t!("Connector"),
        "offpage" => t!("Off-page Connector"),
        "card" => t!("Card"),
        "tape" => t!("Punched Tape"),
        "summingjunction" => t!("Summing Junction"),
        "orjunction" => t!("Or"),
        "collate" => t!("Collate"),
        "sort" => t!("Sort"),
        "extract" => t!("Extract"),
        "merge" => t!("Merge"),
        "storeddata" => t!("Stored Data"),
        "delay" => t!("Delay"),
        "sequentialstorage" => t!("Sequential Access Storage"),
        "magneticDisk" => t!("Magnetic Disk"),
        "directstorage" => t!("Direct Access Storage"),
        "display" => t!("Display"),
        "bubblerect" => t!("Rectangular Speech Bubble"),
        "bubbleround" => t!("Rounded Speech Bubble"),
        "bubbleoval" => t!("Oval Speech Bubble"),
        "bubblecloud" => t!("Cloud Call-out"),
        "callout1" => t!("Line Call-out 1"),
        "callout2" => t!("Line Call-out 2"),
        "callout3" => t!("Line Call-out 3"),
        "accentcallout1" => t!("Accent Call-out 1"),
        "accentcallout2" => t!("Accent Call-out 2"),
        "accentcallout3" => t!("Accent Call-out 3"),
        "barecallout1" => t!("No Border Call-out 1"),
        "barecallout2" => t!("No Border Call-out 2"),
        "barecallout3" => t!("No Border Call-out 3"),
        "boxaccentcallout1" => t!("Border and Accent Call-out 1"),
        "boxaccentcallout2" => t!("Border and Accent Call-out 2"),
        "boxaccentcallout3" => t!("Border and Accent Call-out 3"),
        "foldedCorner" => t!("Folded Corner"),
        _ => "",
    }
}
pub fn layer(to: Layer) -> &'static str {
    match to {
        Layer::Back => t!("To back"),
        Layer::Backward => t!("One step back"),
        Layer::Forward => t!("One step forward"),
        Layer::Front => t!("To front"),
    }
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
pub fn save_tip(project: Option<&Project>) -> String {
    match project {
        Some(p) => fill(t!("Copy and save to “{project}” (Ctrl+S)"), &[("project", &p.name)]),
        None => t!("Copy and save (Ctrl+S)").to_string(),
    }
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

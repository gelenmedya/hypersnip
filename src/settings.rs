//! HyperSnip's own settings, `settings.toml` in its config folder (`HYPERSNIP_CONFIG_DIR` for test copies, else `%APPDATA%\hypersnip`).
//! Read key by key, so a value a newer version wrote (or a typo) falls back to its default and never throws the rest away. Everything
//! here is off or empty by default: a fresh install copies to the clipboard and does nothing else.

use std::path::{Path, PathBuf};

use gpui_kit::Global;

use crate::snip::pattern;
use crate::snip::save::{LocalTime, SaveError};

/// The picture format of a saved snip. The clipboard gets a PNG and the old bitmap formats whatever this says, unless
/// [`Settings::copy_file`] is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Png,
    Jpeg,
    /// Written lossless: the image crate has no lossy WebP encoder, so the quality setting does not apply to it.
    Webp,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Png, Format::Jpeg, Format::Webp];

    pub fn code(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpeg",
            Format::Webp => "webp",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Jpeg => "jpg",
            other => other.code(),
        }
    }

    pub fn from_code(code: &str) -> Option<Format> {
        match code.trim().to_ascii_lowercase().as_str() {
            "png" => Some(Format::Png),
            "jpeg" | "jpg" => Some(Format::Jpeg),
            "webp" => Some(Format::Webp),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::Webp => "WebP",
        }
    }
}

/// What follows a finished snip. A snip that went wrong always says so, in the notice (or the Windows notification), whatever
/// this is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AfterSnip {
    /// HyperSnip's own notice, with Save (the way it always was).
    #[default]
    Notice,
    /// A Windows notification; the notice when Windows does not show it.
    Windows,
    /// Nothing.
    Nothing,
}

impl AfterSnip {
    pub const ALL: [AfterSnip; 3] = [AfterSnip::Notice, AfterSnip::Windows, AfterSnip::Nothing];

    pub fn code(self) -> &'static str {
        match self {
            AfterSnip::Notice => "notice",
            AfterSnip::Windows => "windows",
            AfterSnip::Nothing => "nothing",
        }
    }

    pub fn from_code(code: &str) -> Option<AfterSnip> {
        AfterSnip::ALL.into_iter().find(|a| a.code() == code.trim().to_ascii_lowercase())
    }
}

/// A named folder for the screenshots of one project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub folder: String,
}

impl Project {
    /// Whether its folder is not there (now). Asks the disk, and a dead network drive answers late: call it from a worker thread.
    pub fn missing(&self) -> bool {
        !Path::new(&self.folder).is_dir()
    }
}

/// Why a project's name is not accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    Empty,
    Taken,
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// `name` as it is stored, when a project may have it: not empty, and no other project's (case and spaces at the ends do not count).
/// `own`: the present name of the project that is renamed.
pub fn check_name(projects: &[Project], name: &str, own: Option<&str>) -> Result<String, NameError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if projects.iter().any(|p| own != Some(p.name.as_str()) && same_name(&p.name, name)) {
        return Err(NameError::Taken);
    }
    Ok(name.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Where snips are saved; empty is `Pictures\Screenshots`.
    pub save_dir: String,
    /// Snips are sorted into sub folders of the save folder, named by `sub_folder` (off by default).
    pub sub_folder_on: bool,
    /// The sub folder pattern (`snip::pattern`).
    pub sub_folder: String,
    /// Last folder picked in the "Save As" dialog; empty falls back to `save_folder()`.
    pub last_save_as_dir: String,
    /// Save every snip without asking (the notice's Save button is then not offered).
    pub autosave: bool,
    /// The folder of a saved snip or GIF opens with the file selected (`snip::save::open_saved`). Off by default.
    pub open_after_save: bool,
    /// A region is copied as soon as it is drawn, with no annotation step (the way Snipping Tool's Win+Shift+S works). Off: the
    /// annotation bar comes up and Enter or Ctrl+C finishes the snip.
    pub instant: bool,
    /// While a region is chosen, a loupe beside the pointer shows the pixels around it (`shot/loupe.rs`). Off by default; the arrow
    /// keys move the pointer with or without it.
    pub snip_loupe: bool,
    pub format: Format,
    /// JPEG quality, 1 to 100.
    pub quality: u8,
    /// The clipboard gets the snip as a file in `format`, not as a picture: a picture is pasted as a PNG of the full size, which can
    /// be many times the JPEG. Off by default, as programs that only take pictures (Paint) can't paste a file.
    pub copy_file: bool,
    /// The global hotkey as `hotkey::Hotkey::text` writes it; empty is none.
    pub hotkey: String,
    /// Remembered for the settings window; the registry's `Run` value is what really starts it (`win::autostart`).
    pub start_with_windows: bool,
    pub after_snip: AfterSnip,
    /// The short sound when a snip is taken: rustyfiles' built-in snip played it (on by default), and after rustyfiles hands its
    /// Win+Shift+S to hypersnip the snip should sound the same (2026-12-20: "the screenshot sound is gone").
    pub sound: bool,
    /// How long the toolbar's GIF recording runs, seconds (`snip::gif::MIN_SECONDS` to `MAX_SECONDS`); its Stop button ends it
    /// sooner.
    pub gif_seconds: u8,
    /// BCP-47 tag for Windows OCR (`en-US`, `ru`, ...); empty uses the user's Windows profile languages.
    pub ocr_language: String,
    /// Open the OCR preview automatically after each snip (off by default).
    pub auto_ocr: bool,
    /// A pinned picture has no line around it (issue 21).
    pub pin_borderless: bool,
    /// Texts and marker labels read a small markdown set (`annot/markup.rs`). Off by default: every sign is shown as typed.
    pub markdown: bool,
    /// Without any project the toolbar has no project button: adding the first one is what turns projects on.
    pub projects: Vec<Project>,
    /// The name of the project whose folder saved files go to; empty is none.
    pub active_project: String,
}

pub const DEFAULT_QUALITY: u8 = 90;
pub const DEFAULT_SUB_FOLDER: &str = "%y-%mo";

impl Default for Settings {
    fn default() -> Self {
        Settings {
            save_dir: String::new(),
            sub_folder_on: false,
            sub_folder: DEFAULT_SUB_FOLDER.into(),
            last_save_as_dir: String::new(),
            autosave: false,
            open_after_save: false,
            instant: false,
            snip_loupe: false,
            format: Format::Png,
            quality: DEFAULT_QUALITY,
            copy_file: false,
            hotkey: String::new(),
            start_with_windows: false,
            after_snip: AfterSnip::Notice,
            sound: true,
            gif_seconds: 5,
            ocr_language: String::new(),
            auto_ocr: false,
            pin_borderless: false,
            markdown: false,
            projects: Vec::new(),
            active_project: String::new(),
        }
    }
}

impl Global for Settings {}

impl Settings {
    pub fn parse(text: &str) -> Result<Settings, String> {
        let table: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let mut s = Settings::default();
        if let Some(v) = table.get("save_dir").and_then(|v| v.as_str()) {
            s.save_dir = v.trim().to_string();
        }
        if let Some(v) = table.get("sub_folder_on").and_then(|v| v.as_bool()) {
            s.sub_folder_on = v;
        }
        if let Some(v) = table.get("sub_folder").and_then(|v| v.as_str()) {
            s.sub_folder = v.trim().to_string();
        }
        if let Some(v) = table.get("last_save_as_dir").and_then(|v| v.as_str()) {
            s.last_save_as_dir = v.trim().to_string();
        }
        if let Some(v) = table.get("autosave").and_then(|v| v.as_bool()) {
            s.autosave = v;
        }
        if let Some(v) = table.get("open_after_save").and_then(|v| v.as_bool()) {
            s.open_after_save = v;
        }
        if let Some(v) = table.get("instant").and_then(|v| v.as_bool()) {
            s.instant = v;
        }
        if let Some(v) = table.get("snip_loupe").and_then(|v| v.as_bool()) {
            s.snip_loupe = v;
        }
        if let Some(f) = table.get("format").and_then(|v| v.as_str()).and_then(Format::from_code) {
            s.format = f;
        }
        if let Some(q) = table.get("quality").and_then(|v| v.as_integer()) {
            s.quality = q.clamp(1, 100) as u8;
        }
        if let Some(v) = table.get("copy_file").and_then(|v| v.as_bool()) {
            s.copy_file = v;
        }
        if let Some(v) = table.get("hotkey").and_then(|v| v.as_str()) {
            // (only a hotkey that parses is kept: the file is read by a process that registers it)
            if crate::hotkey::Hotkey::parse(v).is_some() {
                s.hotkey = v.trim().to_string();
            }
        }
        if let Some(v) = table.get("start_with_windows").and_then(|v| v.as_bool()) {
            s.start_with_windows = v;
        }
        if let Some(a) = table.get("after_snip").and_then(|v| v.as_str()).and_then(AfterSnip::from_code) {
            s.after_snip = a;
        }
        if let Some(v) = table.get("sound").and_then(|v| v.as_bool()) {
            s.sound = v;
        }
        if let Some(v) = table.get("gif_seconds").and_then(|v| v.as_integer()) {
            s.gif_seconds = v.clamp(i64::from(crate::snip::gif::MIN_SECONDS), i64::from(crate::snip::gif::MAX_SECONDS)) as u8;
        }
        if let Some(v) = table.get("ocr_language").and_then(|v| v.as_str()) {
            s.ocr_language = v.trim().to_string();
        }
        if let Some(v) = table.get("auto_ocr").and_then(|v| v.as_bool()) {
            s.auto_ocr = v;
        }
        if let Some(v) = table.get("pin_borderless").and_then(|v| v.as_bool()) {
            s.pin_borderless = v;
        }
        if let Some(v) = table.get("markdown").and_then(|v| v.as_bool()) {
            s.markdown = v;
        }
        for entry in table.get("projects").and_then(|v| v.as_array()).into_iter().flatten() {
            let text = |key: &str| entry.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|v| !v.is_empty());
            if let (Some(name), Some(folder)) = (text("name"), text("folder"))
                && let Ok(name) = check_name(&s.projects, name, None)
            {
                s.projects.push(Project { name, folder: folder.to_string() });
            }
        }
        if let Some(v) = table.get("active_project").and_then(|v| v.as_str()) {
            s.active_project = s.projects.iter().find(|p| same_name(&p.name, v)).map(|p| p.name.clone()).unwrap_or_default();
        }
        Ok(s)
    }

    pub fn to_toml(&self) -> String {
        let mut t = toml::Table::new();
        t.insert("save_dir".into(), self.save_dir.clone().into());
        t.insert("sub_folder_on".into(), self.sub_folder_on.into());
        t.insert("sub_folder".into(), self.sub_folder.clone().into());
        if !self.last_save_as_dir.is_empty() {
            t.insert("last_save_as_dir".into(), self.last_save_as_dir.clone().into());
        }
        t.insert("autosave".into(), self.autosave.into());
        t.insert("open_after_save".into(), self.open_after_save.into());
        t.insert("instant".into(), self.instant.into());
        t.insert("snip_loupe".into(), self.snip_loupe.into());
        t.insert("format".into(), self.format.code().into());
        t.insert("quality".into(), i64::from(self.quality).into());
        t.insert("copy_file".into(), self.copy_file.into());
        t.insert("hotkey".into(), self.hotkey.clone().into());
        t.insert("start_with_windows".into(), self.start_with_windows.into());
        t.insert("after_snip".into(), self.after_snip.code().into());
        t.insert("sound".into(), self.sound.into());
        t.insert("gif_seconds".into(), i64::from(self.gif_seconds).into());
        t.insert("ocr_language".into(), self.ocr_language.clone().into());
        t.insert("auto_ocr".into(), self.auto_ocr.into());
        t.insert("pin_borderless".into(), self.pin_borderless.into());
        t.insert("markdown".into(), self.markdown.into());
        if !self.projects.is_empty() {
            let entry = |p: &Project| toml::Table::from_iter([("name".to_string(), p.name.clone().into()), ("folder".to_string(), p.folder.clone().into())]);
            t.insert("projects".into(), self.projects.iter().map(entry).collect::<Vec<_>>().into());
            t.insert("active_project".into(), self.active_project.clone().into());
        }
        t.to_string()
    }

    /// The project saved files go to, if one is active.
    pub fn project(&self) -> Option<&Project> {
        self.projects.iter().find(|p| p.name == self.active_project)
    }

    /// The project `from` is called `to` (a name [`check_name`] accepted) and stays active if it was.
    pub fn rename_project(&mut self, from: &str, to: String) {
        if self.active_project == from {
            self.active_project.clone_from(&to);
        }
        if let Some(p) = self.projects.iter_mut().find(|p| p.name == from) {
            p.name = to;
        }
    }

    /// Forgets the project; its folder is left alone.
    pub fn remove_project(&mut self, name: &str) {
        self.projects.retain(|p| p.name != name);
        if self.active_project == name {
            self.active_project.clear();
        }
    }

    /// The folder snips go to: the active project's, else the normal one. Call it from a worker thread.
    pub fn save_folder(&self) -> Option<PathBuf> {
        self.project().map(|p| PathBuf::from(&p.folder)).or_else(|| self.normal_folder())
    }

    /// The folder snips go to without a project: the chosen one, else `Pictures\Screenshots`. The shell is asked, so call it from a
    /// worker thread.
    pub fn normal_folder(&self) -> Option<PathBuf> {
        if !self.save_dir.is_empty() {
            return Some(PathBuf::from(&self.save_dir));
        }
        crate::snip::save::screenshots_dir()
    }

    /// The pattern in use: an emptied field means the default one.
    pub fn sub_pattern(&self) -> &str {
        if self.sub_folder.is_empty() { DEFAULT_SUB_FOLDER } else { &self.sub_folder }
    }

    /// The folder a file saved at `now` goes to: the save folder, or its sub folder by the pattern. A pattern with a running number
    /// uses one up, so ask once per file, from a worker thread. A project's folder that is missing is an error, and uses up no number:
    /// it was moved or its drive is gone, and a new one in its place would hide that.
    pub fn target_folder(&self, now: &LocalTime) -> Result<PathBuf, SaveError> {
        self.target_folder_with(now, pattern::take_number)
    }

    fn target_folder_with(&self, now: &LocalTime, take_number: impl FnOnce() -> u32) -> Result<PathBuf, SaveError> {
        if let Some(p) = self.project().filter(|p| p.missing()) {
            return Err(SaveError::ProjectMissing(p.clone()));
        }
        let base = self.save_folder().ok_or_else(|| SaveError::Failed("the Pictures folder could not be found".into()))?;
        if !self.sub_folder_on {
            return Ok(base);
        }
        let number = if pattern::uses_number(self.sub_pattern()) { take_number() } else { 0 };
        Ok(base.join(pattern::expand(self.sub_pattern(), now, &pattern::vars(now, number))))
    }

    /// Initial folder for the "Save As" dialog. With sub folders on, the one the pattern names now (the save folder while it is not
    /// there yet); else the active project's; else the last picked folder if it still exists, else the normal one. A project whose
    /// folder is missing leaves it to the last two.
    pub fn save_as_initial_dir(&self) -> Option<PathBuf> {
        let missing = self.project().is_some_and(Project::missing);
        if self.sub_folder_on && !missing {
            let base = self.save_folder()?;
            let now = crate::snip::save::local_time();
            let number = if pattern::uses_number(self.sub_pattern()) { pattern::peek_number() } else { 0 };
            let sub = base.join(pattern::expand(self.sub_pattern(), &now, &pattern::vars(&now, number)));
            return Some(if sub.is_dir() { sub } else { base });
        }
        if self.project().is_some() && !missing {
            return self.save_folder();
        }
        if !self.last_save_as_dir.is_empty() {
            let p = PathBuf::from(&self.last_save_as_dir);
            if p.is_dir() {
                return Some(p);
            }
        }
        self.normal_folder()
    }
}

/// HyperSnip's settings folder.
pub fn config_dir() -> Option<PathBuf> {
    config_dir_from(std::env::var_os("HYPERSNIP_CONFIG_DIR"), std::env::var_os("APPDATA"))
}

fn config_dir_from(override_dir: Option<std::ffi::OsString>, appdata: Option<std::ffi::OsString>) -> Option<PathBuf> {
    match override_dir.filter(|d| !d.is_empty()) {
        Some(d) => Some(PathBuf::from(d)),
        None => appdata.filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("hypersnip")),
    }
}

fn file() -> Option<PathBuf> {
    config_dir().map(|d| d.join("settings.toml"))
}

/// Reads the file; a missing or broken one is the defaults (a broken one is logged).
pub fn load() -> Settings {
    let Some(path) = file() else { return Settings::default() };
    match std::fs::read_to_string(&path) {
        Ok(text) => Settings::parse(&text).unwrap_or_else(|e| {
            log::warn!("{}: {e}", path.display());
            Settings::default()
        }),
        Err(_) => Settings::default(),
    }
}

/// Changes the settings in memory and writes them on a worker thread (the snip's toolbar does; the settings window waits a moment
/// first, for typing).
pub fn update(cx: &mut gpui_kit::App, f: impl FnOnce(&mut Settings)) {
    write_update(cx, f).detach();
}

/// [`update`], for a caller that has to know when the file is written.
pub fn write_update(cx: &mut gpui_kit::App, f: impl FnOnce(&mut Settings)) -> gpui_kit::Task<()> {
    gpui_kit::BorrowAppContext::update_global::<Settings, _>(cx, |s, _| f(s));
    let s = cx.global::<Settings>().clone();
    cx.background_executor().spawn(async move {
        if let Err(e) = save(&s) {
            log::warn!("the settings could not be written: {e}");
        }
    })
}

/// Reads the file again on a worker thread and takes what it says, when it differs: another program may have written it (rustyfiles'
/// add-on page has a switch for `instant`).
pub fn reload(cx: &mut gpui_kit::App) {
    cx.spawn(async move |cx| {
        let read = cx.background_executor().spawn(async { load() }).await;
        cx.update(|cx| {
            if cx.try_global::<Settings>() != Some(&read) {
                cx.set_global(read);
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

/// Writes the file through a temporary one, so a crash in the middle leaves the old settings.
pub fn save(s: &Settings) -> std::io::Result<()> {
    let Some(path) = file() else { return Err(std::io::Error::other("no settings folder")) };
    write_atomic(&path, &s.to_toml())
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: LocalTime = LocalTime { year: 2027, month: 1, day: 2, hour: 3, minute: 4, second: 5 };

    fn project(name: &str, folder: &str) -> Project {
        Project { name: name.into(), folder: folder.into() }
    }

    /// A folder of the test's own, removed at the end.
    struct Scratch(PathBuf);
    impl Scratch {
        fn new(tag: &str) -> Scratch {
            let p = std::env::temp_dir().join(format!("hypersnip-projects-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Scratch(p)
        }
        /// Settings with the normal folder `normal` and the active project "Website" in `web`, neither of them made.
        fn settings(&self) -> Settings {
            let path = |n: &str| self.0.join(n).to_string_lossy().into_owned();
            Settings { save_dir: path("normal"), projects: vec![project("Website", &path("web"))], active_project: "Website".into(), ..Settings::default() }
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn without_projects_nothing_about_them_is_written() {
        let s = Settings::default();
        assert!(s.projects.is_empty() && s.project().is_none());
        assert!(!s.to_toml().contains("project"));
    }

    #[test]
    fn a_bad_project_is_skipped_alone() {
        let s = Settings::parse(
            r#"
            active_project = "website "
            projects = [{ name = "Website", folder = 'D:\web' }, { name = " " , folder = 'D:\a' }, { name = "No folder" }, 7, { name = " WEBSITE", folder = 'D:\b' }, { name = "Kiosk", folder = 'D:\kiosk' }]
            "#,
        )
        .unwrap();
        assert_eq!(s.projects.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Website", "Kiosk"]);
        assert_eq!(s.project().map(|p| p.name.as_str()), Some("Website"));
        assert!(Settings::parse("projects = \"x\"\nquality = 50").is_ok_and(|s| s.projects.is_empty() && s.quality == 50));
    }

    #[test]
    fn an_active_name_that_is_not_in_the_list_is_no_project() {
        let s = Settings::parse("active_project = \"Gone\"\nsave_dir = 'D:\\x'\nprojects = [{ name = \"Kiosk\", folder = 'D:\\kiosk' }]").unwrap();
        assert!(s.project().is_none());
        assert_eq!(s.save_folder(), Some(PathBuf::from(&s.save_dir)));
    }

    #[test]
    fn a_name_is_not_empty_and_not_another_projects() {
        let all = [project("Website", "a"), project("Büro", "b")];
        assert_eq!(check_name(&all, " Shop ", None), Ok("Shop".into()));
        assert_eq!(check_name(&all, "  ", None), Err(NameError::Empty));
        assert_eq!(check_name(&all, "website ", None), Err(NameError::Taken));
        assert_eq!(check_name(&all, "BÜRO", None), Err(NameError::Taken));
        assert_eq!(check_name(&all, "WEBSITE", Some("Website")), Ok("WEBSITE".into()), "its own name in another case");
        assert_eq!(check_name(&all, "website", Some("Büro")), Err(NameError::Taken));
    }

    #[test]
    fn a_renamed_project_stays_active_and_a_removed_one_leaves_its_files() {
        let t = Scratch::new("manage");
        std::fs::create_dir(t.0.join("web")).unwrap();
        std::fs::write(t.0.join("web").join("a.png"), b"x").unwrap();
        let mut s = t.settings();
        s.projects.push(project("Kiosk", "k"));
        s.rename_project("Website", "Shop".into());
        assert_eq!(s.project(), Some(&project("Shop", &t.0.join("web").to_string_lossy())));
        s.rename_project("Kiosk", "Stand".into());
        assert_eq!(s.active_project, "Shop");
        s.remove_project("Stand");
        assert_eq!(s.active_project, "Shop");
        s.remove_project("Shop");
        assert!(s.projects.is_empty() && s.active_project.is_empty());
        assert_eq!(s.save_folder(), Some(t.0.join("normal")));
        assert!(t.0.join("web").join("a.png").is_file());
    }

    #[test]
    fn files_go_to_the_active_projects_folder_and_its_sub_folders() {
        let t = Scratch::new("target");
        let mut s = t.settings();
        std::fs::create_dir(t.0.join("web")).unwrap();
        assert_eq!(s.save_folder(), Some(t.0.join("web")));
        assert_eq!(s.normal_folder(), Some(t.0.join("normal")));
        assert_eq!(s.target_folder(&NOW), Ok(t.0.join("web")));
        s.sub_folder_on = true;
        let sub = s.target_folder(&NOW).unwrap();
        assert_eq!(sub, t.0.join("web").join("2027-01"));
        assert!(crate::snip::save::save_file(&sub, b"x", "Snip", "png", &NOW).unwrap().is_file(), "a sub folder is still made");
        s.active_project.clear();
        assert_eq!(s.target_folder(&NOW), Ok(t.0.join("normal").join("2027-01")));
    }

    #[test]
    fn a_missing_project_folder_is_refused_before_a_number_is_used_up() {
        let t = Scratch::new("missing");
        let mut s = Settings { sub_folder_on: true, sub_folder: "%i".into(), ..t.settings() };
        assert_eq!(s.target_folder_with(&NOW, || panic!("a number was used up")), Err(SaveError::ProjectMissing(s.projects[0].clone())));
        assert!(!t.0.join("web").exists());
        // (the normal folder may be missing: saving makes it)
        s.active_project.clear();
        let dir = s.target_folder_with(&NOW, || 7).unwrap();
        assert_eq!(dir, t.0.join("normal").join("7"));
        assert!(crate::snip::save::save_file(&dir, b"x", "Snip", "png", &NOW).is_ok());
    }

    #[test]
    fn save_as_starts_in_the_project_before_the_last_picked_folder() {
        let t = Scratch::new("save-as");
        let mut s = t.settings();
        for dir in ["web", "last"] {
            std::fs::create_dir(t.0.join(dir)).unwrap();
        }
        s.last_save_as_dir = t.0.join("last").to_string_lossy().into_owned();
        assert_eq!(s.save_as_initial_dir(), Some(t.0.join("web")));
        // (a pattern without a date: the test may run over midnight)
        s.sub_folder_on = true;
        s.sub_folder = "sub".into();
        assert_eq!(s.save_as_initial_dir(), Some(t.0.join("web")), "the sub folder is not there yet");
        std::fs::create_dir(t.0.join("web").join("sub")).unwrap();
        assert_eq!(s.save_as_initial_dir(), Some(t.0.join("web").join("sub")));
        // the project's folder is gone: the last picked one, with sub folders on or off, else the normal one
        std::fs::remove_dir_all(t.0.join("web")).unwrap();
        assert_eq!(s.save_as_initial_dir(), Some(t.0.join("last")));
        s.sub_folder_on = false;
        assert_eq!(s.save_as_initial_dir(), Some(t.0.join("last")));
        s.last_save_as_dir.clear();
        assert_eq!(s.save_as_initial_dir(), Some(t.0.join("normal")));
        assert!(!t.0.join("web").exists());
        s.active_project.clear();
        s.last_save_as_dir = t.0.join("last").to_string_lossy().into_owned();
        assert_eq!(s.save_as_initial_dir(), Some(t.0.join("last")), "without a project, as before");
    }

    #[test]
    fn the_defaults_do_nothing_beyond_the_clipboard() {
        let s = Settings::default();
        assert!(!s.autosave && !s.open_after_save && !s.instant && !s.snip_loupe && !s.copy_file && !s.start_with_windows && !s.pin_borderless);
        assert!(s.sound, "the snip sound is on until turned off, as in rustyfiles' built-in snip");
        assert!(s.hotkey.is_empty() && s.save_dir.is_empty());
        assert_eq!((s.format, s.quality), (Format::Png, 90));
        assert_eq!(Settings::parse("").unwrap(), s);
    }

    #[test]
    fn it_round_trips() {
        let s = Settings { save_dir: r"D:\shots".into(), sub_folder_on: true, sub_folder: r"%y\%mo".into(), last_save_as_dir: r"E:\other".into(), autosave: true, open_after_save: true, instant: true, snip_loupe: true, format: Format::Jpeg, quality: 72, copy_file: true, hotkey: "Ctrl+Alt+S".into(), start_with_windows: true, after_snip: AfterSnip::Windows, sound: false, gif_seconds: 15, ocr_language: "en-US".into(), auto_ocr: true, pin_borderless: true, markdown: true, projects: vec![project("Website", r"D:\web\shots"), project("Kiosk", r"\\nas\kiosk")], active_project: "Kiosk".into() };
        assert_eq!(Settings::parse(&s.to_toml()).unwrap(), s);
    }

    #[test]
    fn a_bad_value_falls_back_for_that_key_only() {
        let s = Settings::parse("format = \"bmp\"\nquality = 500\nhotkey = \"Ctrl+\"\nautosave = \"yes\"\nsave_dir = \"E:\\\\x\"").unwrap();
        assert_eq!(s.format, Format::Png);
        assert_eq!(s.quality, 100, "out of range is held to the range");
        assert!(s.hotkey.is_empty(), "a hotkey that does not parse is not kept");
        assert!(!s.autosave);
        assert_eq!(s.save_dir, r"E:\x");
        assert_eq!(Settings::parse("quality = 0").unwrap().quality, 1);
        assert_eq!(Settings::parse("after_snip = \"toast\"").unwrap().after_snip, AfterSnip::Notice, "an unknown choice is the notice");
        assert_eq!(Settings::parse("after_snip = \"Nothing\"").unwrap().after_snip, AfterSnip::Nothing);
        assert_eq!(Settings::parse("gif_seconds = 99").unwrap().gif_seconds, 30, "a GIF is held to half a minute");
        assert_eq!(Settings::parse("gif_seconds = 0").unwrap().gif_seconds, 1);
    }

    #[test]
    fn broken_toml_is_an_error() {
        assert!(Settings::parse("format = \"png").is_err());
    }

    #[test]
    fn formats_have_codes_and_extensions() {
        for f in Format::ALL {
            assert_eq!(Format::from_code(f.code()), Some(f));
        }
        assert_eq!(Format::from_code("JPG"), Some(Format::Jpeg));
        assert_eq!(Format::Jpeg.extension(), "jpg");
        assert_eq!(Format::Webp.extension(), "webp");
    }

    #[test]
    fn the_test_folder_wins_over_appdata() {
        assert_eq!(config_dir_from(Some(r"D:\cfg".into()), Some(r"C:\Roaming".into())), Some(PathBuf::from(r"D:\cfg")));
        assert_eq!(config_dir_from(Some("".into()), Some(r"C:\Roaming".into())), Some(PathBuf::from(r"C:\Roaming\hypersnip")));
        assert_eq!(config_dir_from(None, None), None);
    }

    #[test]
    fn a_chosen_folder_is_used_as_it_is() {
        let s = Settings { save_dir: r"D:\shots".into(), ..Settings::default() };
        assert_eq!(s.save_folder(), Some(PathBuf::from(r"D:\shots")));
    }

    #[test]
    fn writing_replaces_the_file_whole() {
        let dir = std::env::temp_dir().join(format!("hypersnip-settings-{}", std::process::id()));
        let path = dir.join("settings.toml");
        write_atomic(&path, "a = 1").unwrap();
        write_atomic(&path, "a = 2").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a = 2");
        assert!(!dir.join("settings.toml.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sub_folders_are_off_until_switched_on() {
        let now = LocalTime { year: 2026, month: 12, day: 31, hour: 1, minute: 2, second: 3 };
        let mut s = Settings { save_dir: r"D:\shots".into(), ..Settings::default() };
        assert_eq!(s.target_folder(&now), Ok(PathBuf::from(r"D:\shots")));
        s.sub_folder_on = true;
        assert_eq!(s.target_folder(&now), Ok(PathBuf::from(r"D:\shots\2026-12")));
        s.sub_folder.clear();
        assert_eq!(s.target_folder(&now), Ok(PathBuf::from(r"D:\shots\2026-12")), "an emptied field is the default pattern");
    }

    #[test]
    fn last_save_as_dir_round_trips_and_prefers_existing_folder() {
        let dir = std::env::temp_dir();
        let s = Settings { last_save_as_dir: dir.to_string_lossy().into_owned(), ..Settings::default() };
        let parsed = Settings::parse(&s.to_toml()).unwrap();
        assert_eq!(parsed.last_save_as_dir, s.last_save_as_dir);
        assert_eq!(parsed.save_as_initial_dir(), Some(dir));

        let missing = Settings { last_save_as_dir: r"Z:\definitely-does-not-exist-hypersnip".into(), save_dir: r"C:\Fallback".into(), ..Settings::default() };
        assert_eq!(missing.save_as_initial_dir(), Some(PathBuf::from(r"C:\Fallback")));
    }
    #[test]
    fn markdown_is_off_until_switched_on() {
        assert!(!Settings::default().markdown);
        let on = Settings { markdown: true, ..Settings::default() };
        assert!(Settings::parse(&on.to_toml()).unwrap().markdown);
        assert!(!Settings::parse("markdown = \"yes\"").unwrap().markdown, "a wrong value is the default");
    }

}

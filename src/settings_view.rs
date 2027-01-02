//! The settings window: a small window of gpui-kit, in rustyfiles' look. A plain start opens it (so does a plain second start while
//! one runs, and rustyfiles' Open button) and it edits the global [`Settings`]; every change is written to `settings.toml` a moment
//! later, off the interface thread. With no hotkey set the program ends when this window closes (`main::settings_closed`).
//!
//! The hotkey is typed into: click its field and press the shortcut (Escape leaves it alone). The registration itself is the hotkey
//! thread's (`win::hotkey_host`); this only tells `main::hotkey_changed`.

use std::time::Duration;

use gpui_kit::component::TitleBar;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::glass::{Glass, Poll};
use crate::hotkey::{self, Hotkey};
use crate::look::{self, Look};
use crate::settings::{self, AfterSnip, Format, Project, Settings};
use crate::snip::pattern;
use crate::text;
use crate::win::{autostart, hotkey_host};

pub const WIDTH: f32 = 540.0;
pub const HEIGHT: f32 = 720.0;

struct SettingsWindow(WindowHandle<SettingsView>);

impl Global for SettingsWindow {}

/// Whether the window is open.
pub fn is_open(cx: &App) -> bool {
    cx.has_global::<SettingsWindow>()
}

/// The seconds the delay row offers.
const DELAYS: [u32; 3] = [3, 5, 10];

/// Opens the window, or brings the open one forward.
pub fn open(cx: &mut App) {
    // (a process that was about to end because the window had closed is wanted again)
    crate::shot::end_when_idle(false, cx);
    settings::reload(cx);
    if let Some(w) = cx.try_global::<SettingsWindow>().map(|w| w.0)
        && w.update(cx, |_, window, _| window.activate_window()).is_ok()
    {
        cx.activate(true);
        return;
    }
    let base = TitleBar::window_options();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx))),
        window_min_size: Some(size(px(WIDTH), px(HEIGHT))),
        titlebar: base.titlebar.map(|t| TitlebarOptions { title: Some(text::settings_title().into()), ..t }),
        ..base
    };
    match cx.open_window_sync(options, |window, cx| cx.new(|cx| SettingsView::new(window, cx))) {
        Ok(handle) => {
            cx.set_global(SettingsWindow(handle));
            cx.activate(true);
        }
        Err(e) => log::warn!("the settings window could not be made: {e:#}"),
    }
}

/// A project's row: the field of its name.
struct ProjectRow {
    /// The name as it is stored.
    name: String,
    input: Entity<InputState>,
    _sub: Subscription,
}

/// What the folder dialog is open for.
enum Pick {
    /// A new project of this name.
    New(String),
    /// Another folder for this one.
    For(Project),
}

pub struct SettingsView {
    projects: Vec<ProjectRow>,
    /// The projects as the folders were last asked about, and those of them whose folder is missing.
    checked: Vec<Project>,
    missing: Vec<Project>,
    new_project: Entity<InputState>,
    /// What came of the last thing done to the projects, under them (`true`: a name that was not accepted).
    project_note: Option<(bool, String)>,
    /// The folder dialog is open: there is one at a time.
    picking: bool,
    folder: Entity<InputState>,
    pattern: Entity<InputState>,
    /// The running number the next snip gets, for the preview (read off the interface thread).
    number: u32,
    /// `Pictures\Screenshots`, for the preview of an empty save folder (the shell is asked off the interface thread).
    pictures: Option<std::path::PathBuf>,
    /// The hotkey field is waiting for the shortcut.
    capturing: bool,
    focus: FocusHandle,
    /// Counts changes, so that only the last of a burst is written.
    save_gen: u64,
    /// HyperGlass behind the window when rustyfiles' backdrop is HyperGlass, as rustyfiles' and HyperTask's windows have it: Mica while
    /// the engine starts (or when it can't), then a transparent window over the glass.
    glass: Glass,
    /// rustyfiles' backdrop asked for the glass when it was last looked at.
    glass_wanted: bool,
    /// The window's material was last set for a running glass.
    glass_applied: bool,
    _subs: Vec<Subscription>,
}

impl SettingsView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let look = look::current(cx);
        look::apply(&look, &look::current_rf(cx), window, cx);
        let hwnd = crate::shot::hwnd_of(window);
        let current = cx.global::<Settings>().clone();
        let folder = cx.new(|cx| InputState::new(window, cx).placeholder(r"Pictures\Screenshots"));
        folder.update(cx, |s, cx| s.set_value(current.save_dir.clone(), window, cx));
        let pattern = cx.new(|cx| InputState::new(window, cx).placeholder(settings::DEFAULT_SUB_FOLDER));
        pattern.update(cx, |s, cx| s.set_value(current.sub_folder.clone(), window, cx));
        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(&pattern, window, |this, input, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                let value = input.read(cx).value().trim().to_string();
                this.change(cx, |s| s.sub_folder = value);
            }
        }));
        cx.spawn(async move |this, cx| {
            let read = || (pattern::peek_number(), crate::snip::save::screenshots_dir());
            if let Some((n, pictures)) = crate::blocking::run("hypersnip-preview-read", read).await {
                let _ = this.update(cx, |t, cx| {
                    t.number = n;
                    t.pictures = pictures;
                    cx.notify();
                });
            }
        })
        .detach();
        subs.push(cx.subscribe_in(&folder, window, |this, input, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                let value = input.read(cx).value().trim().to_string();
                this.change(cx, |s| s.save_dir = value);
            }
        }));
        let new_project = cx.new(|cx| InputState::new(window, cx).placeholder(text::new_project()));
        subs.push(cx.subscribe_in(&new_project, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.add_project(cx);
            }
        }));
        // (the toolbar and a reload of the file change the projects too)
        subs.push(cx.observe_global_in::<Settings>(window, |this, window, cx| {
            this.sync_projects(window, cx);
            cx.notify();
        }));
        // rustyfiles' look changed, or Windows' dark mode: the window follows
        subs.push(cx.observe_global_in::<look::Current>(window, |this, window, cx| {
            this.sync_glass(window, cx);
            this.apply_look(window, cx);
        }));
        subs.push(cx.observe_window_appearance(window, |this, window, cx| {
            this.sync_glass(window, cx);
            this.apply_look(window, cx);
        }));
        // the window closing is the end of the program when there is no hotkey to hold
        cx.on_release(|_, cx| {
            cx.remove_global::<SettingsWindow>();
            crate::settings_closed(cx);
        })
        .detach();
        // what the registry says about "start with Windows" is the truth, not what was stored
        cx.spawn(async move |this, cx| {
            if let Some(on) = crate::blocking::run("hypersnip-autostart-read", autostart::is_on).await {
                let _ = this.update(cx, |_, cx| {
                    if cx.global::<Settings>().start_with_windows != on {
                        cx.update_global::<Settings, _>(|s, _| s.start_with_windows = on);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        let mut view = SettingsView { projects: Vec::new(), checked: Vec::new(), missing: Vec::new(), new_project, project_note: None, picking: false, folder, pattern, number: 1, pictures: None, capturing: false, focus: cx.focus_handle(), save_gen: 0, glass: Glass::default(), glass_wanted: false, glass_applied: false, _subs: subs };
        view.start_glass(hwnd, look.glass, look.palette.dark, window, cx);
        view.sync_projects(window, cx);
        view
    }

    /// The look on the window: rustyfiles' material, or the transparent window with its veil once the glass is drawn.
    fn apply_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rf = look::current_rf(cx);
        let base = look::current(cx);
        let shown = self.glass.shown() && base.glass;
        if self.glass_applied && !shown {
            // "Transparent" turns on an accent policy the Mica calls don't turn off: clear it first
            window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        }
        self.glass_applied = shown;
        let next = if shown { look::over_glass(base, rf.hg[4], rf.theme == look::rf_settings::ThemePref::Black) } else { base };
        look::apply(&next, &rf, window, cx);
        cx.notify();
    }

    /// The look in force for painting: over a running glass the washes are see-through.
    fn painted_look(&self, cx: &App) -> Look {
        let base = look::current(cx);
        if self.glass_applied {
            let rf = look::current_rf(cx);
            look::over_glass(base, rf.hg[4], rf.theme == look::rf_settings::ThemePref::Black)
        } else {
            base
        }
    }

    /// Starts the glass, or stops it, as rustyfiles' backdrop now asks.
    fn sync_glass(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let look = look::current(cx);
        if look.glass == self.glass_wanted {
            return;
        }
        let hwnd = crate::shot::hwnd_of(window);
        self.glass.stop();
        self.start_glass(hwnd, look.glass, look.palette.dark, window, cx);
    }

    fn start_glass(&mut self, hwnd: isize, wanted: bool, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.glass_wanted = wanted;
        if !wanted || !Glass::AVAILABLE {
            return;
        }
        if !self.glass.start(hwnd, dark) {
            log::warn!("HyperGlass did not start on the settings window: {}", self.glass.failure().unwrap_or_default());
            return;
        }
        // the engine reports from its own thread: asked every 50 ms until it has drawn, then every 500 ms (a glass lost later, as
        // to a removed graphics device, puts Mica back)
        let generation = self.glass.generation();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(shown) = this.update(cx, |t, _| t.glass.shown()) else { break };
                cx.background_executor().timer(Duration::from_millis(if shown { 500 } else { 50 })).await;
                let Ok(go_on) = this.update_in(cx, |t, window, cx| match t.glass.poll(generation) {
                    Poll::Stop => false,
                    Poll::Starting => true,
                    Poll::Running { first } => {
                        if first {
                            t.apply_look(window, cx);
                        }
                        true
                    }
                    Poll::Failed => {
                        t.apply_look(window, cx);
                        false
                    }
                }) else {
                    break;
                };
                if !go_on {
                    break;
                }
            }
        })
        .detach();
    }

    /// Changes the global settings and writes them a moment later.
    fn change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        cx.update_global::<Settings, _>(|s, _| f(s));
        cx.notify();
        self.save_gen += 1;
        let generation = self.save_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let Ok(current) = this.update(cx, |t, cx| (t.save_gen == generation).then(|| cx.global::<Settings>().clone())) else { return };
            if let Some(s) = current
                && let Err(e) = cx.background_executor().spawn(async move { settings::save(&s) }).await
            {
                log::warn!("the settings could not be written: {e}");
            }
        })
        .detach();
    }

    /// The sub folder field with its insert menu and, under them, the folder the next snip goes to.
    fn pattern_field(&self, s: &Settings, look: &Look, cx: &mut Context<Self>) -> impl IntoElement {
        let now = crate::snip::save::local_time();
        let sub = pattern::expand(s.sub_pattern(), &now, &pattern::vars(&now, self.number));
        // the whole path, as it will be written: a relative save folder shows where it really leads
        let chosen = s.project().map_or(&s.save_dir, |p| &p.folder);
        let base = if chosen.is_empty() { self.pictures.clone() } else { std::path::absolute(chosen).ok() };
        let next = base.map_or_else(|| sub.clone(), |b| b.join(&sub));
        let view = cx.entity().downgrade();
        let insert = Button::new("sub-folder-insert").label(text::insert()).dropdown_menu(move |menu, window, cx| {
            let groups: [(&str, &[&str]); 4] = [
                (text::date_and_time(), &pattern::DATE),
                (text::incremental(), &pattern::NUMBERS),
                (text::random(), &pattern::RANDOM),
                (text::computer(), &pattern::COMPUTER),
            ];
            groups.into_iter().fold(menu, |menu, (name, tokens)| {
                let view = view.clone();
                menu.submenu(name, window, cx, move |menu, _, _| {
                    tokens.iter().fold(menu, |menu, &token| {
                        let view = view.clone();
                        menu.item(PopupMenuItem::new(format!("{token} - {}", text::pattern_part(token))).on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| this.insert_part(token, window, cx));
                        }))
                    })
                })
            })
        });
        v_flex()
            .w(px(240.))
            .gap(px(4.))
            .child(h_flex().gap(px(6.)).child(div().flex_1().child(Input::new(&self.pattern))).child(insert))
            .child(div().text_xs().text_color(look.palette.text_secondary).child(text::example_folder(&next.to_string_lossy())))
    }

    /// A row for each project, and a look at their folders when one is new. The fields of projects that stay are kept, with what is
    /// being typed into them.
    fn sync_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let projects = cx.global::<Settings>().projects.clone();
        if !projects.iter().map(|p| &p.name).eq(self.projects.iter().map(|r| &r.name)) {
            let mut old = std::mem::take(&mut self.projects);
            self.projects = projects
                .iter()
                .map(|p| match old.iter().position(|r| r.name == p.name) {
                    Some(i) => old.swap_remove(i),
                    None => project_row(&p.name, window, cx),
                })
                .collect();
        }
        if projects != self.checked {
            self.checked = projects.clone();
            self.check_folders(projects, cx);
        }
    }

    /// Asks whether the folders are there, each on a thread of its own: a dead network drive holds back only its own mark.
    fn check_folders(&mut self, projects: Vec<Project>, cx: &mut Context<Self>) {
        for project in projects {
            let asked = project.clone();
            let answer = crate::blocking::run("hypersnip-folder-check", move || asked.missing());
            cx.spawn(async move |this, cx| {
                let Some(missing) = answer.await else { return };
                let _ = this.update(cx, |t, cx| {
                    t.missing.retain(|p| *p != project);
                    if missing {
                        t.missing.push(project);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// The name typed into a project's field is taken over, or the field goes back to the old one and the reason is said.
    fn rename_project(&mut self, input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.projects.iter().position(|r| r.input == *input) else { return };
        let own = self.projects[row].name.clone();
        let typed = input.read(cx).value().to_string();
        if typed == own {
            return;
        }
        let shown = match settings::check_name(&cx.global::<Settings>().projects, &typed, Some(&own)) {
            Ok(name) => {
                self.project_note = None;
                self.projects[row].name = name.clone();
                let to = name.clone();
                self.change(cx, move |s| s.rename_project(&own, to));
                name
            }
            Err(e) => {
                self.project_note = Some((true, text::project_name_error(e, &typed)));
                own
            }
        };
        input.update(cx, |i, cx| i.set_value(shown, window, cx));
        cx.notify();
    }

    fn add_project(&mut self, cx: &mut Context<Self>) {
        let typed = self.new_project.read(cx).value().to_string();
        match settings::check_name(&cx.global::<Settings>().projects, &typed, None) {
            Ok(name) => self.pick_folder(Pick::New(name), cx),
            Err(e) => self.project_note = Some((true, text::project_name_error(e, &typed))),
        }
        cx.notify();
    }

    fn remove_project(&mut self, name: &str, cx: &mut Context<Self>) {
        self.change(cx, |s| s.remove_project(name));
        self.project_note = Some((false, text::project_removed(name)));
    }

    /// Opens Windows' folder dialog, and then adds the project or gives it the folder.
    fn pick_folder(&mut self, pick: Pick, cx: &mut Context<Self>) {
        if self.picking {
            return;
        }
        self.picking = true;
        self.project_note = None;
        let start = match &pick {
            Pick::New(_) => None,
            Pick::For(p) => Some(std::path::PathBuf::from(&p.folder)),
        };
        let chosen = crate::blocking::run("hypersnip-folder-dialog", move || crate::win::dialog::pick_folder(start.as_deref()));
        let window = cx.windows().into_iter().find(|w| w.downcast::<SettingsView>().is_some());
        cx.spawn(async move |this, cx| {
            let folder = chosen.await.flatten();
            let added = this.update(cx, |t, cx| {
                t.picking = false;
                t.folder_picked(pick, folder?.to_string_lossy().into_owned(), cx)
            });
            if let (Ok(Some(input)), Some(window)) = (added, window) {
                let _ = window.update(cx, |_, window, cx| input.update(cx, |i, cx| i.set_value("", window, cx)));
            }
        })
        .detach();
    }

    /// Gives the field to empty when a project was added.
    fn folder_picked(&mut self, pick: Pick, folder: String, cx: &mut Context<Self>) -> Option<Entity<InputState>> {
        cx.notify();
        match pick {
            // (the name was free when the dialog opened; the projects may have changed since)
            Pick::New(name) => match settings::check_name(&cx.global::<Settings>().projects, &name, None) {
                Ok(name) => {
                    self.project_note = Some((false, text::project_added(&name)));
                    self.change(cx, |s| s.projects.push(Project { name, folder }));
                    Some(self.new_project.clone())
                }
                Err(e) => {
                    self.project_note = Some((true, text::project_name_error(e, &name)));
                    None
                }
            },
            Pick::For(old) => {
                let new = Project { folder, ..old };
                // (the same folder again, made anew meanwhile: it is not looked at as a change)
                self.missing.retain(|p| *p != new);
                self.change(cx, |s| {
                    if let Some(p) = s.projects.iter_mut().find(|p| p.name == new.name) {
                        *p = new;
                    }
                });
                None
            }
        }
    }

    /// The projects: a row for each, and one to add another.
    fn projects_section(&self, s: &Settings, look: &Look, cx: &mut Context<Self>) -> Div {
        let p = &look.palette;
        let (hover, pressed) = (p.hover, p.pressed);
        let icon = |id: (&'static str, usize), icon: IconName, tip: &'static str| {
            div()
                .id(id)
                .size(px(30.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .active(move |s| s.bg(pressed))
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx))
                .child(Icon::new(icon).size(px(16.)))
        };
        let rows: Vec<Div> = self
            .projects
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let project = s.projects.iter().find(|p| p.name == row.name)?.clone();
                let missing = self.missing.contains(&project);
                let folder = if missing { text::missing(&project.folder) } else { project.folder.clone() };
                let whole: SharedString = folder.clone().into();
                let name = project.name.clone();
                Some(
                    h_flex()
                        .gap(px(8.))
                        .child(div().w(px(150.)).flex_shrink_0().child(Input::new(&row.input)))
                        .child(
                            div()
                                .id(("project-folder", i))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(if missing { p.danger } else { p.text_secondary })
                                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(whole.clone()).build(w, cx))
                                .child(folder),
                        )
                        .child(icon(("project-pick", i), IconName::FolderOpen, text::choose_folder()).on_click(cx.listener(move |this, _, _, cx| this.pick_folder(Pick::For(project.clone()), cx))))
                        .child(icon(("project-remove", i), IconName::Trash, text::remove_project()).on_click(cx.listener(move |this, _, _, cx| this.remove_project(&name, cx)))),
                )
            })
            .collect();
        let any = !rows.is_empty();
        v_flex()
            .w_full()
            .gap(px(8.))
            .p(px(14.))
            .rounded(px(8.))
            .bg(p.hover)
            .border_1()
            .border_color(p.border)
            .child(
                v_flex()
                    .gap(px(2.))
                    .child(div().font_weight(FontWeight::MEDIUM).child(text::projects()))
                    .child(div().text_size(px(12.)).text_color(p.text_secondary).child(text::projects_hint())),
            )
            .children(rows)
            .child(
                h_flex()
                    .gap(px(8.))
                    .when(any, |d| d.pt(px(10.)).border_t_1().border_color(p.divider))
                    .child(div().flex_1().min_w_0().child(Input::new(&self.new_project)))
                    .child(chip("project-add", text::add_project(), false, look).flex_shrink_0().on_click(cx.listener(|this, _, _, cx| this.add_project(cx)))),
            )
            .children(self.project_note.as_ref().map(|(bad, note)| div().text_size(px(12.)).text_color(if *bad { p.danger } else { p.text_secondary }).child(note.clone())))
    }

    /// Puts a part of the pattern where the field's cursor is.
    fn insert_part(&mut self, token: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.pattern.update(cx, |input, cx| {
            input.insert(token, window, cx);
            input.value().trim().to_string()
        });
        self.change(cx, |s| s.sub_folder = value);
    }

    fn set_autostart(&mut self, on: bool, cx: &mut Context<Self>) {
        let exe = std::env::current_exe().unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let done = crate::blocking::run("hypersnip-autostart", move || autostart::set(on, &exe) && autostart::is_on() == on).await;
            let _ = this.update(cx, |t, cx| {
                // (the switch shows what the registry now says)
                let actual = if done == Some(true) { on } else { !on };
                t.change(cx, |s| s.start_with_windows = actual);
            });
        })
        .detach();
    }

    fn apply_captured(&mut self, hotkey: Hotkey, cx: &mut Context<Self>) {
        let text = hotkey.text();
        // (a letter alone would take that letter away from typing: it is not a hotkey, and the field keeps waiting)
        if Hotkey::parse(&text).is_none() {
            return;
        }
        self.capturing = false;
        self.change(cx, |s| s.hotkey = text);
        crate::hotkey_changed(cx);
    }

    fn start_capturing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.capturing = true;
        self.focus.focus(window, cx);
        hotkey_host::clear_polled_keys();
        cx.notify();
        // GPUI on Windows does not emit KeyDownEvent for PrintScreen, ScrollLock, or Pause, so poll them while capturing.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                let keep_going = this.update(cx, |this, cx| {
                    if !this.capturing {
                        return false;
                    }
                    if let Some(hotkey) = hotkey_host::poll_hotkey() {
                        this.apply_captured(hotkey, cx);
                        return false;
                    }
                    true
                });
                if !matches!(keep_going, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn key_pressed(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        if !self.capturing {
            return;
        }
        cx.stop_propagation();
        let k = &ev.keystroke;
        if k.key == "escape" {
            self.capturing = false;
            cx.notify();
            return;
        }
        let Some(vk) = hotkey::vk_from_key_name(&k.key) else { return };
        let mut mods = 0;
        for (on, bit) in [(k.modifiers.control, hotkey::CTRL), (k.modifiers.alt, hotkey::ALT), (k.modifiers.shift, hotkey::SHIFT), (k.modifiers.platform, hotkey::WIN)] {
            if on {
                mods |= bit;
            }
        }
        self.apply_captured(Hotkey { mods, vk }, cx);
    }
}

fn project_row(name: &str, window: &mut Window, cx: &mut Context<SettingsView>) -> ProjectRow {
    let input = cx.new(|cx| InputState::new(window, cx));
    input.update(cx, |s, cx| s.set_value(name.to_string(), window, cx));
    // (when the typing is over, not at each key: half a name could be another project's)
    let sub = cx.subscribe_in(&input, window, |this, input, ev: &InputEvent, window, cx| {
        if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
            this.rename_project(input, window, cx);
        }
    });
    ProjectRow { name: name.to_string(), input, _sub: sub }
}

/// A switch, 40 by 22.
fn switch(id: &'static str, on: bool, look: &Look, cx: &mut Context<SettingsView>, flip: impl Fn(&mut SettingsView, &mut Context<SettingsView>) + 'static) -> impl IntoElement {
    let p = &look.palette;
    let (track, knob) = if on { (p.accent, p.accent_text) } else { (p.border, p.text_secondary) };
    div()
        .id(id)
        .w(px(40.))
        .h(px(22.))
        .flex_shrink_0()
        .rounded_full()
        .bg(track)
        .cursor_pointer()
        .child(div().absolute().top(px(3.)).left(px(if on { 21. } else { 3. })).size(px(16.)).rounded_full().bg(knob))
        .on_click(cx.listener(move |this, _, _, cx| flip(this, cx)))
}

/// A button-like chip.
fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool, look: &Look) -> Stateful<Div> {
    let p = &look.palette;
    let (hover, pressed) = (p.hover, p.pressed);
    div()
        .id(id)
        .h(px(30.))
        .px(px(12.))
        .flex()
        .items_center()
        .rounded(px(7.))
        .cursor_pointer()
        .when(on, |d| d.bg(p.accent).text_color(p.accent_text))
        .when(!on, |d| d.bg(p.tile_bg).hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed)))
        .child(label.into())
}

/// One row of the window: what it is, a line of explanation, and its control on the right. A control too wide for the room
/// beside the text (a row of choices, in a narrow window) goes under it, at the right, instead of squeezing the text into a
/// column one word wide (the user, 2026-12-24: the GIF length's five choices left its explanation one word per line).
fn row(label: &'static str, hint: Option<&'static str>, look: &Look, control: impl IntoElement) -> Div {
    let p = &look.palette;
    h_flex()
        .w_full()
        .flex_wrap()
        .gap_x(px(16.))
        .gap_y(px(10.))
        .items_center()
        .justify_between()
        .p(px(14.))
        .rounded(px(8.))
        // a see-through wash and a hairline, as rustyfiles' Settings cards: the glass (or Mica) shows through instead of a solid slab
        .bg(p.hover)
        .border_1()
        .border_color(p.border)
        .child(
            v_flex()
                .flex_1()
                .min_w(px(220.))
                .gap(px(2.))
                .child(div().font_weight(FontWeight::MEDIUM).child(label))
                .children(hint.map(|h| div().text_size(px(12.)).text_color(p.text_secondary).child(h))),
        )
        .child(div().ml_auto().max_w_full().child(control))
}

impl Render for SettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = self.painted_look(cx);
        let p = look.palette;
        let s = cx.global::<Settings>().clone();
        let registered = crate::hotkey_registered(cx);

        let formats = h_flex().flex_wrap().justify_end().gap(px(6.)).children(Format::ALL.into_iter().map(|f| {
            chip(("format", f as usize), f.label(), s.format == f, &look).on_click(cx.listener(move |this, _, _, cx| this.change(cx, |s| s.format = f)))
        }));
        let afters = h_flex().flex_wrap().justify_end().gap(px(6.)).children(AfterSnip::ALL.into_iter().map(|a| {
            chip(("after", a as usize), text::after_snip_label(a), s.after_snip == a, &look).on_click(cx.listener(move |this, _, _, cx| this.change(cx, |s| s.after_snip = a)))
        }));
        let step = |id: &'static str, label: &'static str, delta: i32| {
            chip(id, label, false, &look).on_click(cx.listener(move |this, _, _, cx| {
                this.change(cx, |s| s.quality = (i32::from(s.quality) + delta).clamp(1, 100) as u8);
            }))
        };
        let quality = h_flex().gap(px(6.)).items_center().child(step("q-down", "−", -5)).child(div().w(px(34.)).flex().justify_center().child(s.quality.to_string())).child(step("q-up", "+", 5));

        let hotkey_label: SharedString = if self.capturing {
            text::hotkey_prompt().into()
        } else if s.hotkey.is_empty() {
            text::hotkey_none().into()
        } else {
            s.hotkey.clone().into()
        };
        let capturing = self.capturing;
        let print_screen = Hotkey::parse(&s.hotkey).is_some_and(|h| h.vk == hotkey::VK_SNAPSHOT);
        let focus = self.focus.clone();
        let hotkey_field = h_flex()
            .gap(px(6.))
            .items_center()
            .child(
                chip("hotkey", hotkey_label, capturing, &look)
                    .track_focus(&focus)
                    .min_w(px(120.))
                    .justify_center()
                    .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| this.key_pressed(ev, cx)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_capturing(window, cx);
                    })),
            )
            // Print Screen reaches the field only through polling (Windows hands programs only its release): the button picks it too
            .when(capturing, |d| {
                d.child(chip("hotkey-prtsc", text::print_screen(), false, &look)
                    // (the window's own mouse-down ends the wait, which would take this button away before its click)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| {
                    this.capturing = false;
                    this.change(cx, |s| s.hotkey = Hotkey { mods: 0, vk: hotkey::VK_SNAPSHOT }.text());
                    crate::hotkey_changed(cx);
                })))
            })
            .when(print_screen && !capturing, |d| {
                d.child(chip("hotkey-winsetting", text::windows_setting(), false, &look).on_click(cx.listener(|_, _, _, cx| {
                    cx.open_url("ms-settings:easeofaccess-keyboard");
                })))
            })
            .when(!s.hotkey.is_empty() && !capturing, |d| {
                d.child(chip("hotkey-clear", text::clear(), false, &look).on_click(cx.listener(|this, _, _, cx| {
                    this.change(cx, |s| s.hotkey.clear());
                    // (starting with Windows is for holding a hotkey: with none, the entry goes too)
                    if cx.global::<Settings>().start_with_windows {
                        this.set_autostart(false, cx);
                    }
                    crate::hotkey_changed(cx);
                })))
            });

        let delays = h_flex().flex_wrap().justify_end().gap(px(6.)).children(DELAYS.into_iter().map(|n| {
            chip(("delay", n as usize), text::seconds(n), false, &look).on_click(cx.listener(move |_, _, window, cx| {
                // (the window steps aside, or it would be in the picture)
                window.minimize_window();
                crate::shot::start_after(Duration::from_secs(u64::from(n)), cx);
            }))
        }));

        v_flex()
            .size_full()
            .bg(p.window_bg)
            .text_color(p.text)
            .text_sm()
            .child(TitleBar::new().bg(p.titlebar_bg).border_color(p.divider).child(div().px(px(12.)).font_weight(FontWeight::MEDIUM).child(text::settings_title())))
            .child(
                v_flex()
                    // (the rows scroll when the window is kept small or every row is shown: a hotkey, JPEG)
                    .id("rows")
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .p(px(16.))
                    .gap(px(10.))
                    .bg(p.content_bg)
                    .child(row(text::save_folder(), Some(text::save_folder_hint()), &look, div().w(px(240.)).child(Input::new(&self.folder))))
                    .child(self.projects_section(&s, &look, cx))
                    .child(row(
                        text::sub_folders(),
                        Some(text::sub_folders_hint()),
                        &look,
                        switch("sub_folder_on", s.sub_folder_on, &look, cx, |this, cx| this.change(cx, |s| s.sub_folder_on = !s.sub_folder_on)),
                    ))
                    .when(s.sub_folder_on, |d| d.child(row(text::sub_folder_pattern(), None, &look, self.pattern_field(&s, &look, cx))))
                    .child(row(
                        text::autosave(),
                        Some(text::autosave_hint()),
                        &look,
                        switch("autosave", s.autosave, &look, cx, |this, cx| this.change(cx, |s| s.autosave = !s.autosave)),
                    ))
                    .child(row(
                        text::open_after_save(),
                        Some(text::open_after_save_hint()),
                        &look,
                        switch("open_after_save", s.open_after_save, &look, cx, |this, cx| this.change(cx, |s| s.open_after_save = !s.open_after_save)),
                    ))
                    .child(row(
                        text::instant(),
                        Some(text::instant_hint()),
                        &look,
                        switch("instant", s.instant, &look, cx, |this, cx| this.change(cx, |s| s.instant = !s.instant)),
                    ))
                    .child(row(
                        text::snip_loupe(),
                        Some(text::snip_loupe_hint()),
                        &look,
                        switch("snip_loupe", s.snip_loupe, &look, cx, |this, cx| this.change(cx, |s| s.snip_loupe = !s.snip_loupe)),
                    ))
                    .child(row(
                        text::sound(),
                        Some(text::sound_hint()),
                        &look,
                        switch("sound", s.sound, &look, cx, |this, cx| this.change(cx, |s| s.sound = !s.sound)),
                    ))
                    .child(row(
                        text::gif_length(),
                        Some(text::gif_length_hint()),
                        &look,
                        h_flex().flex_wrap().justify_end().gap(px(6.)).children(crate::snip::gif::LENGTHS.into_iter().map(|n| {
                            chip(("gif-length", n as usize), text::seconds(u32::from(n)), s.gif_seconds == n, &look)
                                .on_click(cx.listener(move |this, _, _, cx| this.change(cx, |s| s.gif_seconds = n)))
                        })),
                    ))
                    .child(row(
                        text::auto_ocr(),
                        Some(text::auto_ocr_hint()),
                        &look,
                        switch("auto_ocr", s.auto_ocr, &look, cx, |this, cx| this.change(cx, |s| s.auto_ocr = !s.auto_ocr)),
                    ))
                    .child(row(
                        text::pin_borderless(),
                        Some(text::pin_borderless_hint()),
                        &look,
                        switch("pin_borderless", s.pin_borderless, &look, cx, |this, cx| this.change(cx, |s| s.pin_borderless = !s.pin_borderless)),
                    ))
                    .child(row(
                        text::markdown(),
                        Some(text::markdown_hint()),
                        &look,
                        switch("markdown", s.markdown, &look, cx, |this, cx| this.change(cx, |s| s.markdown = !s.markdown)),
                    ))
                    .child(row(
                        text::after_snip(),
                        Some(if s.after_snip == AfterSnip::Windows { text::after_snip_windows_hint() } else { text::after_snip_hint() }),
                        &look,
                        afters,
                    ))
                    .child(row(text::picture_format(), (s.format == Format::Webp).then(text::webp_note), &look, formats))
                    .when(s.format == Format::Jpeg, |d| d.child(row(text::jpeg_quality(), None, &look, quality)))
                    .child(row(
                        text::copy_file(),
                        Some(text::copy_file_hint()),
                        &look,
                        switch("copy_file", s.copy_file, &look, cx, |this, cx| this.change(cx, |s| s.copy_file = !s.copy_file)),
                    ))
                    .child(row(
                        text::hotkey(),
                        Some(if !s.hotkey.is_empty() && !registered && !capturing {
                            text::hotkey_taken()
                        } else if print_screen && !capturing {
                            text::hotkey_print_screen_hint()
                        } else {
                            text::hotkey_hint()
                        }),
                        &look,
                        hotkey_field,
                    ))
                    // (starting with Windows is for holding the hotkey: with none there is nothing to start)
                    .when(!s.hotkey.is_empty(), |d| {
                        d.child(row(
                            text::autostart(),
                            Some(text::autostart_hint()),
                            &look,
                            switch("autostart", s.start_with_windows, &look, cx, |this, cx| {
                                let on = !cx.global::<Settings>().start_with_windows;
                                this.set_autostart(on, cx);
                            }),
                        ))
                    })
                    .child(row(text::snip_after(), Some(text::snip_after_hint()), &look, delays)),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                // a click elsewhere ends the wait for a shortcut
                if this.capturing {
                    this.capturing = false;
                    cx.notify();
                }
            }))
    }
}

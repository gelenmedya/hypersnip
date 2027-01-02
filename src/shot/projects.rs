//! The list of projects under the toolbar: which folder saved files go to. It belongs to the phase in which a region is chosen; the
//! overlay of the toolbar's monitor draws it, as it draws the panels of the annotation bar.
//!
//! A press on the list, or one beside it that closes it, is used up together with its release ([`State::used_up`]): in the window and
//! screen modes a release alone takes what is under the pointer.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{State, plan, toolbar};
use crate::settings::{Project, Settings};
use crate::snip::geom;
use crate::text;

/// The list while it is open.
pub struct ProjectList {
    /// Tells an answer about a folder that belongs to an earlier opening from one of this.
    id: u64,
    /// The normal save folder, for "No project", once it is known.
    normal: Option<PathBuf>,
    /// Those whose folder was found missing so far.
    missing: Vec<Project>,
    scroll: ScrollHandle,
}

impl State {
    /// Closes the list; whether it was open.
    pub fn close_projects(&mut self) -> bool {
        self.projects.take().is_some()
    }

    /// A button goes down on the picture: with the list open it closes the list and is nothing else.
    pub fn press_beside_projects(&mut self) -> bool {
        self.used_up = self.close_projects();
        self.used_up
    }
}

/// The toolbar's project button: opens the list, or closes it.
pub fn toggle(state: &Entity<State>, cx: &mut App) {
    if state.update(cx, |s, cx| {
        cx.notify();
        s.close_projects()
    }) {
        return;
    }
    let settings = cx.try_global::<Settings>().cloned().unwrap_or_default();
    static OPENED: AtomicU64 = AtomicU64::new(0);
    let id = OPENED.fetch_add(1, Ordering::Relaxed);
    let scroll = ScrollHandle::new();
    if let Some(ix) = settings.projects.iter().position(|p| p.name == settings.active_project) {
        // (after "No project" and the rule)
        scroll.scroll_to_item(ix + 2);
    }
    state.update(cx, |s, _| s.projects = Some(ProjectList { id, normal: None, missing: Vec::new(), scroll }));
    // The list stands at once; what the disk and the shell say comes later. A thread for each folder: one dead network drive holds
    // back neither the list nor the other marks.
    for project in settings.projects.clone() {
        let asked = project.clone();
        let missing = crate::blocking::run("hypersnip-folder-check", move || asked.missing());
        answer(state, id, missing, cx, move |list, missing| {
            if missing {
                list.missing.push(project);
            }
        });
    }
    let normal = crate::blocking::run("hypersnip-folder-read", move || settings.normal_folder());
    answer(state, id, normal, cx, |list, normal| list.normal = normal);
}

/// Hands `asked`'s answer to the list `id`, if it is still open then.
fn answer<T: 'static>(state: &Entity<State>, id: u64, asked: impl Future<Output = Option<T>> + 'static, cx: &mut App, put: impl FnOnce(&mut ProjectList, T) + 'static) {
    let state = state.downgrade();
    cx.spawn(async move |cx| {
        let Some(got) = asked.await else { return };
        let _ = state.update(cx, |s, cx| {
            if let Some(list) = s.projects.as_mut().filter(|l| l.id == id) {
                put(list, got);
                cx.notify();
            }
        });
    })
    .detach();
}

/// Makes the project `name` the active one (empty: none) and closes the list. A `--snip` process that is cancelled right after this
/// waits for the write.
pub fn choose(state: &Entity<State>, name: String, cx: &mut App) {
    super::work_begin();
    let written = crate::settings::write_update(cx, |s| s.active_project = name);
    cx.spawn(async move |cx| {
        written.await;
        cx.update(super::work_end);
    })
    .detach();
    state.update(cx, |s, cx| {
        s.close_projects();
        cx.notify();
    });
}

/// Where the list stands on the toolbar's monitor, in device pixels.
pub fn place(st: &State, settings: &Settings, cx: &App) -> crate::rect::Rect {
    let m = st.model.monitors()[st.toolbar_on];
    let bar = plan::toolbar_rect(&m, plan::toolbar_width(toolbar::labels_width(cx), true));
    plan::projects_rect(&bar, &m, settings.projects.len())
}

/// The open list for the overlay of monitor `ix`, and its place in it.
pub fn element(state: &Entity<State>, ix: usize, cx: &App) -> Option<(Stateful<Div>, Bounds<Pixels>)> {
    let st = state.read(cx);
    let list = st.projects.as_ref().filter(|_| st.toolbar_on == ix)?;
    let settings = cx.try_global::<Settings>().filter(|s| !s.projects.is_empty())?;
    let (x, y, w, h) = geom::to_local(&st.model.monitors()[ix], place(st, settings, cx));
    let at = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
    let (theme, _) = super::bar::look_of(cx);
    let c = super::bar::Colors::of(&theme);
    let entry = |ix: usize, name: String, label: SharedString, folder: String, missing: bool| {
        let active = settings.active_project == name;
        let (hover, pressed) = (c.hover, c.pressed);
        let state = state.clone();
        div()
            .id(("project", ix))
            .h(px(plan::PROJECT_ROW_H))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(9.))
            .px(px(10.))
            .rounded(px(7.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(pressed))
            .child(div().size(px(16.)).flex_shrink_0().when(active, |d| d.child(Icon::new(IconName::Check).size(px(16.)).text_color(c.accent))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().when(active, |d| d.text_color(c.accent).font_weight(FontWeight::SEMIBOLD)).child(label))
                    .child(div().truncate().text_size(px(12.)).text_color(if missing { theme.palette.danger } else { c.secondary }).child(if missing { text::missing(&folder) } else { folder })),
            )
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                state.update(cx, |s, _| s.used_up = true);
                let (state, name) = (state.clone(), name.clone());
                cx.defer(move |cx| choose(&state, name, cx));
            })
    };
    let normal = list.normal.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let projects = settings.projects.iter().enumerate().map(|(i, p)| entry(i + 1, p.name.clone(), p.name.clone().into(), p.folder.clone(), list.missing.contains(p)));
    let on_list = state.clone();
    let card = div()
        .id("project-list")
        .absolute()
        .left(at.origin.x)
        .top(at.origin.y)
        .w(at.size.width)
        .h(at.size.height)
        .flex()
        .flex_col()
        .p(px(plan::PROJECTS_PAD))
        .rounded(px(10.))
        .bg(Hsla { a: 1.0, ..theme.palette.card_bg })
        .text_color(c.text)
        .text_size(px(13.))
        .shadow_md()
        .cursor_default()
        .overflow_y_scroll()
        .track_scroll(&list.scroll)
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            on_list.update(cx, |s, _| s.used_up = true);
        })
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(entry(0, String::new(), text::no_project().into(), normal, false))
        .child(div().h(px(1.)).flex_shrink_0().mx(px(6.)).my(px((plan::PROJECTS_RULE_H - 1.) / 2.)).bg(c.separator))
        .children(projects);
    Some((card, at))
}

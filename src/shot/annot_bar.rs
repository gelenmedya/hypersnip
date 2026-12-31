//! Compact annotation toolbar with expandable colour and stroke-size menus.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::State;
use super::annotate::hsla_of;
use super::bar::{self, Colors, PopupGlass};
use crate::annot::model::{CensorMode, Color, STANDARD, Tool};
use crate::text;

/// What a button of the bar does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarAction {
    Tool(Tool),
    Colour(Color),
    Size(usize),
    Censor(CensorMode),
    ToggleConnectSteps,
    Undo,
    Redo,
    Copy,
    Save,
    SaveAs,
    Pin,
    Ocr,
    Close,
}

fn tool_icon(t: Tool) -> IconName {
    match t {
        Tool::Select => IconName::MousePointer2,
        Tool::Arrow => IconName::ArrowUpRight,
        Tool::Line => IconName::Minus,
        Tool::Rect => IconName::Square,
        Tool::Ellipse => IconName::Circle,
        Tool::Text => IconName::Type,
        Tool::Pencil => IconName::Pencil,
        Tool::Marker => IconName::Highlighter,
        Tool::Number => IconName::Hash,
        Tool::Censor => IconName::EyeOff,
        Tool::Spotlight => IconName::Lightbulb,
        Tool::Crop => IconName::Crop,
        Tool::Picker => IconName::Pipette,
    }
}

fn censor_icon(m: CensorMode) -> IconName {
    match m {
        CensorMode::Pixelate => IconName::Grid3x3,
        CensorMode::Blur => IconName::Droplet,
        CensorMode::Solid => IconName::PaintBucket,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu { Colour, Size, Save }

pub struct AnnotBarView {
    menu: Option<Menu>,
    menu_anchor: f32,
    menu_only: bool,
    base: crate::rect::Rect,
    monitor: crate::snip::geom::Monitor,
    state: Entity<State>,
    hwnd: isize,
    popup: PopupGlass,
    _watch: Option<Task<()>>,
    _sub: Subscription,
}

struct MenuHost(WindowHandle<AnnotBarView>);
impl Global for MenuHost {}

pub(super) fn close_menu(cx: &mut App) {
    if cx.has_global::<MenuHost>() {
        let host = cx.remove_global::<MenuHost>();
        let _ = host.0.update(cx, |_, window, _| window.remove_window());
    }
}

impl AnnotBarView {
    pub fn new(state: Entity<State>, window: &mut Window, base: crate::rect::Rect, monitor: crate::snip::geom::Monitor, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&state, |this, state, cx| {
            if this.menu_only { cx.notify(); return; }
            let Some(a) = state.read(cx).annot.as_ref() else { return };
            let extra = match a.doc.tool { Tool::Censor => 99., Tool::Number => 39., _ => 0. };
            let next = super::plan::annot_bar_rect_width(&a.doc.sel, &this.monitor, super::plan::ANNOT_BAR_W + extra);
            if next != this.base {
                this.base = next;
                let rect = next;
                this.menu = None;
                cx.defer(close_menu);
                let hwnd = this.hwnd;
                cx.spawn(async move |_, _| { crate::snip::place::place_small(hwnd, rect); }).detach();
            }
            cx.notify();
        });
        let hwnd = super::hwnd_of(window);
        AnnotBarView { menu: None, menu_anchor: 0., menu_only: false, base, monitor, state, hwnd, popup: PopupGlass::none(), _watch: None, _sub: sub }
    }

    fn set_menu(&mut self, menu: Option<Menu>, cx: &mut Context<Self>) {
        self.menu = menu;
        let (base, monitor, state, anchor) = (self.base, self.monitor, self.state.clone(), self.menu_anchor);
        cx.defer(move |cx| {
            close_menu(cx);
            let Some(which) = menu else { return };
            if !cx.has_global::<super::Session>() { return; }
            let width = match which {
                Menu::Colour => (STANDARD.len() as f32 + 2.) * 25. + 20.,
                Menu::Size => 122.,
                Menu::Save => 240.,
            };
            let scale = monitor.scale.max(1.);
            let w = ((width * scale).round() as i32).min(monitor.rect.width());
            let h = (48. * scale).round() as i32;
            let gap = (5. * scale).round() as i32;
            let x = (base.left + (anchor * scale).round() as i32 - w / 2).clamp(monitor.rect.left, monitor.rect.right - w);
            let y = if base.bottom + gap + h <= monitor.rect.bottom { base.bottom + gap } else { (base.top - gap - h).max(monitor.rect.top) };
            let rect = crate::rect::Rect::new(x, y, x + w, y + h);
            let infos = crate::win::monitors::list();
            let (x,y,w,h) = crate::win::monitors::logical_bounds(rect, scale);
            let opts = super::hidden_popup(x,y,w,h,super::display_of(&monitor,&infos,cx),WindowBackgroundAppearance::Transparent);
            if let Ok(handle) = cx.open_window_sync(opts, move |window,cx| cx.new(|cx| {
                let mut view = Self::new(state,window,rect,monitor,cx);
                view.menu_only = true;
                view.menu = Some(which);
                view
            })) {
                if let Ok(hwnd) = handle.update(cx, |_,window,_| super::hwnd_of(window)) {
                    crate::snip::place::place_small(hwnd,rect);
                }
                cx.set_global(MenuHost(handle));
            }
        });
        cx.notify();
    }

    fn toggle_menu(&mut self, menu: Menu, x: f32, cx: &mut Context<Self>) {
        self.menu_anchor = x;
        self.set_menu(if self.menu == Some(menu) && cx.has_global::<MenuHost>() { None } else { Some(menu) }, cx);
    }

    /// The window has its place and is shown: the glass goes behind it.
    pub fn start_glass(&mut self, cx: &mut Context<Self>) {
        if self.popup.shown() || self._watch.is_some() {
            return;
        }
        self.popup = PopupGlass::start(self.hwnd, &crate::look::current(cx));
        self._watch = Some(bar::watch(cx, |t: &mut AnnotBarView| &mut t.popup));
    }

    /// The window is going.
    pub fn release_glass(&mut self) {
        self._watch = None;
        self.popup.release();
    }
}

/// A button of 32 x 32 with an icon.
#[allow(clippy::too_many_arguments)]
fn icon_button(id: impl Into<ElementId>, icon: IconName, tip: SharedString, on: bool, enabled: bool, c: &Colors, action: BarAction, cx: &mut Context<AnnotBarView>) -> impl IntoElement {
    let (accent, on_accent, hover, pressed) = (c.accent, c.on_accent, c.hover, c.pressed);
    h_flex()
        .id(id)
        .size(px(28.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .when(enabled, |d| d.cursor_pointer())
        .when(!enabled, |d| d.opacity(0.35))
        .when(on, move |d| d.bg(accent).text_color(on_accent))
        .when(!on && enabled, move |d| d.hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed)))
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
        .child(Icon::new(icon).size(px(16.)))
        .when(enabled, |d| d.on_click(cx.listener(move |v, _, _, cx| { if v.menu.is_some() { v.set_menu(None, cx); } cx.defer(move |cx| super::annot_do(action, cx)); })))
}

/// A round colour swatch.
fn swatch(id: impl Into<ElementId>, color: Hsla, rgb: Color, active: bool, tip: SharedString, c: &Colors, cx: &mut Context<AnnotBarView>) -> impl IntoElement {
    let (accent, line) = (c.accent, c.separator);
    div()
        .id(id)
        .size(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .border_2()
        .border_color(if active { accent } else { hsla(0., 0., 0., 0.) })
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
        .child(div().size(px(16.)).rounded_full().bg(color).border_1().border_color(line))
        .on_click(cx.listener(move |v, _, _, cx| { v.set_menu(None, cx); cx.defer(move |cx| super::annot_do(BarAction::Colour(rgb), cx)); }))
}

fn sep(c: &Colors) -> impl IntoElement {
    div().w(px(1.)).h(px(22.)).mx(px(4.)).flex_shrink_0().bg(c.separator)
}

impl Render for AnnotBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (look, surface) = bar::look_of(cx);
        let c = Colors::of(&look);
        let fill = self.popup.fill(&look, surface);
        let (tool, color, custom, size, censor_mode, connect_steps, can_undo, can_redo) = {
            let st = self.state.read(cx);
            match st.annot.as_ref() {
                Some(a) => (a.doc.tool, a.doc.color, a.doc.custom, a.doc.size, a.doc.censor, a.doc.connect_steps, a.doc.can_undo(), a.doc.can_redo()),
                None => (Tool::Select, STANDARD[0], None, 1, CensorMode::Pixelate, false, false, false),
            }
        };
        let accent_rgb = {
            let r: Rgba = c.accent.into();
            Color((r.r * 255.0).round() as u8, (r.g * 255.0).round() as u8, (r.b * 255.0).round() as u8)
        };

        let mut tools = h_flex().gap(px(2.)).items_center();
        for (i, t) in Tool::ALL.into_iter().enumerate() {
            tools = tools.child(icon_button(("annot-tool", i), tool_icon(t), text::tool_tip(t).into(), t == tool, true, &c, BarAction::Tool(t), cx));
        }
        if tool == Tool::Censor {
            tools = tools.child(sep(&c));
            for (i, m) in [CensorMode::Pixelate, CensorMode::Blur, CensorMode::Solid].into_iter().enumerate() {
                tools = tools.child(icon_button(("annot-censor", i), censor_icon(m), text::censor_name(m).into(), m == censor_mode, true, &c, BarAction::Censor(m), cx));
            }
        }
        if tool == Tool::Number {
            tools = tools.child(sep(&c)).child(icon_button("annot-connect-steps", IconName::ArrowUpRight, text::number_connect_tip().into(), connect_steps, true, &c, BarAction::ToggleConnectSteps, cx));
        }

        let mut colours = h_flex().gap(px(1.)).items_center();
        colours = colours.child(swatch("annot-accent", c.accent, accent_rgb, color == accent_rgb, text::accent_colour().into(), &c, cx));
        for (i, s) in STANDARD.into_iter().enumerate() {
            colours = colours.child(swatch(("annot-colour", i), hsla_of(s, 1.0), s, color == s, "".into(), &c, cx));
        }
        if let Some(cu) = custom {
            colours = colours.child(swatch("annot-custom", hsla_of(cu, 1.0), cu, color == cu, text::picked_colour().into(), &c, cx));
        }

        let mut sizes = h_flex().gap(px(2.)).items_center();
        for ix in 0..3usize {
            let on = ix == size;
            let (accent, on_accent, hover) = (c.accent, c.on_accent, c.hover);
            let dot = 4.0 + 3.0 * ix as f32;
            sizes = sizes.child(
                h_flex()
                    .id(("annot-size", ix))
                    .size(px(32.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .when(on, move |d| d.bg(accent))
                    .when(!on, move |d| d.hover(move |s| s.bg(hover)))
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(text::size_name(ix)).build(w, cx))
                    .child(div().size(px(dot)).rounded_full().bg(if on { on_accent } else { c.text }))
                    .on_click(cx.listener(move |v, _, _, cx| { v.set_menu(None, cx); cx.defer(move |cx| super::annot_do(BarAction::Size(ix), cx)); })),
            );
        }

        let actions = h_flex()
            .gap(px(2.))
            .items_center()
            .child(icon_button("annot-undo", IconName::Undo2, text::undo().into(), false, can_undo, &c, BarAction::Undo, cx))
            .child(icon_button("annot-redo", IconName::Redo2, text::redo().into(), false, can_redo, &c, BarAction::Redo, cx))
            .child(sep(&c))
            .child(h_flex().gap(px(0.)).rounded(px(7.)).bg(c.field).items_center().child(icon_button("annot-save", IconName::Save, text::save_tip().into(), false, true, &c, BarAction::Save, cx))
            .child(div().id("annot-save-menu").w(px(16.)).h(px(28.)).flex_shrink_0().flex().items_center().justify_center().cursor_pointer().child("▾").on_click(cx.listener(|v, ev: &ClickEvent, _, cx| v.toggle_menu(Menu::Save, f32::from(ev.position().x) - 14., cx)))))
            .child(icon_button("annot-pin", IconName::Pin, text::pin().into(), false, true, &c, BarAction::Pin, cx))
            .child(icon_button("annot-ocr", IconName::FileText, text::ocr_tip().into(), false, true, &c, BarAction::Ocr, cx))
            .child(icon_button("annot-close", IconName::X, text::close_tip().into(), false, true, &c, BarAction::Close, cx))
            .child(icon_button("annot-copy", IconName::Copy, text::copy().into(), false, true, &c, BarAction::Copy, cx));

        let colour_button = h_flex()
            .id("annot-colour-menu")
            .w(px(44.)).h(px(28.)).flex_shrink_0().gap(px(3.))
            .items_center().justify_center().rounded(px(7.)).bg(c.field).cursor_pointer()
            .child(div().size(px(16.)).rounded_full().bg(hsla_of(color, 1.0)).border_1().border_color(c.separator))
            .child("▾")
            .on_click(cx.listener(|v, ev: &ClickEvent, _, cx| v.toggle_menu(Menu::Colour, f32::from(ev.position().x), cx)));
        let size_button = h_flex()
            .id("annot-size-menu")
            .w(px(44.)).h(px(28.)).flex_shrink_0().gap(px(3.))
            .items_center().justify_center().rounded(px(7.)).bg(c.field).cursor_pointer()
            .child(div().size(px(4.0 + 3.0 * size as f32)).rounded_full().bg(c.text))
            .child("▾")
            .on_click(cx.listener(|v, ev: &ClickEvent, _, cx| v.toggle_menu(Menu::Size, f32::from(ev.position().x), cx)));
        let row = h_flex().h(px(super::plan::ANNOT_BAR_H)).flex_shrink_0().w_full().items_center()
            .gap(px(2.)).child(tools).child(sep(&c))
            .child(colour_button).child(size_button).child(sep(&c))
            .child(actions);
        let root = div().id("annot-bar").size_full().flex().flex_col()
            .font_family(super::ui_font(cx)).text_color(c.text).text_size(px(13.));
        if self.menu_only {
            let panel = h_flex().size_full().px(px(8.)).items_center().justify_center()
                .rounded(px(8.)).border_1().border_color(c.separator).bg(c.field);
            return root.child(match self.menu {
                Some(Menu::Colour) => panel.child(colours),
                Some(Menu::Size) => panel.child(sizes),
                _ => panel.child(h_flex().id("annot-save-as-menu").gap(px(6.)).items_center().cursor_pointer().child(Icon::new(IconName::FolderOpen).size(px(16.))).child(text::save_as_tip()).on_click(cx.listener(|v, _, _, cx| { v.set_menu(None, cx); cx.defer(|cx| super::annot_do(BarAction::SaveAs, cx)); }))),
            });
        }
        root.px(px(8.)).bg(fill).child(row)
    }
}

//! One frame of the window: sidebar, top bar, the open page, and everything on top of it.

use crate::gfx::{R, bold, display, fade, r, text};
use crate::pages::{self, grid::act};
use crate::state::{Json, Menu, MenuLine, Mode, State, View, base_name, count, plural};
use crate::ui::{Btn, Drag, Frame, height, width};
use serde_json::json;
use std::sync::LazyLock;
use std::time::Instant;

const NAV: [(View, &str, &str); 8] = [
    (View::Sort, "Sort", "\u{E8CB}"),
    (View::Review, "Review", "\u{E9D5}"),
    (View::Library, "Library", "\u{F0E2}"),
    (View::Activity, "Activity", "\u{E9D9}"),
    (View::Categories, "Categories", "\u{E8EC}"),
    (View::Cleanup, "Clean up", "\u{E74D}"),
    (View::Insights, "Insights", "\u{E9D2}"),
    (View::Settings, "Settings", "\u{E713}"),
];

impl State {
    pub fn new_album(&mut self) {
        self.prompt("New album", "Show every screenshot whose text contains:", "", |s, q| s.save_album(q.clone(), q, true));
    }

    pub fn folder_menu(&mut self, x: f32, y: f32) {
        let mut lines = vec![MenuLine::Label("Watched folders".into())];
        let hours = self.settings["interval_hours"].as_f64().unwrap_or(6.0);
        let folders = self.settings.list("folders").to_vec();
        for f in &folders {
            let path = f.s("path").to_string();
            let mode = f.s("mode");
            let badge = match mode {
                "instant" => "Instant".to_string(),
                "interval" => format!("Every {hours}h"),
                _ => "Off".into(),
            };
            lines.push(MenuLine::Item {
                label: base_name(&path).to_string(),
                icon: "\u{E8B7}",
                swatch: None,
                badge: Some((badge, mode != "off")),
                act: act(move |s| {
                    let path = path.clone();
                    s.ask("set_folder", json!([path.clone()]), move |s, _| s.switch_folder(path, false));
                }),
            });
        }
        if folders.is_empty() {
            lines.push(MenuLine::Label("None yet".into()));
        }
        lines.push(MenuLine::Separator);
        let item = |label: &str, icon: &'static str, a: crate::ui::Act| MenuLine::Item { label: label.into(), icon, swatch: None, badge: None, act: a };
        lines.push(item("Watch another folder…", "\u{E710}", act(|s| s.add_folder())));
        lines.push(item("Open a folder without watching it…", "\u{E8A7}", act(|s| {
            s.ask("pick_folder", json!([]), |s, v| {
                if let Some(f) = v.as_str() {
                    s.switch_folder(f.to_string(), false);
                }
            });
        })));
        lines.push(item("Manage folders", "\u{E713}", act(|s| s.go(View::Settings))));
        self.menu = Some(Menu { x, y, above: false, lines });
        self.scroll.remove("menu");
    }
}

/// 0..1, going round: for the bar that shows work with no known length.
fn phase() -> f32 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    (START.elapsed().as_secs_f32() / 1.1).fract()
}

fn menu_height(m: &Menu) -> f32 {
    12.0 + m
        .lines
        .iter()
        .map(|l| match l {
            MenuLine::Item { .. } => 36.0,
            MenuLine::Separator => 11.0,
            MenuLine::Label(_) => 26.0,
        })
        .sum::<f32>()
}

fn menu_area(m: &Menu, w: f32, h: f32) -> R {
    let widest = m
        .lines
        .iter()
        .map(|l| match l {
            MenuLine::Item { label, badge, .. } => width(label, text(14.0)) + 54.0 + badge.as_ref().map_or(0.0, |b| width(&b.0, text(11.5)) + 28.0),
            MenuLine::Label(l) => width(l, text(11.0)) + 30.0,
            MenuLine::Separator => 0.0,
        })
        .fold(230.0, f32::max)
        .min(420.0);
    let tall = menu_height(m).min(h * 0.7);
    let x = m.x.min(w - widest - 10.0).max(10.0);
    let y = if m.above { (m.y - tall).max(10.0) } else { m.y.min(h - tall - 10.0).max(10.0) };
    r(x, y, widest, tall)
}

pub fn paint(st: &mut State, f: &mut Frame) {
    let narrow = f.w < 1100.0;
    let side = if narrow { 64.0 } else { 232.0 };
    let main = r(side, 0.0, f.w - side, f.h);
    let on_grid = matches!(st.view, View::Sort | View::Library);
    if !on_grid {
        st.drawer = None;
        st.viewer = None;
    }
    let drawer_w = if main.w < 668.0 { main.w * 0.94 } else { 400.0 };
    let drawer = r(main.right() - drawer_w, 0.0, drawer_w, f.h);

    // what covers what, so only the front thing lights up under the mouse
    if st.drawer.is_some() {
        f.blocks.push((1, drawer));
    }
    if let Some(m) = &st.menu {
        f.blocks.push((2, menu_area(m, f.w, f.h)));
    }
    if st.dialog.is_some() {
        f.blocks.push((3, f.screen()));
    }
    if st.viewer.is_some() {
        f.blocks.push((4, f.screen()));
    }

    sidebar(st, f, r(0.0, 0.0, side, f.h), narrow);
    let mut y = top_bar(st, f, main);
    y = update_bar(st, f, main, y);
    let view = r(main.x, y, main.w, f.h - y);
    match st.view {
        View::Sort => pages::grid::sort(st, f, view),
        View::Library => pages::grid::library(st, f, view),
        View::Review => pages::review::paint(st, f, view),
        View::Activity => pages::activity::paint(st, f, view),
        View::Categories => pages::categories::paint(st, f, view),
        View::Cleanup => pages::cleanup::paint(st, f, view),
        View::Insights => pages::insights::paint(st, f, view),
        View::Settings => pages::settings::paint(st, f, view),
    }
    progress_bar(st, f, main);
    status_line(st, f, main);

    f.layer = 1;
    if st.drawer.is_some() {
        pages::grid::drawer(st, f, drawer);
    }
    if on_grid && !st.selected.is_empty() {
        pages::grid::selection_bar(st, f, main);
    }
    f.layer = 2;
    menu(st, f);
    f.layer = 3;
    pages::dialogs::paint(st, f);
    f.layer = 4;
    if st.viewer.is_some() {
        pages::grid::viewer(st, f);
    }
    f.layer = 5;
    toasts(st, f);
    ghost(st, f);
    focus_ring(st, f);
    tooltip(st, f);
}

fn sidebar(st: &mut State, f: &mut Frame, area: R, narrow: bool) {
    let t = f.t;
    f.s.fill(area, 0.0, t.sidebar);
    f.s.fill(r(area.right() - 1.0, 0.0, 1.0, area.h), 0.0, t.line);
    let logo = r(if narrow { 17.0 } else { 20.0 }, 20.0, 30.0, 30.0);
    f.s.fill(logo, 9.0, 0xFF5B_55EA);
    f.icon("\u{E8B7}", logo, 14.0, 0xFFFF_FFFF);
    if !narrow {
        f.text("Screenshot Sorter", r(60.0, 20.0, 164.0, 30.0), display(15.0), t.text);
    }
    let (x, w) = if narrow { (8.0, area.w - 16.0) } else { (12.0, area.w - 24.0) };
    // the auto-sort card sits at the bottom; navigation and albums share the space above
    let card_h = if narrow { 40.0 } else { 118.0 };
    let card = r(x, area.h - card_h - 16.0, w, card_h);
    let space = r(0.0, 66.0, area.w - 1.0, (card.y - 74.0).max(40.0));
    let top = f.scroll_begin(st, "sidebar", space);
    let mut y = top + 2.0;
    for (view, name, glyph) in NAV {
        let row = r(x, y, w, 38.0);
        let on = st.view == view;
        let hot = f.hover(row);
        if on {
            f.s.panel(row, 9.0, t.panel, t.line);
        } else if hot {
            f.s.fill(row, 9.0, t.panel2);
        }
        let fg = if on || hot { t.text } else { t.text2 };
        let icon = if narrow { row } else { r(row.x + 10.0, row.y, 18.0, row.h) };
        f.icon(glyph, icon, 14.0, if on { t.accent } else { fg });
        if !narrow {
            f.text(name, r(row.x + 40.0, row.y, w - 90.0, row.h), bold(13.5), fg);
            let planned = (view == View::Sort && st.mode == Mode::Plan && !st.items.is_empty()).then(|| count(st.items.len()));
            if let Some(n) = planned {
                f.right(&n, r(row.x, row.y, row.w - 12.0, row.h), text(11.0), t.text3);
            }
            if view == View::Review && st.review_count > 0 {
                let n = count(st.review_count);
                let bw = width(&n, bold(11.0)) + 14.0;
                let badge = r(row.right() - bw - 8.0, row.y + 10.0, bw, 18.0);
                f.s.fill(badge, 9.0, t.accent);
                f.center(&n, badge, bold(11.0), 0xFFFF_FFFF);
            }
        } else if view == View::Review && st.review_count > 0 {
            f.s.circle(row.right() - 10.0, row.y + 10.0, 3.5, t.accent);
        }
        let hit = f.hit(name, row);
        hit.click(move |s| {
            s.navigated = true;
            s.go(view);
        });
        if narrow {
            hit.tip(name);
        }
        y += 40.0;
    }
    if !narrow {
        y += 14.0;
        f.text("ALBUMS", r(x + 10.0, y, 100.0, 22.0), text(11.0), t.text3);
        f.icon_button(r(x + w - 28.0, y - 1.0, 24.0, 24.0), "\u{E710}", "New album from a search", false).click(|s| s.new_album());
        y += 26.0;
        if st.albums.is_empty() {
            y += f.paragraph("Search, then “Save as album”.", x + 10.0, y, w - 20.0, text(12.0), t.text3);
        }
        for a in st.albums.clone() {
            let (name, q) = (a.s("name").to_string(), a.s("q").to_string());
            let row = r(x, y, w, 34.0);
            let on = st.view == View::Sort && st.album.as_deref() == Some(name.as_str());
            if on {
                f.s.panel(row, 9.0, t.panel, t.line);
            } else if f.hover(row) {
                f.s.fill(row, 9.0, t.panel2);
            }
            f.icon("\u{E8A4}", r(row.x + 10.0, row.y, 18.0, 34.0), 12.0, t.text2);
            f.text(&name, r(row.x + 38.0, row.y, w - 82.0, 34.0), text(13.5), if on { t.text } else { t.text2 });
            f.right(&count(a.n("count") as usize), r(row.x, row.y, w - 10.0, 34.0), text(11.5), t.text3);
            let hit = f.hit(format!("album {name}"), row);
            hit.tip(format!("Screenshots containing “{q}”"));
            hit.click(move |s| s.search(q.clone(), Some(name.clone())));
            y += 36.0;
        }
    }
    f.scroll_end(st, "sidebar", space, y + 4.0);
    auto_card(st, f, card, narrow);
}

fn auto_card(st: &mut State, f: &mut Frame, area: R, narrow: bool) {
    let t = f.t;
    let b = st.background.clone();
    let n = b.n("active") as usize;
    let paused = b.flag("paused");
    let tray = st.settings["show_tray_icon"].as_bool() != Some(false);
    let state = if !b.s("busy").is_empty() {
        b.s("busy").to_string()
    } else if paused {
        "Paused".into()
    } else if n > 0 {
        if tray { "Running in the tray" } else { "Running hidden" }.into()
    } else {
        "Off for every folder".into()
    };
    f.boxed(area, 12.0);
    let dot = if b.flag("running") { t.good } else { t.text3 };
    if narrow {
        f.s.circle(area.x + area.w / 2.0, area.y + area.h / 2.0, 5.0, dot);
        let hit = f.hit("auto-sort", area);
        hit.tip(format!("Auto-sort: {state}"));
        hit.click(|s| s.go(View::Activity));
        return;
    }
    f.s.circle(area.x + 16.0, area.y + 20.0, 4.0, dot);
    let title = format!("Auto-sort · {}", if n > 0 { plural(n, "folder") } else { "Off".into() });
    f.text(&title, r(area.x + 28.0, area.y + 10.0, area.w - 36.0, 20.0), bold(13.0), t.text);
    let sub = format!("{state} · {}", pages::activity::last_text(&b));
    f.s.push_clip(r(area.x + 12.0, area.y + 34.0, area.w - 24.0, 34.0));
    f.paragraph(&sub, area.x + 12.0, area.y + 34.0, area.w - 24.0, text(12.0), t.text3);
    f.s.pop_clip();
    let first = if n == 0 {
        (Btn::new("Set up").mini().primary(), act(|s| s.go(View::Settings)))
    } else if paused {
        (Btn::new("Resume").mini().primary(), act(|s| s.pause(false)))
    } else {
        (Btn::new("Pause").mini(), act(|s| s.pause(true)))
    };
    let used = f.press(&first.0, area.x + 12.0, area.bottom() - 42.0, first.1);
    f.press(&Btn::new("Activity").mini(), area.x + 18.0 + used, area.bottom() - 42.0, act(|s| s.go(View::Activity)));
}

/// The folder, search and theme button; returns where the page starts.
fn top_bar(st: &mut State, f: &mut Frame, main: R) -> f32 {
    let t = f.t;
    let stacked = main.w < 760.0;
    let pad = if stacked { 16.0 } else { 22.0 };
    let (x, w) = (main.x + pad, main.w - 2.0 * pad);
    let parts: Vec<&str> = st.folder.split('\\').collect();
    let last = parts.last().copied().unwrap_or("").to_string();
    let parent = parts[..parts.len().saturating_sub(1)].join("\\");
    let max = if stacked { w } else { w * 0.44 };
    let last_w = width(&format!("\\{last}"), bold(13.5));
    let natural = 38.0 + width(&parent, text(13.5)) + last_w + 50.0;
    let folder = r(x, 14.0, if stacked { w } else { natural.min(max) }, 38.0);
    let hot = f.hover(folder);
    f.s.panel(folder, 10.0, t.panel, if hot { t.line2 } else { t.line });
    f.icon("\u{E8B7}", r(folder.x + 12.0, folder.y, 18.0, 38.0), 13.5, t.text2);
    // the end of the path matters most: drop folders from the front until it fits
    let room = (folder.w - 38.0 - last_w - 50.0).max(0.0);
    let mut shown = parent.clone();
    let mut skip = 1;
    while width(&shown, text(13.5)) > room && skip < parts.len().saturating_sub(1) {
        shown = format!("…\\{}", parts[skip + 1..parts.len() - 1].join("\\"));
        skip += 1;
    }
    let sw = width(&shown, text(13.5)).min(room);
    f.text(&shown, r(folder.x + 38.0, folder.y, sw, 38.0), text(13.5), t.text2);
    f.text(&format!("\\{last}"), r(folder.x + 38.0 + sw, folder.y, (folder.w - 38.0 - sw - 44.0).max(10.0), 38.0), bold(13.5), t.text);
    let (mx, my) = (folder.x, folder.bottom() + 6.0);
    f.hit("Switch folder", folder).click(move |s| s.folder_menu(mx, my));
    f.icon_button(r(folder.right() - 36.0, folder.y + 4.0, 30.0, 30.0), "\u{E8A7}", "Open in File Explorer", false)
        .click(|s| s.call("open_folder", json!([]), |_, _| {}));

    let row = if stacked { 60.0 } else { 14.0 };
    let sx = if stacked { x } else { folder.right() + 10.0 };
    let theme = r(x + w - 38.0, row, 38.0, 38.0);
    let search = r(sx, row, theme.x - sx - 10.0, 38.0);
    let focused = st.focus.as_deref() == Some("search");
    if focused {
        f.s.fill(search.inset(-3.0), 13.0, t.accent_soft);
    }
    f.s.panel(search, 10.0, t.panel, if focused { t.accent } else { t.line });
    f.icon("\u{E721}", r(search.x + 11.0, search.y, 18.0, 38.0), 13.0, t.text3);
    let inner = r(search.x + 37.0, search.y + 2.0, search.w - 74.0, 34.0);
    let caret = focused && st.caret_on;
    let field = st.fields.entry("search".into()).or_insert_with(|| crate::textbox::TextBox::new(false));
    if field.is_empty() {
        f.text("Search the text inside every screenshot…", inner, text(13.5), t.text3);
    }
    field.draw(f.s, inner, text(13.5), t.text, fade(t.accent, 0.35), caret);
    let key = r(search.right() - 28.0, search.y + 10.0, 18.0, 18.0);
    f.s.panel(key, 5.0, 0, t.line);
    f.center("/", key, text(11.0), t.text3);
    let hit = f.hit("Search", search);
    hit.field = Some("search".into());
    hit.focus = true;
    hit.cursor = crate::ui::Cursor::Text;
    let dark = t.dark;
    f.icon_button(theme, if dark { "\u{E706}" } else { "\u{E708}" }, "Switch theme", true)
        .click(move |s| s.save_settings(json!({"theme": if dark { "light" } else { "dark" }}), ""));
    let bottom = row + 38.0 + 14.0;
    f.s.fill(r(main.x, bottom, main.w, 1.0), 0.0, t.line);
    bottom + 1.0
}

fn update_bar(st: &mut State, f: &mut Frame, main: R, y: f32) -> f32 {
    let t = f.t;
    let Some(u) = st.update.clone() else { return y };
    if !u.flag("available") || st.update_hidden == u.s("latest") {
        return y;
    }
    let latest = u.s("latest").to_string();
    let message = format!("Screenshot Sorter {latest} is available. You have {}.", u.s("current"));
    let notes = Btn::new("What's new");
    let go = Btn::new(if st.update_installing { "Downloading…" } else if u.flag("can_install") { "Update now" } else { "Download" }).primary().enabled(!st.update_installing);
    let buttons = notes.width() + go.width() + 38.0 + 16.0;
    let (x, w) = (main.x + 22.0, main.w - 44.0);
    let stacked = w - buttons < 260.0;
    let tw = if stacked { w - 60.0 } else { w - buttons - 60.0 };
    let th = height(&message, text(13.0), tw).max(20.0);
    let bar = r(x, y + 10.0, w, if stacked { th + 66.0 } else { 56.0 });
    f.s.panel(bar, 12.0, t.accent_soft, t.accent);
    f.icon("\u{E896}", r(x + 14.0, bar.y + if stacked { 12.0 } else { 19.0 }, 18.0, 18.0), 14.0, t.accent);
    f.paragraph(&message, x + 42.0, bar.y + if stacked { 12.0 } else { (56.0 - th) / 2.0 }, tw, text(13.0), t.text);
    let by = if stacked { bar.y + th + 20.0 } else { bar.y + 10.0 };
    let mut bx = if stacked { x + 14.0 } else { bar.right() - buttons - 6.0 };
    bx += f.press(&notes, bx, by, act(|s| s.call("open_release_page", json!([]), |_, _| {}))) + 8.0;
    bx += f.press(&go, bx, by, act(|s| s.install_update())) + 8.0;
    f.icon_button(r(bx, by - 1.0, 38.0, 38.0), "\u{E711}", "Later", false).click(move |s| s.update_hidden = latest.clone());
    bar.bottom()
}

fn progress_bar(st: &State, f: &mut Frame, main: R) {
    let t = f.t;
    let Some((done, total)) = st.progress else { return };
    if total > 0 {
        f.s.fill(r(main.x, 0.0, main.w * (done as f32 / total as f32).min(1.0), 3.0), 0.0, t.accent);
    } else {
        let w = main.w * 0.35;
        f.s.push_clip(r(main.x, 0.0, main.w, 3.0));
        f.s.fill(r(main.x - w + (main.w + w) * phase(), 0.0, w, 3.0), 0.0, t.accent);
        f.s.pop_clip();
    }
}

fn status_line(st: &State, f: &mut Frame, main: R) {
    let t = f.t;
    if st.status.is_empty() {
        return;
    }
    let w = (width(&st.status, text(12.0)) + 22.0).min(main.w - 44.0);
    let area = r(main.x + 22.0, f.h - 36.0, w, 26.0);
    f.s.panel(area, 8.0, t.bg, t.line);
    f.text(&st.status, r(area.x + 10.0, area.y, w - 18.0, 26.0), text(12.0), t.text3);
}

fn menu(st: &mut State, f: &mut Frame) {
    let t = f.t;
    let Some(m) = st.menu.take() else { return };
    let area = menu_area(&m, f.w, f.h);
    f.shadow(area, 12.0);
    f.s.panel(area, 12.0, t.panel, t.line);
    f.hit("menu", area);
    let inner = area.inset(6.0);
    let top = f.scroll_begin(st, "menu", inner);
    let mut y = top;
    for line in &m.lines {
        match line {
            MenuLine::Separator => {
                f.s.fill(r(inner.x + 4.0, y + 5.0, inner.w - 8.0, 1.0), 0.0, t.line);
                y += 11.0;
            }
            MenuLine::Label(label) => {
                f.text(&label.to_uppercase(), r(inner.x + 10.0, y + 4.0, inner.w - 20.0, 20.0), text(11.0), t.text3);
                y += 26.0;
            }
            MenuLine::Item { label, icon, swatch, badge, act: chosen } => {
                let row = r(inner.x, y, inner.w, 36.0);
                if f.hover(row) {
                    f.s.fill(row, 8.0, t.panel2);
                }
                let mut tx = row.x + 10.0;
                if !icon.is_empty() {
                    f.icon(icon, r(tx, y, 16.0, 36.0), 12.5, t.text2);
                    tx += 26.0;
                } else if let Some(c) = swatch {
                    f.s.fill(r(tx, y + 13.0, 10.0, 10.0), 3.0, *c);
                    tx += 20.0;
                }
                let mut right = row.right() - 10.0;
                if let Some((label, live)) = badge {
                    let bw = width(label, text(11.5)) + 18.0;
                    right -= bw;
                    f.badge(right, y + 8.0, label, live.then_some(t.good));
                    right -= 8.0;
                }
                f.text(label, r(tx, y, right - tx, 36.0), text(14.0), t.text);
                let chosen = chosen.clone();
                f.hit(format!("menu: {label}"), row).click(move |s| {
                    s.menu = None;
                    chosen(s);
                });
                y += 36.0;
            }
        }
    }
    st.menu = Some(m);
    f.scroll_end(st, "menu", inner, y);
}

fn toasts(st: &mut State, f: &mut Frame) {
    let t = f.t;
    let mut bottom = f.h - 20.0;
    for (i, toast) in st.toasts.iter().enumerate().rev() {
        let action_w = toast.action.as_ref().map_or(0.0, |a| width(&a.0, bold(13.0)) + 14.0);
        let natural = 62.0 + width(&toast.message, text(14.0)).max(width(&toast.sub, text(14.0))) + action_w;
        let w = natural.clamp(260.0, 380f32.min(f.w - 40.0));
        let tw = w - 58.0 - action_w;
        let mh = height(&toast.message, text(14.0), tw);
        let sh = if toast.sub.is_empty() { 0.0 } else { height(&toast.sub, text(13.0), tw) };
        let h = mh + sh + 24.0;
        let area = r(f.w - w - 20.0, bottom - h, w, h);
        f.shadow(area, 12.0);
        f.s.panel(area, 12.0, t.panel, t.line);
        f.hit("message", area);
        let mark = r(area.x + 14.0, area.y + 12.0, 20.0, 20.0);
        let colour = if toast.error { t.danger } else { t.accent };
        f.s.circle(mark.x + 10.0, mark.y + 10.0, 10.0, fade(colour, 0.15));
        f.center(if toast.error { "!" } else { "✓" }, mark, bold(12.0), colour);
        f.paragraph(&toast.message, area.x + 44.0, area.y + 12.0, tw, text(14.0), t.text);
        if sh > 0.0 {
            f.paragraph(&toast.sub, area.x + 44.0, area.y + 12.0 + mh, tw, text(13.0), t.text3);
        }
        if let Some((label, a)) = &toast.action {
            let button = r(area.right() - action_w - 6.0, area.y + 9.0, action_w, 26.0);
            f.center(label, button, bold(13.0), t.accent);
            let a = a.clone();
            f.hit(format!("message: {label}"), button).click(move |s| {
                if i < s.toasts.len() {
                    s.toasts.remove(i);
                }
                a(s);
            });
        }
        bottom = area.y - 8.0;
    }
}

fn ghost(st: &State, f: &mut Frame) {
    let t = f.t;
    let label = match &st.drag {
        Some(Drag::Cards) => plural(st.selected.len(), "screenshot"),
        Some(Drag::Category(i)) => st.category_names().get(*i).cloned().unwrap_or_default(),
        None => return,
    };
    let w = width(&label, bold(13.0)) + 24.0;
    let area = r(f.mouse.0 + 14.0, f.mouse.1 + 10.0, w, 30.0);
    f.shadow(area, 9.0);
    f.s.fill(area, 9.0, t.accent);
    f.center(&label, area, bold(13.0), 0xFFFF_FFFF);
}

fn focus_ring(st: &State, f: &mut Frame) {
    let Some(k) = st.kb else { return };
    if let Some(area) = crate::input::focusable(&f.hits).get(k).map(|&i| f.hits[i].area) {
        if area.w > 0.0 {
            f.s.border(area.inset(-3.0), 10.0, f.t.accent, 2.0);
        }
    }
}

fn tooltip(st: &State, f: &mut Frame) {
    let t = f.t;
    if !st.tip_ready || st.drag.is_some() {
        return;
    }
    let (x, y) = f.mouse;
    // the front thing under the mouse
    let Some(tip) = f.hits.iter().rev().find(|h| h.area.contains(x, y)).and_then(|h| h.tip.clone()) else { return };
    let w = (width(tip.lines().max_by_key(|l| l.len()).unwrap_or(""), text(12.5))).min(320.0);
    let h = height(&tip, text(12.5), w);
    let area = r((x + 14.0).min(f.w - w - 28.0), if y - h - 24.0 > 4.0 { y - h - 22.0 } else { y + 22.0 }, w + 18.0, h + 12.0);
    f.shadow(area, 9.0);
    f.s.panel(area, 9.0, t.panel, t.line);
    f.paragraph(&tip, area.x + 9.0, area.y + 6.0, w, text(12.5), t.text);
}

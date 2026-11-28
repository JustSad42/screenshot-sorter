//! The Sort page (preview, search results, albums), the Library (grid or timeline), and what
//! goes with them: selection, the details drawer, the picture viewer and re-filing.

use crate::gfx::{R, bold, display, fade, r, text};
use crate::state::{Dialog, Item, Json, Menu, MenuLine, Mode, State, View, base_name, count, items_of, plural};
use crate::ui::{Act, Btn, Control, Drag, Frame};
use serde_json::json;
use std::rc::Rc;

const GAP: f32 = 14.0;
const META: f32 = 50.0;

pub fn act(f: impl Fn(&mut State) + 'static) -> Act {
    Rc::new(f)
}

// ---------- actions ----------

impl State {
    /// The items the grid shows, in order.
    pub fn shown(&self) -> Vec<usize> {
        let mut list: Vec<usize> = (0..self.items.len()).filter(|&i| self.filter == "All" || self.items[i].c == self.filter).collect();
        if self.view == View::Library && self.timeline {
            list.sort_by(|&a, &b| self.items[b].d.cmp(&self.items[a].d));
        }
        list
    }

    pub fn item(&self, path: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.p == path)
    }

    /// (category, how many), most first, then in rule order.
    pub fn counts(&self) -> Vec<(String, usize)> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for it in &self.items {
            match counts.iter_mut().find(|c| c.0 == it.c) {
                Some(c) => c.1 += 1,
                None => counts.push((it.c.clone(), 1)),
            }
        }
        let order = self.category_names();
        let at = |n: &str| order.iter().position(|o| o == n).map_or(-1, |i| i as isize);
        counts.sort_by(|a, b| b.1.cmp(&a.1).then(at(&a.0).cmp(&at(&b.0))));
        counts
    }

    fn show_items(&mut self, items: Vec<Item>) {
        self.items = items;
        self.selected.clear();
        self.viewer = None;
        if self.filter != "All" && !self.items.iter().any(|i| i.c == self.filter) {
            self.filter = "All".into();
        }
    }

    pub fn preview(&mut self) {
        self.job("preview", json!({}), "Reading new screenshots…", |s, r| {
            s.mode = Mode::Plan;
            s.filter = "All".into();
            s.go(View::Sort);
            s.show_items(items_of(&r["items"]));
            if s.items.is_empty() {
                s.toast("No new screenshots", "Everything in this folder is already sorted.");
            }
        });
    }

    pub fn sort_now(&mut self) {
        let plan = (self.mode == Mode::Plan && !self.items.is_empty())
            .then(|| self.items.iter().map(|i| json!({"p": i.p, "c": i.c, "r": i.r, "conf": i.conf})).collect::<Vec<_>>());
        self.job("sort", json!({ "plan": plan }), "Sorting…", |s, r| {
            s.show_items(vec![]);
            s.mode = Mode::Plan;
            let moved = r.n("moved") as usize;
            if moved > 0 {
                s.toast_action(&format!("Sorted {}", plural(moved, "screenshot")), "Saved into category folders.", "Undo", |s| s.undo());
            } else {
                s.toast("Nothing to sort", "No new screenshots in this folder.");
            }
            s.refresh_review_count();
        });
    }

    pub fn undo(&mut self) {
        self.job("undo", json!({}), "Undoing…", |s, r| {
            if r.flag("had") {
                s.toast(&format!("Moved {} back", plural(r.n("moved") as usize, "file")), "");
            } else {
                s.toast("Nothing to undo", "");
            }
            if s.view == View::Library {
                s.open_library();
            } else {
                s.show_items(vec![]);
                s.mode = Mode::Plan;
            }
        });
    }

    pub fn search(&mut self, q: String, album: Option<String>) {
        if q.is_empty() {
            return;
        }
        if album.is_some() {
            self.search_all = true; // albums always look in every folder
        }
        self.navigated = true;
        self.job("search", json!({"q": q.clone(), "all": self.search_all}), "Searching…", move |s, r| {
            s.search_folders = r.n("folders").max(1.0) as usize;
            s.mode = Mode::Search;
            s.last_query = q;
            s.filter = "All".into();
            s.go(View::Sort);
            s.show_items(items_of(&r["items"]));
            s.album = album;
        });
    }

    pub fn load_albums(&mut self) {
        self.call("albums", json!([]), |s, r| {
            if let Ok(v) = r {
                s.albums = v.as_array().cloned().unwrap_or_default();
            }
        });
    }

    /// Saves a search as an album, then shows it.
    pub fn save_album(&mut self, name: String, query: String, show: bool) {
        self.ask("save_album", json!([name, query]), move |s, v| {
            s.albums = v.as_array().cloned().unwrap_or_default();
            if show {
                s.search(query, Some(name));
            } else {
                s.album = Some(name.clone());
                s.toast(&format!("Album “{name}” saved"), "It’s in the sidebar.");
            }
        });
    }

    pub fn open_library(&mut self) {
        self.view = View::Library;
        self.mode = Mode::Plan;
        self.show_items(vec![]);
        self.library_loading = true;
        let all = self.library_all;
        // 1) show the remembered Library straight away, 2) then check for changes
        let snapshot = self.now("library_snapshot", json!([all]));
        let items = items_of(&snapshot["items"]);
        let before: Vec<(String, String)> = items.iter().map(|i| (i.p.clone(), i.c.clone())).collect();
        if !items.is_empty() {
            self.show_items(items);
            self.library_loading = false;
        }
        let label = if before.is_empty() { "Loading library…" } else { "Checking for changes…" };
        if self.busy() {
            self.library_loading = false;
            return;
        }
        self.job("browse", json!({ "all": all }), label, move |s, r| {
            if s.view != View::Library || s.library_all != all {
                return;
            }
            s.library_loading = false;
            let items = items_of(&r["items"]);
            if !items.iter().map(|i| (&i.p, &i.c)).eq(before.iter().map(|(p, c)| (p, c))) {
                s.show_items(items);
            }
        });
    }

    pub fn toggle_selected(&mut self, path: &str) {
        if !self.selected.remove(path) {
            self.selected.insert(path.to_string());
        }
    }

    fn click_card(&mut self, path: &str) {
        let list = self.shown();
        if self.ctrl {
            self.toggle_selected(path);
        } else if self.shift && self.last_clicked.is_some() {
            let at = |p: &str| list.iter().position(|&i| self.items[i].p == p);
            if let (Some(a), Some(b)) = (self.last_clicked.as_deref().and_then(at), at(path)) {
                let range: Vec<String> = list[a.min(b)..=a.max(b)].iter().map(|&i| self.items[i].p.clone()).collect();
                self.selected.extend(range);
            }
        } else if !self.selected.is_empty() {
            self.toggle_selected(path);
        } else {
            self.drawer = self.item(path).cloned();
            self.scroll.remove("drawer");
        }
        self.last_clicked = Some(path.to_string());
    }

    pub fn open_viewer(&mut self, path: &str) {
        let list = self.shown();
        self.viewer = list.iter().position(|&i| self.items[i].p == path);
    }

    pub fn step_viewer(&mut self, by: isize) {
        let n = self.shown().len() as isize;
        if let Some(i) = self.viewer {
            self.viewer = (n > 0).then(|| (i as isize + by).rem_euclid(n) as usize);
        }
    }

    pub fn select_all(&mut self) {
        let all: Vec<String> = self.shown().iter().map(|&i| self.items[i].p.clone()).collect();
        self.selected.extend(all);
    }

    /// The "Move to…" menu for the selection.
    pub fn move_menu(&mut self, x: f32, y: f32, above: bool) {
        let mut lines = vec![MenuLine::Label(format!("Move {} to", self.selected.len()))];
        for name in self.all_category_names() {
            let to = name.clone();
            lines.push(MenuLine::Item { label: name.clone(), icon: "", swatch: Some(self.color(&name)), badge: None, act: act(move |s| s.move_selection(&to)) });
        }
        lines.push(MenuLine::Separator);
        lines.push(MenuLine::Item {
            label: "New category…".into(),
            icon: "\u{E710}",
            swatch: None,
            badge: None,
            act: act(|s| s.prompt("New category", "Name for the new category:", "", |s, n| s.move_selection(&n))),
        });
        if self.selected.len() == 1 {
            let one = self.selected.iter().next().cloned().unwrap_or_default();
            lines.push(MenuLine::Separator);
            for (label, icon, method) in [("Open", "\u{E8A7}", "open"), ("Show in folder", "\u{E8B7}", "reveal")] {
                let p = one.clone();
                lines.push(MenuLine::Item { label: label.into(), icon, swatch: None, badge: None, act: act(move |s| s.call(method, json!([p.clone()]), |_, _| {})) });
            }
        }
        self.menu = Some(Menu { x, y, above, lines });
        self.scroll.remove("menu");
    }

    /// Changes the plan (Sort preview), or really moves the files.
    pub fn move_selection(&mut self, category: &str) {
        let paths: Vec<String> = self.items.iter().filter(|i| i.c != category && self.selected.contains(&i.p)).map(|i| i.p.clone()).collect();
        if paths.is_empty() {
            return;
        }
        let category = category.to_string();
        if self.view == View::Sort && self.mode == Mode::Plan {
            for it in &mut self.items {
                if paths.contains(&it.p) {
                    (it.c, it.r, it.conf) = (category.clone(), "You chose this".into(), String::new());
                }
            }
            self.toast(&format!("{} will go to {category}", paths.len()), "Applied when you press Sort now");
            self.after_move(&category, paths);
        } else {
            self.ask("move", json!([paths, category.clone()]), move |s, moved| {
                let mut now = Vec::new();
                for it in &mut s.items {
                    if let Some(to) = moved[&it.p].as_str() {
                        it.p = to.to_string();
                        it.n = base_name(to).to_string();
                        (it.c, it.r) = (category.clone(), "You moved this".into());
                        now.push(it.p.clone());
                    }
                }
                s.toast_action(&format!("Moved {} to {category}", now.len()), "", "Undo", |s| s.undo());
                s.drawer = None;
                s.after_move(&category, now);
            });
        }
    }

    fn after_move(&mut self, category: &str, paths: Vec<String>) {
        self.selected.clear();
        if self.filter != "All" && !self.items.iter().any(|i| i.c == self.filter) {
            self.filter = "All".into();
        }
        if let Some(open) = self.drawer.as_ref().map(|d| d.p.clone()) {
            self.drawer = self.item(&open).cloned();
        }
        // "Teach it": words that could send screenshots like these there next time
        if paths.is_empty() {
            return;
        }
        let category = category.to_string();
        self.call("suggest", json!([paths, category.clone()]), move |s, r| {
            let words: Vec<(String, bool)> = r.ok().and_then(|v| v.as_array().map(|a| a.iter().filter_map(|w| w.as_str().map(|w| (w.to_string(), false))).collect())).unwrap_or_default();
            if !words.is_empty() && s.dialog.is_none() {
                s.dialog = Some(Dialog::Teach { category, words });
            }
        });
    }
}

// ---------- drawing ----------

fn size_slider(st: &State) -> Control {
    Control::Slider { name: "Thumbnail size", value: (st.card - 150.0) / 210.0, set: Rc::new(|s, v| s.card = (150.0 + v * 210.0).round()), done: act(|_| {}), w: 160.0 }
}

pub fn sort(st: &mut State, f: &mut Frame, view: R) {
    let top = f.scroll_begin(st, "sort", view);
    let (x, w) = (view.x + 22.0, view.w - 44.0);
    let mut y = top + 20.0;
    let searching = st.mode == Mode::Search;
    let title = if searching { st.album.clone().unwrap_or_else(|| "Search results".into()) } else { "Sort".into() };
    let sub = if searching {
        let scope = if st.search_all { format!(" · {} folders", st.search_folders) } else { String::new() };
        format!("{}{} screenshots contain “{}”{scope}", if st.album.is_some() { "Album · " } else { "" }, st.items.len(), st.last_query)
    } else if !st.items.is_empty() {
        format!("{} new screenshots · nothing moves until you press Sort now. Drag cards onto a category to change it.", st.items.len())
    } else {
        "Preview where your new screenshots would go.".into()
    };
    let idle = !st.busy();
    let mut controls = Vec::new();
    if searching {
        if !st.settings.list("folders").is_empty() {
            let scope = |label: &str, all: bool| (label.to_string(), st.search_all == all, act(move |s| {
                s.search_all = all;
                s.search(s.last_query.clone(), s.album.clone());
            }));
            controls.push(Control::Seg(vec![scope("This folder", false), scope("All folders", true)]));
        }
        match st.album.clone() {
            Some(name) => controls.push(Control::Button(Btn::new("Delete album").icon("\u{E711}"), act(move |s| {
                let name = name.clone();
                s.confirm("Delete album", &format!("Remove “{name}” from the sidebar? No screenshots are touched."), "Delete", true, move |s| {
                    let name = name.clone();
                    s.ask("delete_album", json!([name.clone()]), move |s, v| {
                        s.albums = v.as_array().cloned().unwrap_or_default();
                        s.album = None;
                        s.toast(&format!("Album “{name}” deleted"), "");
                    });
                });
            }))),
            None => controls.push(Control::Button(Btn::new("Save as album").icon("\u{E8A4}"), act(|s| {
                let q = s.last_query.clone();
                s.prompt("Save as album", "An album keeps this search one click away in the sidebar and updates itself as new screenshots come in.", &q.clone(), move |s, name| s.save_album(name, q.clone(), false));
            }))),
        }
    }
    controls.push(size_slider(st));
    controls.push(Control::Button(Btn::new("Undo").icon("\u{E7A7}").enabled(idle), act(|s| s.undo())));
    controls.push(Control::Button(Btn::new("Preview").icon("\u{E7B3}").enabled(idle), act(|s| s.preview())));
    controls.push(Control::Button(Btn::new("Sort now").icon("\u{E72A}").primary().enabled(idle), act(|s| s.sort_now())));
    y += f.header(st, x, y, w, &title, &sub, controls);

    if st.items.is_empty() && !searching {
        y = f.empty(x, y, w, "\u{E945}", "Ready when you are", "Preview reads the text in each new screenshot and shows where it would go. You can change anything before it moves.");
        let b = Btn::new("Preview new screenshots").icon("\u{E7B3}").primary().enabled(idle);
        f.press(&b, x + (w - b.width()) / 2.0, y, act(|s| s.preview()));
        y += 40.0;
    } else {
        y = chips(st, f, x, y, w);
        y = grid(st, f, view, x, y, w);
    }
    f.scroll_end(st, "sort", view, y + 90.0);
}

pub fn library(st: &mut State, f: &mut Frame, view: R) {
    let top = f.scroll_begin(st, "library", view);
    let rail = st.timeline && view.w > 760.0;
    let (x, w) = (view.x + 22.0, view.w - 44.0);
    let mut y = top + 20.0;
    let mut timeline_top = view.y;
    let sub = format!("{}, by category. Right-click or drag to re-file.", if st.library_all { "Everything in every folder" } else { "Everything in this folder" });
    let idle = !st.busy();
    let mut controls = Vec::new();
    if !st.settings.list("folders").is_empty() {
        let scope = |label: &str, all: bool| (label.to_string(), st.library_all == all, act(move |s| {
            s.library_all = all;
            s.filter = "All".into();
            s.open_library();
        }));
        controls.push(Control::Seg(vec![scope("This folder", false), scope("All folders", true)]));
    }
    let shape = |label: &str, timeline: bool| (label.to_string(), st.timeline == timeline, act(move |s| {
        s.timeline = timeline;
        s.selected.clear();
    }));
    controls.push(Control::Seg(vec![shape("Grid", false), shape("Timeline", true)]));
    controls.push(size_slider(st));
    controls.push(Control::Button(Btn::new("Readable names…").icon("\u{E8AC}").enabled(idle), act(|s| {
        s.confirm("Readable file names", "Rename every sorted screenshot to something like “2026-10-13 234220 Chat - Alex.png”? Undo puts the old names back.", "Rename", false, |s| {
            s.job("rename", json!({}), "Renaming…", |s, r| {
                s.toast_action(&format!("Renamed {}", plural(r.n("moved") as usize, "file")), "", "Undo", |s| s.undo());
                s.open_library();
            });
        });
    })));
    controls.push(Control::Button(Btn::new("Undo").icon("\u{E7A7}").enabled(idle), act(|s| s.undo())));
    y += f.header(st, x, y, w, "Library", &sub, controls);

    if st.library_loading && st.items.is_empty() {
        y = f.empty(x, y, w, "\u{F0E2}", "Loading…", "");
    } else {
        y = chips(st, f, x, y, w);
        timeline_top = y;
        y = if st.timeline { timeline(st, f, view, x, y, if rail { w - 172.0 } else { w }) } else { grid(st, f, view, x, y, w) };
    }
    f.scroll_end(st, "library", view, y + 90.0);
    if rail && !st.items.is_empty() {
        let from = timeline_top.max(view.y + 12.0);
        month_rail(st, f, r(view.right() - 172.0, from, 158.0, (view.bottom() - from - 90.0).max(40.0)));
    }
}

/// The category filter chips (also where cards can be dropped); returns the y below them.
fn chips(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let mut all = vec![("All".to_string(), st.items.len())];
    all.extend(st.counts());
    let (mut cx, mut cy) = (x, y);
    for (name, n) in all {
        let swatch = (name != "All").then(|| st.color(&name));
        let label = count(n);
        let cw = Frame::chip_width(&name, Some(&label), swatch);
        if cx + cw > x + w && cx > x {
            (cx, cy) = (x, cy + 40.0);
        }
        let area = r(cx, cy, cw, 32.0);
        let over = st.drag == Some(Drag::Cards) && name != "All" && f.hover(area);
        let on = st.filter == name;
        let (click, drop) = (name.clone(), name.clone());
        let hit = f.chip(cx, cy, &name, Some(&label), swatch, on);
        hit.click(move |s| {
            s.filter = click.clone();
            s.selected.clear();
        });
        if name != "All" {
            hit.on.drop = Some(Rc::new(move |s, d| {
                if *d == Drag::Cards {
                    s.move_selection(&drop);
                }
            }));
        }
        if over {
            f.s.dashed(area.inset(-3.0), f.t.accent);
        }
        cx += cw + 8.0;
    }
    cy + 46.0
}

/// How wide each card is, and how many fit in `w`.
pub fn columns(w: f32, card: f32) -> (usize, f32) {
    let n = (((w + GAP) / (card + GAP)).floor() as usize).max(1);
    (n, (w - GAP * (n - 1) as f32) / n as f32)
}

fn grid(st: &mut State, f: &mut Frame, view: R, x: f32, y: f32, w: f32) -> f32 {
    let list = st.shown();
    if list.is_empty() {
        return f.empty(x, y, w, "\u{F0E2}", "Nothing here", "No screenshots in this view.");
    }
    let (n, cw) = columns(w, st.card);
    let row = (cw * 0.625).round() + META + GAP;
    // only the rows in view are drawn
    let first = (((view.y - y) / row).floor().max(0.0)) as usize;
    let last = (((view.bottom() - y) / row).ceil().max(0.0)) as usize;
    for line in first..last.min(list.len().div_ceil(n)) {
        for col in 0..n {
            let Some(&i) = list.get(line * n + col) else { break };
            card(st, f, i, r(x + col as f32 * (cw + GAP), y + line as f32 * row, cw, row - GAP));
        }
    }
    y + list.len().div_ceil(n) as f32 * row
}

fn card(st: &mut State, f: &mut Frame, index: usize, area: R) {
    let t = f.t;
    let it = st.items[index].clone();
    let selected = st.selected.contains(&it.p);
    let hot = f.hover(area) && st.drag.is_none();
    let area = if hot { r(area.x, area.y - 2.0, area.w, area.h) } else { area };
    if hot {
        f.shadow(area, 12.0);
    }
    f.boxed(area, 12.0);
    let thumb = r(area.x + 1.0, area.y + 1.0, area.w - 2.0, area.h - META);
    f.card_picture(st, &it.p, thumb, 11.0);
    if it.cloud {
        let c = r(thumb.right() - 34.0, thumb.y + 8.0, 26.0, 26.0);
        f.s.fill(c, 8.0, 0x8C00_0000);
        f.icon("\u{E753}", c, 12.0, 0xFFFF_FFFF);
    }
    // category tag
    let lw = crate::ui::width(&it.c, bold(11.0)).min(thumb.w - 74.0);
    let tag = r(thumb.x + 8.0, thumb.bottom() - 30.0, lw + 27.0, 22.0);
    f.s.fill(tag, 11.0, 0xB00F_1115);
    f.s.circle(tag.x + 11.5, tag.y + 11.0, 3.5, st.color(&it.c));
    f.text(&it.c, r(tag.x + 19.0, tag.y, lw, 22.0), bold(11.0), 0xFFFF_FFFF);
    // name and reason
    let mx = area.x + 11.0;
    f.text(&it.n, r(mx, thumb.bottom() + 7.0, area.w - 22.0, 18.0), bold(12.5), t.text);
    let all_folders = (st.view == View::Library && st.library_all) || (st.view == View::Sort && st.mode == Mode::Search && st.search_all);
    let why = [if all_folders { it.f.as_str() } else { "" }, it.r.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
    f.text(&why, r(mx, thumb.bottom() + 26.0, area.w - 22.0, 17.0), text(11.5), t.text3);
    if selected {
        f.s.border(area.inset(-1.0), 13.0, t.accent, 2.5);
    } else if hot {
        f.s.border(area, 12.0, t.line2, 1.0);
    }
    if st.drag == Some(Drag::Cards) && selected {
        f.s.fill(area, 12.0, fade(t.bg, 0.6));
    }

    let p = it.p.clone();
    let hit = f.hit(it.n.clone(), area);
    hit.click(move |s| s.click_card(&p));
    let p = it.p.clone();
    hit.on.double = Some(act(move |s| {
        s.drawer = None;
        s.open_viewer(&p);
    }));
    let p = it.p.clone();
    hit.on.context = Some(Rc::new(move |s, x, y| {
        if !s.selected.contains(&p) {
            s.selected.clear();
            s.selected.insert(p.clone());
        }
        s.move_menu(x, y, false);
    }));
    let p = it.p.clone();
    hit.on.drag = Some((Drag::Cards, Some(act(move |s| {
        if !s.selected.contains(&p) {
            s.selected.clear();
            s.selected.insert(p.clone());
        }
    }))));

    if hot || selected || !st.selected.is_empty() {
        let check = r(thumb.x + 8.0, thumb.y + 8.0, 22.0, 22.0);
        f.s.fill(check, 7.0, if selected { t.accent } else { 0x4000_0000 });
        f.s.border(check, 7.0, if selected { t.accent } else { 0xFFFF_FFFF }, 2.0);
        if selected {
            f.icon("\u{E73E}", check, 12.0, 0xFFFF_FFFF);
        }
        let p = it.p.clone();
        f.hit(format!("select {}", it.n), check).click(move |s| {
            s.toggle_selected(&p);
            s.last_clicked = Some(p.clone());
        });
    }
    if hot {
        let share = r(thumb.right() - 36.0, thumb.bottom() - 36.0, 28.0, 28.0);
        f.s.fill(share, 8.0, 0xB00F_1115);
        f.icon("\u{E72D}", share, 12.0, 0xFFFF_FFFF);
        let files = if selected { st.selected.iter().cloned().collect() } else { vec![it.p.clone()] };
        let hit = f.hit(format!("drag out {}", it.n), share);
        hit.tip("Drag out: drop into Discord, a browser or a folder");
        hit.cursor = crate::ui::Cursor::Hand;
        hit.on.drag_out = Some(Rc::new(files));
    }
}

fn month_name(ym: &str) -> String {
    chrono::NaiveDate::parse_from_str(&format!("{ym}-01"), "%Y-%m-%d").map(|d| d.format("%B %Y").to_string()).unwrap_or_else(|_| "No date".into())
}

fn day_name(d: &str) -> String {
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").map(|d| d.format("%a %-d %b").to_string()).unwrap_or_default()
}

/// Months, then days, newest first.
fn timeline(st: &mut State, f: &mut Frame, view: R, x: f32, mut y: f32, w: f32) -> f32 {
    let t = f.t;
    let list = st.shown();
    if list.is_empty() {
        return f.empty(x, y, w, "\u{F0E2}", "Nothing here", "No screenshots in this view.");
    }
    let (n, cw) = columns(w, st.card);
    let row = (cw * 0.625).round() + META + GAP;
    let part = |d: &str, len: usize| d.get(..len).unwrap_or("").to_string();
    let jump = st.jump_month.take();
    let mut pinned: Option<(String, usize)> = None;
    let mut i = 0;
    while i < list.len() {
        let month = part(&st.items[list[i]].d, 7);
        let in_month = list[i..].iter().take_while(|&&k| part(&st.items[k].d, 7) == month).count();
        if jump.as_deref() == Some(month.as_str()) {
            if let Some(s) = st.scroll.get_mut("library") {
                s.offset = (s.offset + y - view.y).clamp(0.0, s.max);
                st.again = true;
            }
        }
        if y <= view.y {
            pinned = Some((month.clone(), in_month));
        }
        if f.visible(r(x, y, w, 36.0)) {
            month_heading(f, &month, in_month, x, y, w);
        }
        y += 40.0;
        let end = i + in_month;
        while i < end {
            let day = part(&st.items[list[i]].d, 10);
            let in_day = list[i..end].iter().take_while(|&&k| part(&st.items[k].d, 10) == day).count();
            if f.visible(r(x, y, w, 24.0)) {
                f.text(&format!("{} · {in_day}", day_name(&day)), r(x, y, w, 20.0), bold(12.0), t.text3);
            }
            y += 28.0;
            for k in 0..in_day {
                let area = r(x + (k % n) as f32 * (cw + GAP), y + (k / n) as f32 * row, cw, row - GAP);
                if f.visible(area) {
                    card(st, f, list[i + k], area);
                }
            }
            y += in_day.div_ceil(n) as f32 * row;
            i += in_day;
        }
        y += 12.0;
    }
    // the month you're in stays at the top
    if let Some((month, in_month)) = pinned {
        f.s.fill(r(view.x, view.y, w + (x - view.x) + 4.0, 40.0), 0.0, t.bg);
        month_heading(f, &month, in_month, x, view.y + 4.0, w);
    }
    y
}

fn month_heading(f: &mut Frame, month: &str, n: usize, x: f32, y: f32, w: f32) {
    let name = month_name(month);
    let nw = crate::ui::width(&name, display(16.0));
    f.text(&name, r(x, y, nw, 28.0), display(16.0), f.t.text);
    f.text(&format!("· {n}"), r(x + nw + 8.0, y, (w - nw - 8.0).max(0.0), 28.0), text(14.0), f.t.text3);
}

fn month_rail(st: &mut State, f: &mut Frame, area: R) {
    let t = f.t;
    let mut months: Vec<(String, usize)> = Vec::new();
    for i in st.shown() {
        let m = st.items[i].d.get(..7).unwrap_or("").to_string();
        match months.last_mut() {
            Some(last) if last.0 == m => last.1 += 1,
            _ => months.push((m, 1)),
        }
    }
    let top = f.scroll_begin(st, "months", area);
    let mut y = top;
    for (month, n) in months {
        let row = r(area.x, y, area.w - 12.0, 28.0);
        if f.visible(row) {
            if f.hover(row) {
                f.s.fill(row, 8.0, t.panel2);
            }
            f.text(&month_name(&month), r(row.x + 6.0, y, row.w - 36.0, 28.0), text(12.5), t.text2);
            f.right(&count(n), r(row.x, y, row.w - 8.0, 28.0), text(12.0), t.text3);
            f.hit(format!("month {month}"), row).click(move |s| s.jump_month = Some(month.clone()));
        }
        y += 30.0;
    }
    f.scroll_end(st, "months", area, y);
}

/// The bar along the bottom while screenshots are selected.
pub fn selection_bar(st: &mut State, f: &mut Frame, area: R) {
    let t = f.t;
    let n = st.selected.len();
    let fg = t.bg;
    let buttons: [(Btn, u8); 5] = [
        (Btn::new("Move to…").icon("\u{E8DE}").ghost(fg), 0),
        (Btn::new("Open").icon("\u{E8A7}").ghost(fg), 1),
        (Btn::new("Drag out").icon("\u{E72D}").ghost(fg), 2),
        (Btn::new("Select all").ghost(fg), 3),
        (Btn::new("").icon("\u{E711}").ghost(fg), 4),
    ];
    let label = format!("{n} selected");
    let lw = crate::ui::width(&label, bold(14.0));
    let width = 16.0 + lw + 14.0 + buttons.iter().map(|b| b.0.width() + 6.0).sum::<f32>() + 4.0;
    // too narrow for the words: icons only
    let narrow = width > area.w - 20.0;
    let buttons: Vec<(Btn, u8)> = buttons.into_iter().map(|(mut b, k)| {
        if narrow && !b.icon.is_empty() {
            b.label.clear();
        }
        (b, k)
    }).collect();
    let width = 16.0 + lw + 14.0 + buttons.iter().map(|b| b.0.width() + 6.0).sum::<f32>() + 4.0;
    let bar = r(area.x + (area.w - width) / 2.0, area.bottom() - 74.0, width, 52.0);
    f.shadow(bar, 14.0);
    f.s.fill(bar, 14.0, t.text);
    f.hit("selection bar", bar);
    f.text(&label, r(bar.x + 16.0, bar.y, lw, 52.0), bold(14.0), fg);
    let mut x = bar.x + 16.0 + lw + 14.0;
    for (b, kind) in buttons {
        let y = bar.y + 8.0;
        let w = b.width();
        let hit = f.button(&b, x, y);
        match kind {
            0 => {
                let (mx, my) = (x, y - 8.0);
                hit.click(move |s| s.move_menu(mx, my, true));
                hit.label = "Move to…".into();
            }
            1 => {
                hit.click(|s| {
                    for p in s.selected.iter().take(8).cloned().collect::<Vec<_>>() {
                        s.call("open", json!([p]), |_, _| {});
                    }
                });
            }
            2 => {
                hit.on.drag_out = Some(Rc::new(st.selected.iter().cloned().collect()));
                hit.tip("Hold and drag into Discord, a browser or a folder");
            }
            3 => {
                hit.click(|s| s.select_all());
            }
            _ => {
                hit.click(|s| s.selected.clear());
                hit.label = "Clear selection".into();
            }
        }
        x += w + 6.0;
    }
}

/// The details of one screenshot, down the right side.
pub fn drawer(st: &mut State, f: &mut Frame, area: R) {
    let t = f.t;
    let Some(it) = st.drawer.clone() else { return };
    f.shadow(area, 0.0);
    f.s.fill(area, 0.0, t.panel);
    f.s.fill(r(area.x, area.y, 1.0, area.h), 0.0, t.line);
    f.hit("drawer", area);
    f.text(&it.n, r(area.x + 16.0, area.y + 12.0, area.w - 110.0, 36.0), bold(14.0), t.text);
    let p = it.p.clone();
    f.icon_button(r(area.right() - 88.0, area.y + 12.0, 36.0, 36.0), "\u{E8A7}", "Open", true).click(move |s| s.call("open", json!([p.clone()]), |_, _| {}));
    f.icon_button(r(area.right() - 46.0, area.y + 12.0, 36.0, 36.0), "\u{E711}", "Close", true).click(|s| s.drawer = None);
    f.s.fill(r(area.x, area.y + 59.0, area.w, 1.0), 0.0, t.line);
    let body = r(area.x, area.y + 60.0, area.w, area.h - 60.0);
    let top = f.scroll_begin(st, "drawer", body);
    let (x, w) = (area.x + 16.0, area.w - 32.0);
    let mut y = top + 16.0;
    let pic = r(x, y, w, (w * 0.625).round());
    f.s.panel(pic, 10.0, t.panel2, t.line);
    f.picture(st, &it.p, 820, pic.inset(1.0), 10.0, false);
    let p = it.p.clone();
    f.hit("enlarge", pic).click(move |s| s.open_viewer(&p));
    y += pic.h + 14.0;
    f.text("Category", r(x, y, 80.0, 22.0), text(13.0), t.text3);
    f.pill(x + 90.0, y, &it.c, Some(st.color(&it.c)), w - 90.0);
    y += 30.0;
    f.text("Why", r(x, y, 80.0, 20.0), text(13.0), t.text3);
    let why = if it.r.is_empty() { "—" } else { &it.r };
    y += f.paragraph(why, x + 90.0, y, w - 90.0, text(13.0), t.text).max(20.0) + 14.0;
    let (mut bx, files) = (x, Rc::new(vec![it.p.clone()]));
    for (i, b) in [Btn::new("Move to…").icon("\u{E8DE}"), Btn::new("Show in folder").icon("\u{E8B7}"), Btn::new("Drag out").icon("\u{E72D}")].into_iter().enumerate() {
        if bx + b.width() > x + w && bx > x {
            (bx, y) = (x, y + 44.0);
        }
        let bw = b.width();
        let p = it.p.clone();
        let (mx, my) = (bx, y + 42.0);
        let hit = f.button(&b, bx, y);
        match i {
            0 => {
                hit.click(move |s| {
                    s.selected.clear();
                    s.selected.insert(p.clone());
                    s.move_menu(mx, my, false);
                });
                hit.label = "Move this…".into();
            }
            1 => {
                hit.click(move |s| s.call("reveal", json!([p.clone()]), |_, _| {}));
            }
            _ => hit.on.drag_out = Some(files.clone()),
        }
        bx += bw + 8.0;
    }
    y += 50.0;
    f.text("Text found", r(x, y, w, 20.0), bold(13.5), t.text);
    y += 26.0;
    let words = if it.t.is_empty() { "No text found in this image." } else { it.t.as_str() };
    let h = crate::ui::height(words, text(12.5), w - 24.0);
    f.s.panel(r(x, y, w, h + 20.0), 10.0, t.panel2, t.line);
    f.paragraph(words, x + 12.0, y + 10.0, w - 24.0, text(12.5), t.text2);
    y += h + 20.0;
    f.scroll_end(st, "drawer", body, y + 16.0);
}

/// The full-window picture viewer.
pub fn viewer(st: &mut State, f: &mut Frame) {
    let list = st.shown();
    let Some(at) = st.viewer.filter(|&i| i < list.len()) else {
        st.viewer = None;
        return;
    };
    let it = st.items[list[at]].clone();
    let screen = f.screen();
    f.s.fill(screen, 0.0, 0xEB08_090C);
    f.hit("viewer background", screen).click(|s| s.viewer = None);
    let room = r(f.w * 0.04, f.h * 0.04, f.w * 0.92, f.h * 0.86);
    let shown = f.picture(st, &it.p, 0, room, 10.0, false);
    // the small picture stands in until the full one is read
    if let Some(shown) = shown {
        f.hit("viewed picture", shown);
    } else {
        f.picture(st, &it.p, 820, room, 10.0, false);
    }
    f.center(&format!("{} · {} · {} / {}", it.n, it.c, at + 1, list.len()), r(0.0, f.h - 34.0, f.w, 20.0), text(13.0), 0xFFC9_CCD6);
    let round = |f: &mut Frame, area: R, glyph: &str, label: &str| {
        let hot = f.hover(area);
        f.s.fill(area, 23.0, if hot { 0x38FF_FFFF } else { 0x1FFF_FFFF });
        f.icon(glyph, area, 14.0, 0xFFFF_FFFF);
        f.hit(label.to_string(), area).cursor = crate::ui::Cursor::Hand;
    };
    for (area, glyph, label, step) in [
        (r(22.0, f.h / 2.0 - 23.0, 46.0, 46.0), "\u{E76B}", "Previous", -1),
        (r(f.w - 68.0, f.h / 2.0 - 23.0, 46.0, 46.0), "\u{E76C}", "Next", 1),
        (r(f.w - 64.0, 18.0, 46.0, 46.0), "\u{E711}", "Close viewer", 0),
    ] {
        round(f, area, glyph, label);
        if let Some(h) = f.hits.last_mut() {
            h.click(move |s| if step == 0 { s.viewer = None } else { s.step_viewer(step) });
        }
    }
}

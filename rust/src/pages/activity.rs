//! Activity: what's happening now, problems with their fixes, and everything that was moved,
//! with undo.

use super::grid::act;
use crate::gfx::{R, bold, display, r, text};
use crate::state::{Json, Menu, MenuLine, State, View, base_name, count, plural};
use crate::ui::{Btn, Control, Frame, height, width};
use chrono::{Duration, Local, NaiveDate};
use serde_json::{Value, json};

const KINDS: [&str; 4] = ["All", "Auto-sort", "By you", "Problems"];

fn job_label(kind: &str) -> &str {
    match kind {
        "preview" => "Previewing new screenshots",
        "sort" => "Sorting",
        "browse" => "Loading the library",
        "search" => "Searching",
        "fetch_cloud" => "Downloading & sorting OneDrive files",
        "rename" => "Giving files readable names",
        "dups" => "Looking for duplicates",
        "recycle" => "Moving to the Recycle Bin",
        "shrink" => "Shrinking pictures",
        "report" => "Making the report",
        "insights" => "Counting",
        "undo" => "Undoing",
        other => other,
    }
}

/// What a problem means in plain words, and the fixes to offer.
pub fn fix_for(message: &str) -> (&'static str, &'static [&'static str]) {
    let m = message.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| m.contains(w));
    if has(&["cloud file provider", "cloud operation"]) {
        ("OneDrive isn’t running, so pictures that are online-only can’t be opened.", &["Start OneDrive", "Try again"])
    } else if has(&["access is denied", "being used by another process", "os error 32", "os error 5"]) {
        ("Another program has the file open (or Windows blocked it). Close it, then try again.", &["Try again"])
    } else if has(&["can't watch"]) {
        ("This folder can’t be watched. It may have been moved, renamed or deleted.", &["Folder settings"])
    } else if has(&["couldn't read"]) {
        ("Windows couldn’t open these pictures. If they’re in OneDrive, make sure OneDrive is running.", &["Start OneDrive", "Try again"])
    } else if has(&["couldn't move"]) {
        ("The file couldn’t be moved. It may be open in another program, or the folder may be read-only.", &["Try again"])
    } else {
        ("", &["Try again"])
    }
}

fn day_label(day: &str) -> String {
    let today = Local::now().date_naive();
    match NaiveDate::parse_from_str(day, "%Y-%m-%d") {
        Ok(d) if d == today => "Today".into(),
        Ok(d) if d == today - Duration::days(1) => "Yesterday".into(),
        Ok(d) => d.format("%A %-d %B").to_string(),
        Err(_) => day.to_string(),
    }
}

/// "in 5 min", "2 h ago".
fn relative(seconds: f64) -> String {
    let d = seconds - chrono::Utc::now().timestamp() as f64;
    if d.abs() < 90.0 {
        return if d >= 0.0 { "in a minute" } else { "just now" }.into();
    }
    let minutes = (d.abs() / 60.0).round();
    let t = if minutes < 60.0 { format!("{minutes} min") } else { format!("{} h", (d.abs() / 3600.0).round()) };
    if d >= 0.0 { format!("in {t}") } else { format!("{t} ago") }
}

pub fn last_text(background: &Value) -> String {
    let at = background.s("last_sorted");
    match (at.get(11..16), at.get(5..10)) {
        (Some(time), Some(date)) => format!("Last: {} at {time}, {date}", background.n("last_count")),
        _ => "Nothing sorted yet".into(),
    }
}

impl State {
    pub fn open_activity(&mut self) {
        self.refresh_activity();
    }

    pub fn refresh_activity(&mut self) {
        self.call("activity", json!([1500]), |s, r| {
            let Ok(v) = r else { return };
            s.background = v["status"].clone();
            s.jobs = v.list("jobs").to_vec();
            s.unread = v.list("unread").to_vec();
            s.undone = v.list("undone").iter().filter_map(Value::as_str).map(String::from).collect();
            s.entries = v.list("entries").to_vec();
        });
    }

    pub fn pause(&mut self, pause: bool) {
        self.ask(if pause { "pause" } else { "resume" }, json!([]), move |s, v| {
            s.background = v;
            if pause {
                s.toast("Auto-sort paused", "Nothing moves until you resume.");
            } else {
                s.toast("Auto-sort resumed", "");
            }
            if s.view == View::Activity {
                s.refresh_activity();
            }
        });
    }

    pub fn sort_all_now(&mut self) {
        self.sorting_all = true;
        self.call("sort_all_now", json!([]), |s, r| {
            s.sorting_all = false;
            match r {
                Ok(v) => match v.as_u64().unwrap_or(0) as usize {
                    0 => s.toast("Nothing new to sort", ""),
                    n => s.toast(&format!("Sorted {}", plural(n, "screenshot")), ""),
                },
                Err(e) => s.error("That didn't work", &e),
            }
            s.refresh_activity();
        });
    }

    fn run_fix(&mut self, fix: &str) {
        match fix {
            "Start OneDrive" => self.call("start_onedrive", json!([]), |s, r| match r {
                Ok(_) => s.toast("Starting OneDrive", "Give it a minute to sign in, then press Try again."),
                Err(e) => s.error("That didn't work", &e),
            }),
            "Folder settings" => self.go(View::Settings),
            _ => self.sort_all_now(),
        }
    }

    fn fetch_cloud(&mut self, folder: String) {
        self.job_or("fetch_cloud", json!({ "folder": folder }), "Downloading & sorting OneDrive files…", |s, r| {
            match r {
                Ok(v) => {
                    let n = v.n("moved") as usize;
                    s.toast(&if n > 0 { format!("Filed {}", plural(n, "picture")) } else { "Done".into() }, "See the list below for where each one went.");
                }
                Err(e) => s.error("Couldn't finish", &e),
            }
            s.refresh_activity();
        });
        self.refresh_activity();
    }

    /// The entries the filters let through (their places in `entries`).
    pub fn filtered_entries(&self) -> Vec<usize> {
        let q = self.field_text("act_q").to_lowercase();
        (0..self.entries.len())
            .filter(|&i| {
                let e = &self.entries[i];
                let kind = e.s("kind");
                (match self.activity_kind {
                    1 => e.s("by") == "auto" && kind != "info",
                    2 => e.s("by") == "you" && kind != "info",
                    3 => kind == "error",
                    _ => true,
                }) && (self.activity_folder.is_empty() || e.s("folder") == self.activity_folder)
                    && (self.activity_category.is_empty() || e.s("cat") == self.activity_category)
                    && (q.is_empty() || format!("{} {} {}", e.s("from"), e.s("to"), e.s("msg")).to_lowercase().contains(&q))
            })
            .collect()
    }

    /// A drop-down of the folders or categories seen in the log.
    fn activity_menu(&mut self, x: f32, y: f32, folders: bool) {
        let key = if folders { "folder" } else { "cat" };
        let mut values: Vec<String> = Vec::new();
        for e in &self.entries {
            let v = e.s(key);
            if !v.is_empty() && !values.iter().any(|x| x == v) {
                values.push(v.to_string());
            }
        }
        if !folders {
            values.sort();
        }
        values.insert(0, String::new());
        let lines = values
            .into_iter()
            .map(|v| {
                let label = if v.is_empty() { if folders { "All folders" } else { "All categories" }.to_string() } else if folders { base_name(&v).to_string() } else { v.clone() };
                MenuLine::Item {
                    label,
                    icon: "",
                    swatch: (!folders && !v.is_empty()).then(|| self.color(&v)),
                    badge: None,
                    act: act(move |s| {
                        if folders {
                            s.activity_folder = v.clone();
                        } else {
                            s.activity_category = v.clone();
                        }
                        s.entries_shown = 250;
                    }),
                }
            })
            .collect();
        self.menu = Some(Menu { x, y, above: false, lines });
        self.scroll.remove("menu");
    }
}

pub fn paint(st: &mut State, f: &mut Frame, view: R) {
    let top = f.scroll_begin(st, "activity", view);
    let w = (view.w - 44.0).min(1500.0);
    let x = view.x + (view.w - w) / 2.0;
    let mut y = top + 20.0;
    let sorting = st.sorting_all;
    let controls = vec![
        Control::Button(Btn::new(if sorting { "Sorting…" } else { "Sort all folders now" }).icon(if sorting { "\u{E823}" } else { "\u{E72A}" }).enabled(!sorting), act(|s| s.sort_all_now())),
        Control::Button(Btn::new("Watch a folder").icon("\u{E710}"), act(|s| s.add_folder())),
    ];
    y += f.header(st, x, y, w, "Activity", "What auto-sort and you have done, newest first. Updates live.", controls);
    y = attention(st, f, x, y, w);
    y = status(st, f, x, y, w);
    y = filters(st, f, x, y, w);
    y = feed(st, f, x, y, w);
    f.scroll_end(st, "activity", view, y + 60.0);
}

/// Problems from the last day, and pictures not read yet, each with its fix.
fn attention(st: &mut State, f: &mut Frame, x: f32, mut y: f32, w: f32) -> f32 {
    let day_ago = (Local::now() - Duration::days(1)).format("%Y-%m-%dT%H:%M:%S").to_string();
    // one card per kind of problem: (tip, latest message, how many)
    let mut problems: Vec<(String, String, usize)> = Vec::new();
    for e in &st.entries {
        if e.s("kind") != "error" || e.s("t") < day_ago.as_str() {
            continue;
        }
        let tip = fix_for(e.s("msg")).0;
        let key = if tip.is_empty() { e.s("msg") } else { tip };
        match problems.iter_mut().find(|p| p.0 == key) {
            Some(p) => p.2 += 1,
            None => problems.push((key.to_string(), e.s("msg").to_string(), 1)),
        }
    }
    problems.truncate(3);
    let unread: Vec<Value> = st.unread.iter().filter(|u| u.n("count") > 0.0).cloned().collect();
    let fetching = st.jobs.iter().any(|j| j.s("kind") == "fetch_cloud") || st.busy();
    let amber = f.t.warn;
    let card = |f: &mut Frame, y: f32, glyph: &str, title: &str, message: &str, buttons: Vec<(Btn, crate::ui::Act)>| -> f32 {
        let t = f.t;
        let tw = w - 68.0;
        let th = height(title, bold(14.0), tw);
        let mh = height(message, text(13.0), tw);
        let h = 14.0 + th + 4.0 + mh + 10.0 + 30.0 + 14.0;
        f.s.panel(r(x, y, w, h), 14.0, crate::gfx::fade(amber, 0.08), crate::gfx::fade(amber, 0.45));
        f.icon(glyph, r(x + 16.0, y + 16.0, 22.0, 22.0), 17.0, amber);
        f.paragraph(title, x + 52.0, y + 14.0, tw, bold(14.0), t.text);
        f.paragraph(message, x + 52.0, y + 18.0 + th, tw, text(13.0), t.text2);
        let mut bx = x + 52.0;
        for (b, a) in buttons {
            bx += f.press(&b, bx, y + h - 44.0, a) + 8.0;
        }
        y + h + 14.0
    };
    for (_, message, n) in problems {
        let (tip, fixes) = fix_for(&message);
        let title = if tip.is_empty() { message.clone() } else { tip.to_string() };
        let body = if n > 1 { format!("{n} problems like this in the last day. Latest: {message}") } else { message.clone() };
        let buttons = fixes.iter().map(|&label| (Btn::new(label).mini(), act(move |s| s.run_fix(label)))).collect();
        y = card(f, y, "\u{E7BA}", &title, &body, buttons);
    }
    for u in unread {
        let (n, cloud, folder) = (u.n("count") as usize, u.n("cloud") as usize, u.s("folder").to_string());
        let title = format!("{} in {} {} been read yet", plural(n, "picture"), base_name(&folder), if n == 1 { "hasn’t" } else { "haven’t" });
        let why = if cloud > 0 {
            let who = if cloud == n { "They are".to_string() } else { format!("{} are", count(cloud)) };
            format!("{who} online-only in OneDrive, so they aren't on this PC and can't be read until they're downloaded. ")
        } else {
            String::new()
        };
        let body = format!("{why}Until then they stay loose or in “No Text”, and search can't find them. Downloading takes up space on this PC; they're read two at a time and filed.");
        let b = Btn::new(if fetching { "Working on it…" } else { "Download & sort them" }).icon("\u{E896}").mini().primary().enabled(!fetching);
        let target = folder.clone();
        y = card(f, y, "\u{E753}", &title, &body, vec![(b, act(move |s| s.fetch_cloud(target.clone())))]);
    }
    y
}

fn progress_line(f: &mut Frame, label: &str, message: &str, done: f64, total: f64, x: f32, mut y: f32, w: f32) -> f32 {
    let t = f.t;
    let amount = if total > 0.0 { format!("{} / {}", count(done as usize), count(total as usize)) } else { String::new() };
    f.text(label, r(x, y, w - 100.0, 20.0), bold(13.0), t.text);
    f.right(&amount, r(x, y, w, 20.0), text(13.0), t.text3);
    y += 22.0;
    if !message.is_empty() {
        f.text(message, r(x, y, w, 17.0), text(12.0), t.text3);
        y += 19.0;
    }
    f.s.fill(r(x, y + 2.0, w, 6.0), 3.0, t.panel2);
    let part = if total > 0.0 { (done / total).min(1.0) as f32 } else { 0.3 };
    f.s.fill(r(x, y + 2.0, w * part, 6.0), 3.0, t.accent);
    y + 18.0
}

/// "Right now", "Folders" and "Today".
fn status(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let cols = (((w + 14.0) / 294.0).floor() as usize).clamp(1, 3);
    let cw = (w - 14.0 * (cols - 1) as f32) / cols as f32;
    let place = |i: usize| (i % cols, i / cols);
    let background = st.background.clone();
    let active = background.n("active") as usize;
    let paused = background.flag("paused");
    let busy = background.s("busy").to_string();
    let jobs = st.jobs.clone();
    let state = if active == 0 { "Off" } else if paused { "Paused" } else if !busy.is_empty() || !jobs.is_empty() { "Working" } else { "Running" };
    // heights of the rows, measured as the cards are drawn
    let mut row_y = y;
    let mut row_h = 0.0f32;
    let mut row = 0;
    for i in 0..3 {
        let (col, line) = place(i);
        if line != row {
            row_y += row_h + 14.0;
            row_h = 0.0;
            row = line;
        }
        let cx = x + col as f32 * (cw + 14.0);
        let h = f.card(st, &format!("status {i}"), cx, row_y, cw, |f, st, x, y, w| {
            let t = f.t;
            match i {
                0 => {
                    let mut y = f.card_title("\u{E945}", "Right now", "", x, y, w);
                    f.s.circle(x + 5.0, y + 12.0, 5.0, if background.flag("running") { t.good } else { t.text3 });
                    f.text(state, r(x + 18.0, y, w - 18.0, 24.0), display(17.0), t.text);
                    y += 30.0;
                    if !busy.is_empty() {
                        let p = background.list("prog");
                        let at = |k: usize| p.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                        y = progress_line(f, &busy, "", at(0), at(1), x, y, w);
                    }
                    for j in &jobs {
                        let p = j.list("progress");
                        let at = |k: usize| p.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                        y = progress_line(f, job_label(j.s("kind")), j.s("message"), at(0), at(1), x, y, w);
                    }
                    if busy.is_empty() && jobs.is_empty() {
                        let waiting = if active == 0 {
                            "Turn auto-sort on for a folder in Settings.".to_string()
                        } else if paused {
                            "Paused. Nothing moves until you resume.".to_string()
                        } else {
                            format!("Waiting for new screenshots in {}", plural(active, "folder"))
                        };
                        y += f.paragraph(&waiting, x, y, w, text(13.0), t.text3) + 4.0;
                    }
                    y += f.paragraph(&last_text(&background), x, y, w, text(13.0), t.text3) + 4.0;
                    if active > 0 {
                        let b = if paused { Btn::new("Resume").icon("\u{E768}").mini().primary() } else { Btn::new("Pause").icon("\u{E769}").mini() };
                        f.press(&b, x, y + 6.0, act(move |s| s.pause(!paused)));
                        y += 40.0;
                    }
                    y
                }
                1 => {
                    let mut y = f.card_title("\u{E8B7}", "Folders", "", x, y, w);
                    let folders = background.list("folders");
                    if folders.is_empty() {
                        y += f.paragraph("No folders watched yet.", x, y, w, text(13.0), t.text3);
                    }
                    for folder in folders {
                        let (label, colour) = if !folder.flag("exists") {
                            ("Missing".to_string(), Some(t.danger))
                        } else {
                            match folder.s("mode") {
                                "instant" if folder.flag("watching") && !paused => ("Watching · instant".into(), Some(t.good)),
                                "instant" => ("Instant".into(), None),
                                "interval" => {
                                    let next = if paused { "paused".to_string() } else { relative(folder.n("next")) };
                                    (format!("Every {}h · next {next}", folder.n("hours").max(background.n("hours"))), (!paused).then_some(t.good))
                                }
                                _ => ("Off".into(), None),
                            }
                        };
                        let bw = width(&label, text(11.5)) + 18.0;
                        f.text(base_name(folder.s("path")), r(x, y, w - bw - 10.0, 30.0), bold(13.5), t.text);
                        f.badge(x + w - bw, y + 5.0, &label, colour);
                        f.hit(format!("watched {}", folder.s("path")), r(x, y, w, 30.0)).tip(folder.s("path"));
                        y += 36.0;
                    }
                    y
                }
                _ => {
                    let y = f.card_title("\u{E9D2}", "Today", "", x, y, w);
                    let today = Local::now().format("%Y-%m-%d").to_string();
                    let (mut auto, mut you, mut errors) = (0, 0, 0);
                    for e in st.entries.iter().filter(|e| e.s("t").starts_with(&today)) {
                        match (e.s("kind"), e.s("by")) {
                            ("move", "auto") => auto += 1,
                            ("move" | "rename", "you") => you += 1,
                            ("error", _) => errors += 1,
                            _ => {}
                        }
                    }
                    for (k, (n, label)) in [(auto, "sorted automatically"), (you, "moved by you"), (errors, "problems")].into_iter().enumerate() {
                        let nx = x + k as f32 * (w / 3.0);
                        f.text(&count(n), r(nx, y, w / 3.0 - 6.0, 32.0), display(24.0), if k == 2 && n > 0 { t.danger } else { t.text });
                        f.paragraph(label, nx, y + 34.0, w / 3.0 - 8.0, text(12.0), t.text3);
                    }
                    y + 74.0
                }
            }
        });
        row_h = row_h.max(h);
    }
    row_y + row_h + 16.0
}

fn filters(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let kinds: Vec<_> = KINDS
        .iter()
        .enumerate()
        .map(|(i, k)| (k.to_string(), st.activity_kind == i, act(move |s| {
            s.activity_kind = i;
            s.entries_shown = 250;
        })))
        .collect();
    let mut cx = x + f.seg(x, y, &kinds, None) + 8.0;
    let mut y = y;
    let folder = if st.activity_folder.is_empty() { "All folders".to_string() } else { base_name(&st.activity_folder).to_string() };
    let category = if st.activity_category.is_empty() { "All categories".to_string() } else { st.activity_category.clone() };
    for (label, folders) in [(folder, true), (category, false)] {
        let b = Btn::new(format!("{label}  ▾"));
        if cx + b.width() > x + w && cx > x {
            (cx, y) = (x, y + 44.0);
        }
        let bw = b.width();
        let (mx, my) = (cx, y + 40.0);
        f.press(&b, cx, y, act(move |s| s.activity_menu(mx, my, folders)));
        cx += bw + 8.0;
    }
    if x + w - cx < 160.0 {
        (cx, y) = (x, y + 44.0);
    }
    f.field(st, "act_q", r(cx, y, x + w - cx, 36.0), "Filter by file name…");
    y + 50.0
}

fn feed(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let t = f.t;
    let list = st.filtered_entries();
    if list.is_empty() {
        let message = if st.entries.is_empty() { "When screenshots are sorted, moved or renamed, they show up here." } else { "No activity matches these filters." };
        return f.empty(x, y, w, "\u{E9D9}", "Nothing here yet", message);
    }
    let shown = &list[..list.len().min(st.entries_shown)];
    // the background is drawn first, with the height from the last frame
    let last = st.heights.get("feed").copied().unwrap_or(100.0);
    f.boxed(r(x, y, w, last), 14.0);
    let start = y;
    let mut y = y + 1.0;
    let mut day = String::new();
    let mut i = 0;
    let entry = |st: &State, k: usize| st.entries[shown[k]].clone();
    while i < shown.len() {
        let e = entry(st, i);
        let d = e.s("t").get(..10).unwrap_or("").to_string();
        if d != day {
            day = d.clone();
            if f.visible(r(x, y, w, 32.0)) {
                f.s.fill(r(x + 5.0, y + 2.0, w - 10.0, 28.0), 9.0, t.panel2);
                f.text(&day_label(&d).to_uppercase(), r(x + 14.0, y, w - 28.0, 32.0), bold(11.5), t.text3);
            }
            y += 32.0;
        }
        // one sort that moved several files shows as a group with "Undo all"
        let mut j = i + 1;
        let kind = e.s("kind");
        if !e.s("batch").is_empty() && (kind == "move" || kind == "rename") {
            while j < shown.len() && st.entries[shown[j]].s("batch") == e.s("batch") && st.entries[shown[j]].s("t").starts_with(&d) {
                j += 1;
            }
        }
        let undone = st.undone.contains(e.s("batch"));
        if j - i >= 3 {
            let batch = e.s("batch").to_string();
            let open = st.open_groups.contains(&batch);
            if f.visible(r(x, y, w, 60.0)) {
                group_row(st, f, &e, &shown[i..j], undone, open, x, y, w);
            }
            y += 60.0;
            if open {
                for k in i..j {
                    y = event(st, f, k, entry(st, k), undone, x, y, w);
                }
            }
        } else {
            for k in i..j {
                let u = st.undone.contains(st.entries[shown[k]].s("batch"));
                y = event(st, f, k, entry(st, k), u, x, y, w);
            }
        }
        i = j;
    }
    let h = y - start + 1.0;
    if (h - last).abs() > 0.5 {
        st.heights.insert("feed".into(), h);
        st.again = true;
    }
    y += 12.0;
    if list.len() > st.entries_shown {
        let b = Btn::new(format!("Show more ({} older)", count(list.len() - st.entries_shown)));
        f.press(&b, x + (w - b.width()) / 2.0, y, act(|s| s.entries_shown += 500));
        y += 44.0;
    }
    y
}

#[allow(clippy::too_many_arguments)]
fn group_row(st: &State, f: &mut Frame, e: &Value, group: &[usize], undone: bool, open: bool, x: f32, y: f32, w: f32) {
    let t = f.t;
    let n = group.len();
    let mut cats: Vec<(String, usize)> = Vec::new();
    let mut weak = 0;
    for &k in group {
        let g = &st.entries[k];
        match cats.iter_mut().find(|c| c.0 == g.s("cat")) {
            Some(c) => c.1 += 1,
            None => cats.push((g.s("cat").to_string(), 1)),
        }
        weak += usize::from(g.s("conf") == "weak");
    }
    cats.sort_by(|a, b| b.1.cmp(&a.1));
    let top = cats.iter().take(3).map(|c| format!("{} {}", c.0, c.1)).collect::<Vec<_>>().join(" · ");
    f.s.fill(r(x + 5.0, y + 3.0, w - 10.0, 54.0), 11.0, t.panel2);
    f.s.fill(r(x + 1.0, y, w - 2.0, 1.0), 0.0, t.line);
    let ic = r(x + 14.0, y + 10.0, 40.0, 40.0);
    f.s.fill(ic, 10.0, t.accent_soft);
    f.icon("\u{E81E}", ic, 15.0, t.accent);
    let toggle = Btn::new(if open { "Hide" } else { "Show" }).mini();
    let undo = Btn::new(format!("Undo all {n}")).icon("\u{E7A7}").mini();
    let acts = toggle.width() + if undone { 0.0 } else { undo.width() + 6.0 };
    let right = x + w - 14.0 - acts;
    f.right(e.s("t").get(11..16).unwrap_or(""), r(right - 58.0, y, 48.0, 60.0), text(12.0), t.text3);
    let tx = x + 66.0;
    let room = (right - 66.0 - tx).max(40.0);
    let folder = e.s("folder");
    let title = format!("{} {n} screenshots{}", if e.s("kind") == "rename" { "Renamed" } else { "Sorted" }, if folder.is_empty() { String::new() } else { format!(" in {}", base_name(folder)) });
    let tw = width(&title, bold(13.5)).min(room);
    f.text(&title, r(tx, y + 10.0, tw, 20.0), bold(13.5), t.text);
    let mut bx = tx + tw + 8.0;
    let mut badge = |f: &mut Frame, label: &str, c: Option<u32>| {
        if bx + width(label, text(11.5)) + 18.0 < right - 66.0 {
            bx += f.badge(bx, y + 10.0, label, c) + 6.0;
        }
    };
    badge(f, if e.s("by") == "auto" { "Auto" } else { "You" }, (e.s("by") != "auto").then_some(t.accent));
    if undone {
        badge(f, "Undone", None);
    }
    if weak > 0 {
        badge(f, &format!("{weak} to check"), Some(t.warn));
    }
    f.text(&top, r(tx, y + 31.0, room, 18.0), text(12.5), t.text3);
    let batch = e.s("batch").to_string();
    let b = batch.clone();
    let tw = f.press(&toggle, right, y + 15.0, act(move |s| {
        if !s.open_groups.remove(&b) {
            s.open_groups.insert(b.clone());
        }
    }));
    if !undone {
        f.press(&undo, right + tw + 6.0, y + 15.0, act(move |s| {
            let batch = batch.clone();
            s.confirm("Undo this whole sort?", &format!("Put all {n} screenshots back where they were before this sort. Auto-sort will leave them alone afterwards."), "Undo all", false, move |s| {
                s.call("undo_batch", json!([batch.clone()]), |s, r| match r {
                    Ok(v) => {
                        s.toast(&format!("Moved {} back", plural(v.as_u64().unwrap_or(0) as usize, "screenshot")), "");
                        s.refresh_activity();
                        s.refresh_review_count();
                    }
                    Err(e) => s.error("Couldn't undo that sort", &e),
                });
            });
        }));
    }
}

/// One line of the log; returns the y below it.
#[allow(clippy::too_many_arguments)]
fn event(st: &mut State, f: &mut Frame, key: usize, e: Value, batch_undone: bool, x: f32, y: f32, w: f32) -> f32 {
    let t = f.t;
    let kind = e.s("kind").to_string();
    let h = match kind.as_str() {
        "info" => 30.0,
        "error" => 90.0,
        _ => 72.0,
    };
    if !f.visible(r(x, y, w, h)) {
        return y + h;
    }
    f.s.fill(r(x + 1.0, y, w - 2.0, 1.0), 0.0, t.line);
    let time = e.s("t").get(11..16).unwrap_or("").to_string();
    if kind == "info" {
        f.icon("\u{E823}", r(x + 14.0, y, 18.0, h), 12.0, t.text3);
        f.text(e.s("msg"), r(x + 40.0, y, w - 120.0, h), text(12.5), t.text3);
        f.right(&time, r(x, y, w - 14.0, h), text(12.0), t.text3);
        return y + h;
    }
    if kind == "error" {
        let (tip, fixes) = fix_for(e.s("msg"));
        let ic = r(x + 14.0, y + 12.0, 40.0, 40.0);
        f.s.fill(ic, 10.0, crate::gfx::fade(t.danger, 0.15));
        f.icon("\u{E7BA}", ic, 15.0, t.danger);
        let tx = x + 66.0;
        f.text(e.s("msg"), r(tx, y + 8.0, w - 140.0, 20.0), bold(13.5), t.danger);
        let sub = if tip.is_empty() { base_name(e.s("folder")).to_string() } else { tip.to_string() };
        f.text(&sub, r(tx, y + 29.0, w - 140.0, 18.0), text(12.5), t.text3);
        let mut bx = tx;
        for &label in fixes {
            bx += f.press(&Btn::new(label).mini(), bx, y + 52.0, act(move |s| s.run_fix(label))) + 6.0;
        }
        let file = e.s("file").to_string();
        if !file.is_empty() {
            f.press(&Btn::new("Show").icon("\u{E8A7}").mini(), bx, y + 52.0, act(move |s| s.call("reveal", json!([file.clone()]), |_, _| {})));
        }
        f.right(&time, r(x, y + 8.0, w - 14.0, 20.0), text(12.0), t.text3);
        return y + h;
    }
    let (from, to) = (e.s("from").to_string(), e.s("to").to_string());
    let pic = r(x + 14.0, y + 8.5, 88.0, 55.0);
    f.picture(st, &to, 160, pic, 7.0, true);
    let target = to.clone();
    f.hit(format!("open entry {key}"), pic).click(move |s| s.call("open", json!([target.clone()]), |_, _| {}));
    let undo = Btn::new("Undo").icon("\u{E7A7}").mini();
    let show = Btn::new("Show").icon("\u{E8A7}").mini();
    let can_undo = kind != "undo" && !batch_undone;
    // narrow windows get icons only
    let (undo, show) = if w < 640.0 { (Btn { label: String::new(), ..undo }, Btn { label: String::new(), ..show }) } else { (undo, show) };
    let acts = show.width() + if can_undo { undo.width() + 4.0 } else { 0.0 };
    let right = x + w - 14.0 - acts;
    f.right(&time, r(right - 56.0, y, 46.0, h), text(12.0), t.text3);
    let tx = x + 114.0;
    let room = (right - 66.0 - tx).max(40.0);
    let name = base_name(&to);
    let nw = width(name, bold(13.5)).min((room - 60.0).max(60.0));
    f.text(name, r(tx, y + 16.0, nw, 20.0), bold(13.5), t.text);
    let mut bx = tx + nw + 8.0;
    if bx + 44.0 < right - 60.0 {
        bx += f.badge(bx, y + 16.0, if e.s("by") == "auto" { "Auto" } else { "You" }, (e.s("by") != "auto").then_some(t.accent)) + 6.0;
        if kind == "move" && e.s("conf") == "weak" && bx + 52.0 < right - 60.0 {
            f.badge(bx, y + 16.0, "Check", Some(t.warn));
        }
    }
    let folder = e.s("folder");
    let place = if folder.is_empty() { String::new() } else { format!(" · {}", base_name(folder)) };
    let ly = y + 39.0;
    match kind.as_str() {
        "rename" => f.text(&format!("Renamed from {}{place}", base_name(&from)), r(tx, ly, room, 18.0), text(12.5), t.text3),
        "undo" => {
            let parent = to.rsplit_once(['\\', '/']).map_or("", |p| p.0);
            let dir = base_name(parent);
            let where_ = if dir == base_name(folder) { String::new() } else { place.clone() };
            f.text(&format!("Moved back to {dir}{where_} · auto-sort will leave it alone"), r(tx, ly, room, 18.0), text(12.5), t.text3);
        }
        _ => {
            let cat = e.s("cat");
            f.text("→", r(tx, ly, 14.0, 18.0), text(12.5), t.text3);
            f.s.fill(r(tx + 18.0, ly + 5.0, 8.0, 8.0), 3.0, st.color(cat));
            let why = e.s("why");
            let line = format!("{cat}{}{place}", if why.is_empty() { String::new() } else { format!(" · {why}") });
            f.text(&line, r(tx + 31.0, ly, (room - 31.0).max(10.0), 18.0), text(12.5), t.text3);
        }
    }
    let mut ax = right;
    if can_undo {
        let (from, to) = (from.clone(), to.clone());
        ax += f.press(&undo, ax, y + 21.0, act(move |s| {
            let to2 = to.clone();
            s.call("undo_one", json!([from.clone(), to.clone()]), move |s, r| match r {
                Ok(_) => {
                    s.toast("Moved back", base_name(&to2));
                    s.refresh_activity();
                }
                Err(e) => s.error("Couldn't undo that", &e),
            });
        })) + 4.0;
    }
    f.press(&show, ax, y + 21.0, act(move |s| s.call("reveal", json!([to.clone()]), |_, _| {})));
    y + h
}


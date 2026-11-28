//! Review: screenshots that didn't clearly fit. A number files one, and teaches the rules.

use super::grid::act;
use crate::gfx::{R, bold, r, text};
use crate::state::{Item, Json, Menu, MenuLine, State, View, count, items_of};
use crate::ui::{Btn, Control, Frame, height, width};
use serde_json::{Value, json};
use std::rc::Rc;

const TABS: [&str; 3] = ["Unmatched", "Worth a second look", "No text"];
const WEAK: usize = 1;
const ROW: f32 = 54.0;

impl State {
    pub fn refresh_review_count(&mut self) {
        self.call("review_count", json!([]), |s, r| {
            if let Ok(c) = r {
                s.review_count = (c.n("other") + c.n("weak")) as usize;
            }
        });
    }

    pub fn open_review(&mut self) {
        self.review = None;
        self.ask("review", json!([]), |s, v| {
            if s.view != View::Review {
                return;
            }
            let lists = [items_of(&v["other"]), items_of(&v["weak"]), items_of(&v["notext"])];
            if lists[s.review_tab].is_empty() {
                s.review_tab = lists.iter().position(|l| !l.is_empty()).unwrap_or(2);
            }
            s.review = Some(lists);
            s.review_to(0);
            s.refresh_review_count();
        });
    }

    pub fn review_current(&self) -> Option<&Item> {
        self.review.as_ref()?[self.review_tab].get(self.review_index)
    }

    /// Shows the `index`th of the open tab (kept inside the list).
    pub fn review_to(&mut self, index: isize) {
        let n = self.review.as_ref().map_or(0, |r| r[self.review_tab].len());
        self.review_index = index.clamp(0, n.saturating_sub(1) as isize) as usize;
        self.review_text = false;
        self.scroll.remove("review-stage");
        // keep it in view in the list
        let y = self.review_index as f32 * ROW;
        let list = self.scroll.entry("review-list".into()).or_default();
        if y < list.offset {
            list.offset = y;
        } else if y + ROW > list.offset + list.view && list.view > 0.0 {
            list.offset = y + ROW - list.view;
        }
        self.ask_local_model();
    }

    fn drop_current(&mut self) {
        if let Some(r) = &mut self.review {
            if self.review_index < r[self.review_tab].len() {
                r[self.review_tab].remove(self.review_index);
            }
        }
        self.review_to(self.review_index as isize);
        self.refresh_review_count();
    }

    /// "Looks right".
    pub fn review_ok(&mut self) {
        let Some(path) = self.review_current().map(|i| i.p.clone()) else { return };
        if self.review_tab == WEAK {
            self.ask("review_ok", json!([[path]]), |s, _| s.refresh_review_count());
        }
        self.drop_current();
    }

    /// Files the screenshot on screen into `category`.
    pub fn review_file(&mut self, category: &str) {
        let Some(it) = self.review_current().cloned() else { return };
        if category == it.c {
            return self.review_ok();
        }
        let category = category.to_string();
        let data = &self.rules["data"];
        let special = category == data["fallback"].as_str().unwrap_or("Other") || category == data["no_text"].as_str().unwrap_or("No Text");
        let learn = self.settings["learn_words"].as_bool() != Some(false) && !special && it.t.trim().chars().count() >= 15;
        self.drop_current();
        self.ask("move", json!([[it.p.clone()], category.clone()]), move |s, moved| {
            let Some(to) = moved[&it.p].as_str().map(String::from) else {
                s.error("Couldn't move it", "It may be open in another program.");
                s.open_review();
                return;
            };
            let (from, name) = (it.p.clone(), category.clone());
            let target = to.clone();
            let done = move |s: &mut State, learned: Vec<String>| {
                let sub = if learned.is_empty() { String::new() } else { format!("Learned: {}", learned.join(", ")) };
                let (from, to) = (from.clone(), target.clone());
                s.toast_action(&format!("Filed in {category}"), &sub, "Undo", move |s| {
                    s.ask("undo_one", json!([from.clone(), to.clone()]), |s, _| s.open_review());
                });
                s.refresh_review_count();
            };
            if !learn {
                return done(s, vec![]);
            }
            // two telling words go into the category you picked
            s.call("suggest", json!([[to], name.clone()]), move |s, r| {
                let words: Vec<String> = r.ok().and_then(|v| v.as_array().map(|a| a.iter().take(2).filter_map(Value::as_str).map(String::from).collect())).unwrap_or_default();
                if words.is_empty() {
                    return done(s, words);
                }
                s.call("add_keywords", json!([name, words.clone(), 1]), move |s, r| match r {
                    Ok(rules) => {
                        s.rules = rules;
                        done(s, words);
                    }
                    Err(_) => done(s, vec![]),
                });
            });
        });
    }

    fn ask_local_model(&mut self) {
        if !self.settings.flag("local_ai") || self.settings.s("local_model").is_empty() {
            return;
        }
        let Some(path) = self.review_current().map(|i| i.p.clone()) else { return };
        if self.ai.contains_key(&path) || !self.ai_asking.insert(path.clone()) {
            return;
        }
        self.call("local_suggest", json!([path.clone()]), move |s, r| {
            s.ai_asking.remove(&path);
            s.ai.insert(path, r);
        });
    }

    fn review_more_menu(&mut self, x: f32, y: f32) {
        let mut lines = vec![MenuLine::Label("File it in".into())];
        for name in self.all_category_names() {
            let to = name.clone();
            lines.push(MenuLine::Item { label: name.clone(), icon: "", swatch: Some(self.color(&name)), badge: None, act: act(move |s| s.review_file(&to)) });
        }
        lines.push(MenuLine::Separator);
        lines.push(MenuLine::Item {
            label: "New category…".into(),
            icon: "\u{E710}",
            swatch: None,
            badge: None,
            act: act(|s| s.prompt("New category", "Name for the new category:", "", |s, n| s.review_file(&n))),
        });
        self.menu = Some(Menu { x, y, above: true, lines });
        self.scroll.remove("menu");
    }
}

pub fn paint(st: &mut State, f: &mut Frame, view: R) {
    let (x, w) = (view.x + 22.0, view.w - 44.0);
    let learn = st.settings["learn_words"].as_bool() != Some(false);
    let top = f.scroll_begin(st, "review", view);
    let mut y = top + 20.0;
    let controls = vec![Control::Switch("Learn from my choices".into(), learn, act(move |s| {
        s.save_settings(json!({ "learn_words": !learn }), if learn { "Choices won’t add keywords" } else { "Your choices will teach the rules" });
    }))];
    y += f.header(st, x, y, w, "Review", "Screenshots that didn't clearly fit a category. Press a number to file one; your choice teaches the rules.", controls);

    let Some(lists) = &st.review else {
        y = f.empty(x, y, w, "", "", "Loading…");
        f.scroll_end(st, "review", view, y);
        return;
    };
    let tabs: Vec<_> = TABS
        .iter()
        .enumerate()
        .map(|(i, name)| (format!("{name}  {}", count(lists[i].len())), st.review_tab == i, act(move |s| {
            s.review_tab = i;
            s.review_to(0);
        })))
        .collect();
    f.seg(x, y, &tabs, None);
    y += 48.0;
    let n = lists[st.review_tab].len();
    if n == 0 {
        let message = ["Every screenshot matched a category.", "No close calls to check.", "No pictures without text."][st.review_tab];
        y = f.empty(x, y, w, "\u{E73E}", "All clear", message);
        f.scroll_end(st, "review", view, y);
        return;
    }
    // two columns; one above the other when narrow
    let wide = view.w > 760.0;
    let list_h = if wide { (view.bottom() - y - 20.0).max(320.0) } else { 220.0 };
    let list_area = r(x, y, if wide { 240.0 } else { w }, list_h);
    let (sx, sy, sw) = if wide { (x + 256.0, y, w - 256.0) } else { (x, y + list_h + 16.0, w) };
    list(st, f, list_area);
    let bottom = stage(st, f, view, sx, sy, sw);
    f.scroll_end(st, "review", view, bottom.max(if wide { y + list_h } else { bottom }) + 20.0);
}

fn list(st: &mut State, f: &mut Frame, area: R) {
    let t = f.t;
    f.boxed(area, 14.0);
    let inner = area.inset(6.0);
    let top = f.scroll_begin(st, "review-list", inner);
    let tab = st.review_tab;
    let n = st.review.as_ref().map_or(0, |r| r[tab].len());
    let first = ((inner.y - top) / ROW).floor().max(0.0) as usize;
    for i in first..n {
        let row = r(inner.x, top + i as f32 * ROW, inner.w - 8.0, ROW - 2.0);
        if row.y > inner.bottom() {
            break;
        }
        let Some(it) = st.review.as_ref().map(|r| r[tab][i].clone()) else { break };
        if i == st.review_index {
            f.s.fill(row, 9.0, t.accent_soft);
        } else if f.hover(row) {
            f.s.fill(row, 9.0, t.panel2);
        }
        let pic = r(row.x + 6.0, row.y + 6.0, 64.0, 40.0);
        if it.cloud {
            f.s.fill(pic, 6.0, t.panel2);
        } else {
            f.picture(st, &it.p, 160, pic, 6.0, true);
        }
        f.text(&it.n, r(row.x + 79.0, row.y + 8.0, row.w - 85.0, 18.0), bold(12.0), t.text);
        f.text(&it.f, r(row.x + 79.0, row.y + 26.0, row.w - 85.0, 17.0), text(12.0), t.text3);
        f.hit(format!("review {}", it.n), row).click(move |s| s.review_to(i as isize));
    }
    f.scroll_end(st, "review-list", inner, top + n as f32 * ROW);
}

fn stage(st: &mut State, f: &mut Frame, view: R, x: f32, y: f32, w: f32) -> f32 {
    let Some(it) = st.review_current().cloned() else { return y };
    let weak = st.review_tab == WEAK;
    let n = st.review.as_ref().map_or(0, |r| r[st.review_tab].len());
    let ai_on = st.settings.flag("local_ai") && !st.settings.s("local_model").is_empty();
    let mut bottom = y;
    f.card(st, "review-stage", x, y, w, |f, st, x, mut y, w| {
        let t = f.t;
        let pic = r(x - 2.0, y - 2.0, w + 4.0, (view.h * 0.52).clamp(240.0, 640.0));
        f.s.fill(pic, 10.0, t.panel2);
        if it.cloud {
            f.empty(pic.x, pic.y + pic.h / 2.0 - 110.0, pic.w, "\u{E753}", "", "Online-only in OneDrive: no preview until it’s downloaded.");
        } else if f.picture(st, &it.p, 1400, pic.inset(4.0), 8.0, false).is_some() {
            let p = it.p.clone();
            let hit = f.hit("review picture", pic);
            hit.tip("Double-click to open");
            hit.on.double = Some(act(move |s| s.call("open", json!([p.clone()]), |_, _| {})));
        }
        y += pic.h + 12.0;
        // name · folder · now in (category)
        let line = format!("{} · {} · now in", it.n, it.f);
        let lw = width(&line, bold(13.0)).min(w - 150.0);
        f.text(&line, r(x, y, lw, 22.0), bold(13.0), t.text2);
        f.pill(x + lw + 8.0, y, &it.c, Some(st.color(&it.c)), (w - lw - 8.0).max(60.0));
        y += 28.0;
        let reason = format!("{}: {}", if weak { "Filed automatically, but it was a close call" } else { "Why it’s here" }, if it.r.is_empty() { "—" } else { &it.r });
        y += f.paragraph(&reason, x, y, w, text(13.0), t.text2) + 8.0;
        if !it.t.is_empty() {
            let label = if st.review_text { "▾ Text found" } else { "▸ Text found" };
            let lw = width(label, text(13.0));
            f.text(label, r(x, y, lw, 20.0), text(13.0), t.text3);
            f.hit("Text found", r(x, y, lw, 20.0)).click(|s| s.review_text = !s.review_text);
            y += 26.0;
            if st.review_text {
                let h = height(&it.t, text(12.5), w - 24.0);
                f.s.panel(r(x, y, w, h + 20.0), 10.0, t.panel2, t.line);
                f.paragraph(&it.t, x + 12.0, y + 10.0, w - 24.0, text(12.5), t.text2);
                y += h + 28.0;
            }
        }
        // what the local model thinks
        let mut suggested = None;
        if ai_on {
            let bar = r(x, y + 4.0, w, 38.0);
            f.s.fill(bar, 10.0, t.accent_soft);
            f.icon("\u{E99A}", r(x + 10.0, bar.y, 20.0, 38.0), 14.0, t.accent);
            let tx = x + 38.0;
            match st.ai.get(&it.p).cloned() {
                None => f.text("Local AI is looking at this one…", r(tx, bar.y, w - 48.0, 38.0), text(13.0), t.text),
                Some(Err(e)) => {
                    let b = Btn::new("Try again").mini();
                    f.text(&format!("Local AI: {e}"), r(tx, bar.y, w - 58.0 - b.width(), 38.0), text(13.0), t.text3);
                    let p = it.p.clone();
                    f.press(&b, bar.right() - b.width() - 6.0, bar.y + 4.0, act(move |s| {
                        s.ai.remove(&p);
                        s.review_to(s.review_index as isize);
                    }));
                }
                Some(Ok(a)) => {
                    let c = a.s("c").to_string();
                    suggested = Some(c.clone());
                    let says = "Local AI suggests";
                    let sw = width(says, text(13.0));
                    f.text(says, r(tx, bar.y, sw, 38.0), text(13.0), t.text);
                    let b = Btn::new("Use it (A)").mini().primary();
                    let here = c == it.c;
                    let right = if here { 150.0 } else { b.width() + 12.0 };
                    let pw = f.pill(tx + sw + 8.0, bar.y + 8.0, &c, Some(st.color(&c)), (w - sw - 56.0 - right).max(60.0));
                    let why = a.s("why");
                    let wx = tx + sw + pw + 16.0;
                    f.text(why, r(wx, bar.y, (bar.right() - right - wx - 4.0).max(0.0), 38.0), text(12.5), t.text3);
                    if here {
                        f.right("(where it already is)", r(bar.right() - 156.0, bar.y, 146.0, 38.0), text(12.5), t.text3);
                    } else {
                        f.press(&b, bar.right() - b.width() - 6.0, bar.y + 4.0, act(move |s| s.review_file(&c)));
                    }
                }
            }
            y += 50.0;
        }
        // the number keys
        let mut keys: Vec<(String, String, Option<u32>, u8)> = Vec::new();
        if weak {
            keys.push(("↵".into(), "Looks right".into(), None, 1));
        }
        for (i, name) in st.category_names().into_iter().take(9).enumerate() {
            let c = st.color(&name);
            keys.push(((i + 1).to_string(), name, Some(c), 0));
        }
        keys.push(("…".into(), "Other category…".into(), None, 2));
        let cols = (((w + 8.0) / 198.0).floor() as usize).max(1);
        let kw = (w - 8.0 * (cols - 1) as f32) / cols as f32;
        y += 6.0;
        for (i, (key, label, swatch, kind)) in keys.iter().enumerate() {
            let area = r(x + (i % cols) as f32 * (kw + 8.0), y + (i / cols) as f32 * 46.0, kw, 38.0);
            let hot = f.hover(area);
            let picked = *kind == 0 && suggested.as_deref() == Some(label.as_str());
            f.s.panel(area, 10.0, if hot { t.accent_soft } else { t.panel2 }, if hot || picked { t.accent } else if *kind == 1 { t.good } else { t.line });
            let cap = r(area.x + 10.0, area.y + 9.0, 20.0, 20.0);
            f.s.panel(cap, 6.0, t.panel, t.line);
            f.center(key, cap, bold(11.0), t.text2);
            let mut tx = cap.right() + 9.0;
            if let Some(c) = swatch {
                f.s.fill(r(tx, area.y + 14.5, 9.0, 9.0), 3.0, *c);
                tx += 18.0;
            }
            f.text(label, r(tx, area.y, area.right() - tx - 8.0, 38.0), text(13.5), t.text);
            let (label, kind) = (label.clone(), *kind);
            let (mx, my) = (area.x, area.y - 8.0);
            f.hit(label.clone(), area).click(move |s| match kind {
                1 => s.review_ok(),
                2 => s.review_more_menu(mx, my),
                _ => s.review_file(&label),
            });
        }
        y += keys.len().div_ceil(cols) as f32 * 46.0 + 6.0;
        // moving through the queue
        let mut bx = x;
        let files = Rc::new(vec![it.p.clone()]);
        for (k, b) in [Btn::new("Back").icon("\u{E76B}"), Btn::new("Skip").icon("\u{E76C}"), Btn::new("Show in folder").icon("\u{E8A7}"), Btn::new("Drag out").icon("\u{E72D}")].into_iter().enumerate() {
            let b = b.mini();
            if bx + b.width() > x + w && bx > x {
                (bx, y) = (x, y + 36.0);
            }
            let bw = b.width();
            let p = it.p.clone();
            let hit = f.button(&b, bx, y);
            match k {
                0 => {
                    hit.click(|s| s.review_to(s.review_index as isize - 1));
                }
                1 => {
                    hit.click(|s| s.review_to(s.review_index as isize + 1));
                }
                2 => {
                    hit.click(move |s| s.call("reveal", json!([p.clone()]), |_, _| {}));
                }
                _ => hit.on.drag_out = Some(files.clone()),
            }
            bx += bw + 8.0;
        }
        y += 38.0;
        let note = format!("{} of {} · keys 1–9 file it{}, ← → move, S skips", st.review_index + 1, count(n), if ai_on { ", A uses the AI pick" } else { "" });
        y += f.paragraph(&note, x, y, w, text(12.5), t.text3);
        bottom = y;
        y
    });
    bottom + 18.0
}

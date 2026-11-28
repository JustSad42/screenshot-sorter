//! Categories: the keyword rules, and ideas for new categories from what's in "Other".

use super::grid::act;
use crate::gfx::{R, bold, display, mono, r, text};
use crate::state::{Json, State, base_name, count, plural};
use crate::ui::{Btn, Control, Drag, Frame, width};
use regex::Regex;
use serde_json::{Value, json};
use std::rc::Rc;
use std::sync::LazyLock;

const WEIGHTS: [(f64, &str); 4] = [(0.5, "½"), (1.0, "1"), (2.0, "2"), (3.0, "3")];

fn word_and_weight(k: &Value) -> (String, f64) {
    match k.as_str() {
        Some(s) => (s.to_string(), 1.0),
        None => (k.s("k").to_string(), k["w"].as_f64().unwrap_or(1.0)),
    }
}

/// A pattern as people read it: without the word-edge marks and escapes.
pub fn readable(pattern: &str) -> String {
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\([^\w\s])").expect("regex"));
    ESCAPE.replace_all(&pattern.replace(r"\b", ""), "$1").into_owned()
}

/// The pattern stored for what was typed: a whole word or phrase, unless it already is a pattern.
pub fn pattern(typed: &str, regex: bool) -> Result<String, String> {
    let p = if regex { typed.to_string() } else { format!(r"\b{}\b", regex::escape(typed)) };
    Regex::new(&p).map_err(|e| e.to_string().lines().last().unwrap_or("").to_string())?;
    Ok(p)
}

impl State {
    /// The category being edited (the first one if the chosen one is gone).
    fn editing_index(&self) -> Option<usize> {
        let list = self.rules["data"].list("categories");
        list.iter().position(|c| c.s("name") == self.edit_category).or((!list.is_empty()).then_some(0))
    }

    /// Changes the rules, saves them and takes the saved copy back.
    pub fn change_rules(&mut self, change: impl FnOnce(&mut Vec<Value>)) {
        let mut data = self.rules["data"].clone();
        let Some(list) = data["categories"].as_array_mut() else { return };
        change(list);
        self.rules["data"] = data.clone(); // shown at once
        self.call("save_rules", json!([data]), |s, r| match r {
            Ok(v) => s.rules = v,
            Err(e) => {
                s.error("Could not save", &e);
                let saved = s.now("get_rules", json!([]));
                s.rules = saved;
            }
        });
    }

    fn change_category(&mut self, index: usize, change: impl FnOnce(&mut Value)) {
        self.change_rules(|list| {
            if let Some(c) = list.get_mut(index) {
                change(c);
            }
        });
    }

    fn add_keyword(&mut self) {
        let typed = self.field_text("kw_new");
        let Some(index) = self.editing_index() else { return };
        if typed.is_empty() {
            return;
        }
        match pattern(&typed, self.keyword_regex) {
            Ok(p) => {
                let w = self.keyword_weight;
                self.set_field("kw_new", "");
                self.change_category(index, |c| {
                    if let Some(k) = c["keywords"].as_array_mut() {
                        k.push(if w == 1.0 { json!(p) } else { json!({"k": p, "w": w}) });
                    }
                });
            }
            Err(e) => self.error("That pattern is not valid", &e),
        }
    }

    /// Enter in the new-keyword box.
    pub fn keyword_entered(&mut self) {
        self.add_keyword();
    }

    fn find_ideas(&mut self) {
        self.job("ideas", json!({}), "Looking through Other…", |s, r| {
            if r.list("ideas").is_empty() {
                s.toast("No clear ideas", if r.n("other") < 20.0 { "There are only a few screenshots in Other." } else { "Nothing stands out in Other right now." });
            }
            for idea in r.list("ideas") {
                s.set_field(&format!("idea:{}", idea.s("word")), idea.s("name"));
            }
            s.idea_words.clear();
            s.ideas = Some(r);
        });
    }

    fn make_category(&mut self, word: String) {
        let Some(idea) = self.ideas.as_ref().and_then(|i| i.list("ideas").iter().find(|x| x.s("word") == word)) else { return };
        let name = self.field_text(&format!("idea:{word}"));
        let ticked = |w: &str, default: bool| *self.idea_words.get(&(word.clone(), w.to_string())).unwrap_or(&default);
        let mut words: Vec<String> = Vec::new();
        if ticked(&word, true) {
            words.push(word.clone());
        }
        words.extend(idea.list("also").iter().filter_map(Value::as_str).filter(|w| ticked(w, false)).map(String::from));
        if name.is_empty() || words.is_empty() {
            return self.error("Give it a name and keep at least one word", "");
        }
        self.job_or("make_category", json!({"name": name.clone(), "words": words}), &format!("Making “{name}”…"), move |s, r| match r {
            Ok(r) => {
                s.rules = r["rules"].clone();
                s.edit_category = name.clone();
                if let Some(list) = s.ideas.as_mut().and_then(|i| i["ideas"].as_array_mut()) {
                    list.retain(|x| x.s("word") != word);
                }
                let moved = r.n("moved") as usize;
                let sub = if moved > 0 { format!("Moved {} from Other. Undo all from Activity.", plural(moved, "screenshot")) } else { "No screenshots in Other matched yet.".into() };
                s.toast(&format!("Made “{name}”"), &sub);
            }
            Err(e) => s.error("Couldn't make it", &e),
        });
    }
}

pub fn paint(st: &mut State, f: &mut Frame, view: R) {
    let top = f.scroll_begin(st, "categories", view);
    let w = (view.w - 44.0).min(1500.0);
    let x = view.x + (view.w - w) / 2.0;
    let mut y = top + 20.0;
    let add = Control::Button(Btn::new("New category").icon("\u{E710}").primary(), act(|s| {
        s.prompt("New category", "Name for the new category:", "", |s, n| {
            s.edit_category = n.clone();
            s.change_rules(|list| list.push(json!({"name": n, "min_score": 2, "keywords": []})));
        });
    }));
    y += f.header(st, x, y, w, "Categories", "A screenshot goes to the category whose keywords add up to the most points. Drag to reorder - higher wins ties.", vec![add]);
    y += f.card(st, "ideas", x, y, w, ideas) + 16.0;

    let wide = view.w > 760.0;
    let list_w = if wide { 290.0 } else { w };
    let list_bottom = list(st, f, x, y, list_w);
    let (ex, ey, ew) = if wide { (x + list_w + 16.0, y, w - list_w - 16.0) } else { (x, list_bottom + 16.0, w) };
    let editor_bottom = match st.editing_index() {
        Some(i) => ey + f.card(st, "editor", ex, ey, ew, |f, st, x, y, w| editor(f, st, i, x, y, w)),
        None => ey,
    };
    f.scroll_end(st, "categories", view, list_bottom.max(editor_bottom) + 60.0);
}

fn ideas(f: &mut Frame, st: &mut State, x: f32, mut y: f32, w: f32) -> f32 {
    let t = f.t;
    let find = Btn::new(if st.ideas.is_some() { "Look again" } else { "Find ideas" }).icon("\u{E721}").enabled(!st.busy());
    f.card_title("\u{EA80}", "Ideas from Other", "", x, y + 7.0, w - find.width());
    f.press(&find, x + w - find.width(), y, act(|s| s.find_ideas()));
    y += 44.0;
    y += f.paragraph("Words that show up in many “Other” screenshots but rarely in sorted ones. Make one a category and the matching screenshots move there.", x, y, w, text(13.0), t.text3);
    let Some(found) = st.ideas.clone() else { return y };
    let list = found.list("ideas");
    y += 12.0;
    if list.is_empty() {
        return y + f.paragraph(&format!("Nothing stands out in Other ({}).", plural(found.n("other") as usize, "screenshot")), x, y, w, text(13.0), t.text3);
    }
    let cols = (((w + 12.0) / 332.0).floor() as usize).max(1);
    let cw = (w - 12.0 * (cols - 1) as f32) / cols as f32;
    let mut row_h = 0.0f32;
    for (n, idea) in list.iter().enumerate() {
        let (col, cx) = (n % cols, x + (n % cols) as f32 * (cw + 12.0));
        if col == 0 && n > 0 {
            y += row_h + 12.0;
            row_h = 0.0;
        }
        let word = idea.s("word").to_string();
        let h = f.card(st, &format!("idea card {word}"), cx, y, cw, |f, st, x, mut y, w| {
            let t = f.t;
            let amount = plural(idea.n("count") as usize, "screenshot");
            let aw = width(&amount, text(12.5));
            f.field(st, &format!("idea:{word}"), r(x, y, w - aw - 10.0, 36.0), "Category name");
            f.right(&amount, r(x, y, w, 36.0), text(12.5), t.text3);
            y += 46.0;
            let mut wx = x;
            let words = std::iter::once((word.clone(), true)).chain(idea.list("also").iter().filter_map(Value::as_str).map(|a| (a.to_string(), false)));
            for (a, main) in words {
                let on = *st.idea_words.get(&(word.clone(), a.clone())).unwrap_or(&main);
                let aw = (width(&a, text(12.5)) + 34.0).min(w);
                if wx + aw > x + w && wx > x {
                    (wx, y) = (x, y + 30.0);
                }
                let chip = r(wx, y, aw, 24.0);
                f.s.panel(chip, 12.0, t.panel2, if main { t.accent } else { t.line });
                let tick = r(chip.x + 7.0, chip.y + 5.0, 14.0, 14.0);
                f.s.panel(tick, 3.0, if on { t.accent } else { t.panel }, if on { t.accent } else { t.text3 });
                if on {
                    f.icon("\u{E73E}", tick, 9.0, 0xFFFF_FFFF);
                }
                f.text(&a, r(chip.x + 26.0, chip.y, aw - 30.0, 24.0), text(12.5), if main { t.accent } else { t.text });
                let key = (word.clone(), a.clone());
                f.hit(format!("idea word {a}"), chip).click(move |s| {
                    s.idea_words.insert(key.clone(), !on);
                });
                wx += aw + 6.0;
            }
            y += 34.0;
            let samples = idea.list("samples");
            let mut sx = x;
            for p in samples.iter().filter_map(Value::as_str) {
                if sx + 72.0 > x + w {
                    break;
                }
                f.picture(st, p, 160, r(sx, y, 72.0, 46.0), 7.0, true);
                f.hit(format!("sample {p}"), r(sx, y, 72.0, 46.0)).tip(base_name(p));
                sx += 78.0;
            }
            if !samples.is_empty() {
                y += 56.0;
            }
            let make = Btn::new("Make category").icon("\u{E710}").mini().primary().enabled(!st.busy());
            let word = word.clone();
            f.press(&make, x + w - make.width(), y, act(move |s| s.make_category(word.clone())));
            y + 30.0
        });
        row_h = row_h.max(h);
    }
    y + row_h
}

fn list(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let t = f.t;
    let categories: Vec<(String, usize)> = st.rules["data"].list("categories").iter().map(|c| (c.s("name").to_string(), c.list("keywords").len())).collect();
    let h = 12.0 + categories.len() as f32 * 38.0;
    f.boxed(r(x, y, w, h), 14.0);
    let current = st.editing_index();
    for (i, (name, keywords)) in categories.iter().enumerate() {
        let row = r(x + 6.0, y + 6.0 + i as f32 * 38.0, w - 12.0, 36.0);
        let hot = f.hover(row);
        if current == Some(i) {
            f.s.fill(row, 9.0, t.accent_soft);
        } else if hot {
            f.s.fill(row, 9.0, t.panel2);
        }
        if hot && matches!(st.drag, Some(Drag::Category(from)) if from != i) {
            f.s.fill(r(row.x, row.y, row.w, 2.0), 1.0, t.accent);
        }
        f.s.fill(r(row.x + 10.0, row.y + 13.0, 10.0, 10.0), 3.0, st.color(name));
        f.text(name, r(row.x + 30.0, row.y, row.w - 74.0, 36.0), bold(13.5), t.text);
        f.right(&count(*keywords), r(row.x, row.y, row.w - 10.0, 36.0), text(12.0), t.text3);
        let chosen = name.clone();
        let hit = f.hit(format!("category {name}"), row);
        hit.click(move |s| s.edit_category = chosen.clone());
        hit.on.drag = Some((Drag::Category(i), None));
        hit.on.drop = Some(Rc::new(move |s, d| {
            if let Drag::Category(from) = *d {
                if from != i {
                    s.change_rules(|list| {
                        if from < list.len() && i < list.len() {
                            let moved = list.remove(from);
                            list.insert(i, moved);
                        }
                    });
                }
            }
        }));
    }
    y + h
}

fn editor(f: &mut Frame, st: &mut State, index: usize, x: f32, mut y: f32, w: f32) -> f32 {
    let t = f.t;
    let c = st.rules["data"].list("categories")[index].clone();
    let name = c.s("name").to_string();
    let rename = Btn::new("Rename").icon("\u{E8AC}");
    let delete = Btn::new("Delete").icon("\u{E74D}").danger();
    let buttons = rename.width() + delete.width() + 8.0;
    let beside = w - buttons > 180.0;
    f.s.fill(r(x, y + 12.0, 12.0, 12.0), 4.0, st.color(&name));
    f.text(&name, r(x + 22.0, y, if beside { w - buttons - 30.0 } else { w - 22.0 }, 36.0), display(18.0), t.text);
    let by = if beside { y } else { y + 42.0 };
    let bx = if beside { x + w - buttons } else { x };
    let old = name.clone();
    f.press(&rename, bx, by, act(move |s| {
        let old = old.clone();
        s.prompt("Rename category", "New name (existing folders keep their name):", &old.clone(), move |s, n| {
            if n != old {
                s.edit_category = n.clone();
                s.change_category(index, |c| c["name"] = json!(n));
            }
        });
    }));
    let doomed = name.clone();
    f.press(&delete, bx + rename.width() + 8.0, by, act(move |s| {
        s.confirm("Delete category", &format!("Delete “{doomed}”? Files already in its folder are not touched."), "Delete", true, move |s| {
            s.edit_category.clear();
            s.change_rules(|list| {
                if index < list.len() {
                    list.remove(index);
                }
            });
        });
    }));
    y = by + 52.0;

    // minimum score
    let score = c["min_score"].as_f64().or_else(|| c["min_matches"].as_f64()).unwrap_or(1.0);
    let stepper = r(x + w - 102.0, y, 102.0, 34.0);
    f.text("Minimum score", r(x, y - 4.0, w - 120.0, 20.0), text(14.0), t.text);
    let h = f.paragraph("Points needed before this category can win. Higher = stricter.", x, y + 17.0, w - 120.0, text(12.5), t.text3);
    f.s.panel(stepper, 9.0, t.panel2, t.line);
    f.center(&format!("{score}"), r(stepper.x + 30.0, stepper.y, 42.0, 34.0), bold(14.0), t.text);
    for (dx, label, name, by) in [(0.0, "−", "Lower the score", -0.5), (72.0, "+", "Raise the score", 0.5)] {
        let b = r(stepper.x + dx, stepper.y, 30.0, 34.0);
        if f.hover(b) {
            f.s.fill(b, 9.0, t.line);
        }
        f.center(label, b, text(16.0), t.text);
        f.hit(name, b).click(move |s| {
            s.change_category(index, |c| {
                c["min_score"] = json!((score + by).max(0.5));
                if let Some(o) = c.as_object_mut() {
                    o.remove("min_matches");
                }
            });
        });
    }
    y += (h + 17.0).max(34.0) + 20.0;

    // keywords
    f.text("Keywords", r(x, y, 80.0, 20.0), bold(13.5), t.text);
    f.text("· click a weight to change it (½ weak → 3 strong)", r(x + 76.0, y, w - 76.0, 20.0), text(12.5), t.text3);
    y += 30.0;
    let mut kx = x;
    for (i, k) in c.list("keywords").iter().enumerate() {
        let (p, weight) = word_and_weight(k);
        let shown = readable(&p);
        let pw = (width(&shown, mono(12.0)) + 18.0).min(w - 66.0);
        let total = pw + 34.0 + 28.0;
        if kx + total > x + w && kx > x {
            (kx, y) = (x, y + 38.0);
        }
        let chip = r(kx, y, total, 30.0);
        f.s.panel(chip, 9.0, t.panel2, t.line);
        f.text(&shown, r(kx + 9.0, y, pw - 14.0, 30.0), mono(12.0), t.text);
        f.hit(format!("keyword {shown}"), r(kx, y, pw, 30.0)).tip(p.clone());
        let wr = r(kx + pw, y + 1.0, 34.0, 28.0);
        let (fill, fg) = if weight >= 3.0 { (t.accent, 0xFFFF_FFFF) } else if weight >= 2.0 { (t.accent_soft, t.accent) } else if weight < 1.0 { (0, t.text3) } else { (0, t.text) };
        f.s.fill(wr, 0.0, fill);
        f.s.fill(r(wr.x, y + 1.0, 1.0, 28.0), 0.0, t.line);
        f.center(&if weight < 1.0 { "½".to_string() } else { format!("{weight}") }, wr, bold(12.0), fg);
        let word = p.clone();
        f.hit(format!("weight of {shown}"), wr).click(move |s| {
            let at = WEIGHTS.iter().position(|x| x.0 == weight);
            let next = at.map_or(1.0, |i| WEIGHTS[(i + 1) % WEIGHTS.len()].0);
            let word = word.clone();
            s.change_category(index, |c| {
                c["keywords"][i] = if next == 1.0 { json!(word) } else { json!({"k": word, "w": next}) };
            });
        });
        let xr = r(wr.right(), y + 1.0, 27.0, 28.0);
        f.s.fill(r(xr.x, y + 1.0, 1.0, 28.0), 0.0, t.line);
        f.icon("\u{E711}", xr, 9.0, if f.hover(xr) { t.danger } else { t.text3 });
        f.hit(format!("remove {shown}"), xr).click(move |s| {
            s.change_category(index, |c| {
                if let Some(k) = c["keywords"].as_array_mut() {
                    if i < k.len() {
                        k.remove(i);
                    }
                }
            });
        });
        kx += total + 8.0;
    }
    if c.list("keywords").is_empty() {
        f.text("No keywords yet.", r(x, y, w, 30.0), text(13.0), t.text3);
    }
    y += 46.0;

    // a new one
    let weights: Vec<_> = WEIGHTS.iter().map(|&(v, label)| (label.to_string(), st.keyword_weight == v, act(move |s| s.keyword_weight = v))).collect();
    let add = Btn::new("Add").primary();
    let controls = 150.0 + Control::Seg(weights.clone()).width() + add.width() + 24.0;
    let beside = w - controls > 150.0;
    f.field(st, "kw_new", r(x, y, if beside { w - controls } else { w }, 36.0), "Add a word or phrase…");
    let (mut cx, cy) = if beside { (x + w - controls + 8.0, y) } else { (x, y + 44.0) };
    let regex = st.keyword_regex;
    f.checkbox(cx, cy + 7.0, regex, "regular expression", act(move |s| s.keyword_regex = !regex));
    cx += 158.0;
    cx += f.seg(cx, cy, &weights, None) + 8.0;
    f.press(&add, cx, cy, act(|s| s.add_keyword()));
    cy + 36.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_read_back_as_typed() {
        let p = pattern("c++ (notes)", false).unwrap();
        assert_eq!(readable(&p), "c++ (notes)");
        assert!(pattern("(", true).is_err());
        assert_eq!(word_and_weight(&json!({"k": "a", "w": 3})), ("a".to_string(), 3.0));
    }
}

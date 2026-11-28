//! The boxes that appear over the window: questions, "Teach it", the first-run setup and the
//! preview of watching a folder.

use super::grid::act;
use crate::gfx::{bold, display, r, text};
use crate::state::{Dialog, Json, State, View, base_name, count, plural};
use crate::ui::{Act, Btn, Frame, width};
use serde_json::json;

impl State {
    pub fn add_folder(&mut self) {
        self.ask("pick_folder_path", json!([]), |s, v| {
            if let Some(p) = v.as_str() {
                let title = format!("Watch {}?", base_name(p));
                s.preview_folders(vec![p.to_string()], title, String::new(), false);
            }
        });
    }

    pub fn open_setup(&mut self) {
        self.ask("suggest_folders", json!([]), |s, v| {
            if s.dialog.is_some() {
                return;
            }
            let found = v.as_array().cloned().unwrap_or_default();
            let chosen = found.iter().map(|f| (f.s("path").to_string(), f.flag("suggest") && !f.flag("watched"))).collect();
            s.dialog = Some(Dialog::Setup { found, chosen });
        });
    }

    fn setup_done(&mut self) {
        self.save_settings(json!({"setup_done": true}), "");
    }

    /// Closes whatever dialog is open, the way Esc does.
    pub fn dismiss_dialog(&mut self) {
        match self.dialog.take() {
            Some(Dialog::Setup { .. }) => {
                self.setup_done();
                self.toast("You can add folders any time", "Settings → Auto-sort, or the folder button at the top.");
            }
            Some(Dialog::Preview { setup: true, .. }) => self.setup_done(),
            _ => {}
        }
        self.focus = None;
    }

    fn setup_add_folder(&mut self) {
        self.ask("pick_folder_path", json!([]), |s, v| {
            if let (Some(p), Some(Dialog::Setup { chosen, .. })) = (v.as_str(), &mut s.dialog) {
                match chosen.iter_mut().find(|c| c.0 == p) {
                    Some(c) => c.1 = true,
                    None => chosen.push((p.to_string(), true)),
                }
            }
        });
    }

    /// Shows what watching these folders would do, then lets you choose how.
    pub fn preview_folders(&mut self, paths: Vec<String>, title: String, step: String, setup: bool) {
        self.job("preview_folders", json!({ "paths": paths.clone() }), "Reading screenshots to preview…", move |s, r| {
            let results = r.as_array().cloned().unwrap_or_default();
            let modes = paths.into_iter().map(|p| (p, "instant".to_string())).collect();
            s.dialog = Some(Dialog::Preview { title, step, setup, results, modes });
        });
    }

    /// "Start": watch the folders as chosen.
    fn start_watching(&mut self) {
        let Some(Dialog::Preview { setup, modes, .. }) = self.dialog.take() else { return };
        let watched: Vec<(String, String)> = modes.into_iter().filter(|m| m.1 != "off").collect();
        let n = watched.len();
        // one after the other, off the window's thread
        for (path, mode) in watched {
            let r = self.now("set_folder_mode", json!([path, mode]));
            self.applied(&r);
        }
        if setup {
            self.setup_done();
        }
        if n > 0 {
            self.toast(&format!("Watching {}", plural(n, "folder")), "Follow along on the Activity page.");
            self.go(View::Activity);
        } else {
            self.toast("Nothing changed", "");
        }
    }

    fn add_taught_words(&mut self) {
        let Some(Dialog::Teach { category, words }) = self.dialog.take() else { return };
        let ticked: Vec<String> = words.into_iter().filter(|w| w.1).map(|w| w.0).collect();
        if ticked.is_empty() {
            return;
        }
        let n = ticked.len();
        self.ask("add_keywords", json!([category.clone(), ticked]), move |s, rules| {
            s.rules = rules;
            s.toast(&format!("Added {n} keyword{} to {category}", if n > 1 { "s" } else { "" }), "");
        });
    }
}

/// Right-aligned buttons at the bottom of a dialog; returns the y below them.
fn footer(f: &mut Frame, buttons: Vec<(Btn, Act)>, x: f32, y: f32, w: f32) -> f32 {
    let mut right = x + w - buttons.iter().map(|b| b.0.width() + 8.0).sum::<f32>() + 8.0;
    for (b, a) in buttons {
        right += f.press(&b, right, y + 18.0, a) + 8.0;
    }
    y + 54.0
}

fn cancel(label: &str) -> (Btn, Act) {
    (Btn::new(label), act(|s| s.dismiss_dialog()))
}

pub fn paint(st: &mut State, f: &mut Frame) {
    let t = f.t;
    let Some(dialog) = &st.dialog else { return };
    let screen = f.screen();
    f.s.fill(screen, 0.0, 0x730A_0C10);
    f.hit("dialog background", screen).click(|s| s.dismiss_dialog());
    let wide = matches!(dialog, Dialog::Setup { .. } | Dialog::Preview { .. });
    let w = if wide { 700f32 } else { 480.0 }.min(f.w * 0.94);
    // the height drawn last frame decides where the box goes
    let content = st.heights.get("dialog").copied().unwrap_or(200.0);
    let h = content.min(f.h * 0.88);
    let area = r(((f.w - w) / 2.0).round(), ((f.h - h) / 2.0).round(), w, h);
    f.shadow(area, 16.0);
    f.s.panel(area, 16.0, t.panel, t.line);
    f.hit("dialog box", area);
    let top = f.scroll_begin(st, "dialog", area.inset(1.0));
    let (x, iw) = (area.x + 22.0, w - 44.0);
    let mut y = top + 21.0;

    // taken out while drawing, so the pieces can borrow the rest of the state
    let Some(dialog) = st.dialog.take() else { return };
    let title = |f: &mut Frame, s: &str, y: f32| y + f.paragraph(s, x, y, iw, display(17.0), f.t.text) + 6.0;
    let words = |f: &mut Frame, s: &str, y: f32| y + f.paragraph(s, x, y, iw, text(14.0), f.t.text2) + 14.0;
    match &dialog {
        Dialog::Confirm { title: heading, text: message, ok, danger, then } => {
            y = title(f, heading, y);
            y = words(f, message, y) - 14.0;
            let b = if *danger { Btn::new(ok.clone()).danger() } else { Btn::new(ok.clone()).primary() };
            let then = then.clone();
            y = footer(f, vec![cancel("Cancel"), (b, act(move |s| {
                s.dialog = None;
                then(s);
            }))], x, y, iw);
        }
        Dialog::Prompt { title: heading, text: message, .. } => {
            y = title(f, heading, y);
            y = words(f, message, y);
            f.field(st, "prompt", r(x, y, iw, 38.0), "");
            y = footer(f, vec![cancel("Cancel"), (Btn::new("OK").primary(), act(|s| s.answer_prompt()))], x, y + 38.0, iw);
        }
        Dialog::Teach { category, words: list } => {
            y = title(f, "Teach it", y);
            y = words(f, &format!("Tick words that mean a screenshot belongs in {category}. Similar screenshots will go there automatically next time."), y);
            let mut wx = x;
            for (i, (word, on)) in list.iter().enumerate() {
                let label = if *on { format!("✓  {word}") } else { word.clone() };
                let cw = (width(&label, text(13.5)) + 24.0).min(iw);
                if wx + cw > x + iw && wx > x {
                    (wx, y) = (x, y + 40.0);
                }
                let chip = r(wx, y, cw, 32.0);
                f.s.panel(chip, 16.0, if *on { t.accent_soft } else { 0 }, if *on { t.accent } else { t.line });
                f.center(&label, chip, text(13.5), if *on { t.text } else { t.text2 });
                f.hit(word.clone(), chip).click(move |s| {
                    if let Some(Dialog::Teach { words, .. }) = &mut s.dialog {
                        words[i].1 = !words[i].1;
                    }
                });
                wx += cw + 6.0;
            }
            y = footer(f, vec![cancel("Skip"), (Btn::new("Add keywords").primary(), act(|s| s.add_taught_words()))], x, y + 32.0, iw);
        }
        Dialog::Setup { found, chosen } => {
            f.text("STEP 1 OF 2", r(x, y, iw, 18.0), text(12.0), t.text3);
            y = title(f, "Welcome to Screenshot Sorter", y + 22.0);
            y = words(f, "Pick the folders where your screenshots land. Next you'll see exactly what would happen before anything moves.", y);
            for (i, (path, on)) in chosen.iter().enumerate() {
                let row = r(x, y, iw, 56.0);
                f.s.panel(row, 11.0, if *on { t.accent_soft } else { 0 }, if *on { t.accent } else { t.line });
                let tick = r(x + 12.0, y + 20.0, 16.0, 16.0);
                f.s.panel(tick, 4.0, if *on { t.accent } else { t.panel2 }, if *on { t.accent } else { t.text3 });
                if *on {
                    f.icon("\u{E73E}", tick, 10.0, 0xFFFF_FFFF);
                }
                let about = found.iter().find(|v| v.s("path") == path).map_or("chosen by you".to_string(), |v| plural(v.n("loose") as usize, "loose picture"));
                let bw = width(&about, text(11.5)) + 18.0;
                f.badge(x + iw - bw - 12.0, y + 18.0, &about, None);
                let tw = iw - bw - 64.0;
                f.text(base_name(path), r(x + 40.0, y + 8.0, tw, 20.0), bold(14.0), t.text);
                f.text(path, r(x + 40.0, y + 29.0, tw, 18.0), text(12.0), t.text3);
                f.hit(base_name(path).to_string(), row).click(move |s| {
                    if let Some(Dialog::Setup { chosen, .. }) = &mut s.dialog {
                        chosen[i].1 = !chosen[i].1;
                    }
                });
                y += 64.0;
            }
            if chosen.is_empty() {
                y = words(f, "No usual screenshot folders found. Add yours below.", y);
            }
            f.press(&Btn::new("Add another folder…").icon("\u{E710}"), x, y, act(|s| s.setup_add_folder()));
            let paths: Vec<String> = chosen.iter().filter(|c| c.1).map(|c| c.0.clone()).collect();
            let next = Btn::new("Next: preview").primary().enabled(!paths.is_empty() && !st.busy());
            y = footer(f, vec![cancel("Not now"), (next, act(move |s| {
                s.dialog = None;
                s.preview_folders(paths.clone(), "Here’s what would happen".into(), "Step 2 of 2".into(), true);
            }))], x, y + 36.0, iw);
        }
        Dialog::Preview { title: heading, step, setup, results, modes } => {
            if !step.is_empty() {
                f.text(&step.to_uppercase(), r(x, y, iw, 18.0), text(12.0), t.text3);
                y += 22.0;
            }
            y = title(f, heading, y);
            y = words(f, "Nothing has moved yet. Choose how each folder is sorted; “Instantly” files the pictures below right away and every new screenshot from now on.", y);
            for (i, result) in results.iter().enumerate() {
                let path = result.s("path").to_string();
                let mode = modes.iter().find(|m| m.0 == path).map_or("instant".to_string(), |m| m.1.clone());
                let boxed = format!("preview box {i}");
                let h = f.card(st, &boxed, x, y, iw, |f, st, x, mut y, w| {
                    let t = f.t;
                    f.icon("\u{E8B7}", r(x, y, 18.0, 20.0), 13.0, t.text2);
                    f.text(base_name(&path), r(x + 26.0, y, w - 26.0, 20.0), bold(14.0), t.text);
                    y += 22.0;
                    y += f.paragraph(&path, x, y, w, text(12.5), t.text3) + 8.0;
                    let (loose, sorted) = (result.n("loose") as usize, result.n("sorted") as usize);
                    let mut says = if loose > 0 {
                        format!("{} of {} would be filed", count(result.n("moves") as usize), plural(loose, "loose picture"))
                    } else {
                        "No loose pictures right now; new screenshots will be filed as they arrive".into()
                    };
                    if sorted > 0 {
                        says.push_str(&format!(" · {} already in category folders stay put", count(sorted)));
                    }
                    y += f.paragraph(&format!("{says}."), x, y, w, text(13.5), t.text) + 8.0;
                    let cats = result.list("cats");
                    let mut cx = x;
                    for c in cats {
                        let name = c[0].as_str().unwrap_or("");
                        let label = format!("{name} {}", c[1]);
                        let pw = (width(&label, text(12.0)) + 32.0).min(w);
                        if cx + pw > x + w && cx > x {
                            (cx, y) = (x, y + 28.0);
                        }
                        f.pill(cx, y, &label, Some(st.color(name)), pw);
                        cx += pw + 6.0;
                    }
                    if !cats.is_empty() {
                        y += 30.0;
                    }
                    for (key, message) in [("unsure", "would be close calls or unmatched; they'll wait for you on the Review page."), ("skipped", "can't be read right now (for example online-only in OneDrive) and will be left alone.")] {
                        let n = result.n(key) as usize;
                        if n > 0 {
                            y += f.paragraph(&format!("{n} {message}"), x, y, w, text(12.5), t.text3) + 4.0;
                        }
                    }
                    let options: Vec<(String, bool, Act)> = [("Instantly", "instant"), ("Every few hours", "interval"), ("Don’t sort it", "off")]
                        .into_iter()
                        .map(|(label, m)| {
                            let path = path.clone();
                            (label.to_string(), mode == m, act(move |s| {
                                if let Some(Dialog::Preview { modes, .. }) = &mut s.dialog {
                                    if let Some(x) = modes.iter_mut().find(|x| x.0 == path) {
                                        x.1 = m.to_string();
                                    }
                                }
                            }))
                        })
                        .collect();
                    f.seg(x, y + 8.0, &options, None);
                    y + 44.0
                });
                y += h + 10.0;
            }
            y = footer(f, vec![cancel(if *setup { "Not now" } else { "Cancel" }), (Btn::new("Start").primary(), act(|s| s.start_watching()))], x, y - 18.0, iw);
        }
    }
    if st.dialog.is_none() {
        st.dialog = Some(dialog);
    }
    f.scroll_end(st, "dialog", area.inset(1.0), y + 1.0);
    let drawn = y - top + 3.0;
    if (drawn - content).abs() > 0.5 {
        st.heights.insert("dialog".into(), drawn);
        st.again = true;
    }
}


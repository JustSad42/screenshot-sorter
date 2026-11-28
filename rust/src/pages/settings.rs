//! Settings. Changes save as they're made.

use super::grid::act;
use crate::gfx::{R, bold, r, text};
use crate::state::{Json, Menu, MenuLine, State, base_name};
use crate::ui::{Act, Btn, Control, Frame, height};
use serde_json::{Value, json};
use std::rc::Rc;

impl State {
    pub fn open_settings(&mut self) {
        let names: Vec<&str> = self.settings.list("your_names").iter().filter_map(Value::as_str).collect();
        self.set_field("names", &names.join(", "));
        self.set_field("key", "");
        if let Some(f) = self.fields.get_mut("key") {
            f.mask = true;
        }
        self.models = None;
        self.call("local_models", json!([]), |s, r| s.models = Some(r.unwrap_or_else(|e| json!({"ok": false, "error": e}))));
    }

    /// The "your names" box, saved when left or on Enter.
    pub fn save_names(&mut self) {
        let names: Vec<String> = self.field_text("names").split(',').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
        let before: Vec<&str> = self.settings.list("your_names").iter().filter_map(Value::as_str).collect();
        if names.iter().map(String::as_str).ne(before) {
            self.save_settings(json!({ "your_names": names }), "Saved");
        }
    }

    pub fn save_key(&mut self) {
        let key = self.field_text("key");
        if !key.is_empty() {
            self.save_settings(json!({ "claude_api_key": key }), "API key saved");
            self.settings["has_claude_key"] = json!(true);
        }
    }

    fn set_folder_mode(&mut self, path: String, mode: &'static str) {
        self.ask("set_folder_mode", json!([path.clone(), mode]), move |s, r| {
            s.applied(&r);
            let name = base_name(&path);
            s.toast(&match mode {
                "off" => format!("Auto-sort off for {name}"),
                "instant" => format!("{name}: sorted instantly"),
                _ => format!("{name}: sorted every few hours"),
            }, "");
        });
    }

    fn remove_folder(&mut self, path: String) {
        self.ask("remove_folder", json!([path.clone()]), move |s, r| {
            s.applied(&r);
            s.toast(&format!("Stopped watching {}", base_name(&path)), "Its screenshots stay where they are.");
        });
    }

    fn test_claude(&mut self) {
        let key = self.field_text("key");
        self.job("testclaude", json!({ "key": key }), "Contacting Claude…", |s, r| {
            if r.flag("ok") {
                s.toast(r.s("message"), "");
            } else {
                s.error(r.s("message"), "");
            }
        });
    }

    fn model_menu(&mut self, x: f32, y: f32) {
        let Some(models) = self.models.clone() else { return };
        let lines = models
            .list("models")
            .iter()
            .map(|m| {
                let name = m.s("name").to_string();
                let size = m["gb"].as_f64().map_or(String::new(), |g| format!(" · {g} GB"));
                let label = format!("{name}{}{size}", if m.flag("vision") { " · sees images" } else { " · text only" });
                MenuLine::Item { label, icon: "", swatch: None, badge: None, act: act(move |s| s.save_settings(json!({"local_model": name.clone()}), &format!("Local model: {name}"))) }
            })
            .collect();
        self.menu = Some(Menu { x, y, above: false, lines });
        self.scroll.remove("menu");
    }
}

/// A line in a settings card: what it is on the left, its control on the right (or below).
struct Line {
    label: String,
    detail: String,
    controls: Vec<Control>,
    /// The control goes on its own row, stretched.
    below: bool,
}

impl Line {
    fn new(label: impl Into<String>, detail: impl Into<String>, control: Control) -> Line {
        Line { label: label.into(), detail: detail.into(), controls: vec![control], below: false }
    }
}

/// A switch bound to a setting.
fn toggle(st: &State, key: &'static str, default: bool, label: &str, detail: &str) -> Line {
    let on = st.settings[key].as_bool().unwrap_or(default);
    Line::new(label, detail, Control::Switch(String::new(), on, act(move |s| s.save_settings(json!({ key: !on }), "Saved"))))
}

/// A segmented choice between values of a setting: (label, value, message).
fn choice(current: Value, key: &'static str, options: &[(&str, Value, &str)]) -> Control {
    Control::Seg(
        options
            .iter()
            .map(|(label, value, message)| {
                let (value, message) = (value.clone(), message.to_string());
                (label.to_string(), current == value, act(move |s| s.save_settings(json!({ key: value.clone() }), &message)))
            })
            .collect(),
    )
}

fn lines(st: &mut State, f: &mut Frame, lines: Vec<Line>, x: f32, mut y: f32, w: f32) -> f32 {
    let t = f.t;
    for (i, line) in lines.into_iter().enumerate() {
        if i > 0 {
            f.s.fill(r(x, y, w, 1.0), 0.0, t.line);
        }
        y += 11.0;
        let controls: f32 = line.controls.iter().map(|c| c.width() + 8.0).sum::<f32>() - 8.0;
        let below = line.below || w - controls < 150.0;
        let tw = if below { w } else { w - controls - 14.0 };
        let lh = if line.label.is_empty() { 0.0 } else { height(&line.label, text(14.0), tw) };
        let dh = if line.detail.is_empty() { 0.0 } else { height(&line.detail, text(12.5), tw) };
        let words = lh + dh;
        let h = if below { words + if line.controls.is_empty() { 0.0 } else { 44.0 } } else { words.max(36.0) };
        let ty = if below { y } else { y + (h - words) / 2.0 };
        f.paragraph(&line.label, x, ty, tw, if line.below { bold(14.0) } else { text(14.0) }, t.text);
        f.paragraph(&line.detail, x, ty + lh, tw, text(12.5), t.text3);
        let (mut cx, cy) = if below { (x, y + words + 8.0) } else { (x + w - controls, y + (h - 36.0) / 2.0) };
        for c in line.controls {
            let cw = c.width();
            match c {
                // a choice too wide for the card is squeezed to it
                Control::Seg(options) if line.below => {
                    f.seg(cx, cy, &options, Some((w - (controls - cw)).min(w)));
                }
                c => f.control(st, c, cx, cy),
            }
            cx += cw + 8.0;
        }
        y += h + 11.0;
    }
    y
}

fn auto_sort(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let t = f.t;
    let mut y = f.card_title("\u{E945}", "Auto-sort in the background", "Each folder is sorted the moment a screenshot lands, or every few hours. Keeps running after you close the window.", x, y, w);
    let folders: Vec<Value> = st.settings.list("folders").to_vec();
    for folder in &folders {
        let path = folder.s("path").to_string();
        let mode = folder.s("mode").to_string();
        f.text(base_name(&path), r(x, y + 8.0, w - 46.0, 20.0), bold(14.0), t.text);
        f.text(&path, r(x, y + 28.0, w - 46.0, 18.0), text(12.5), t.text3);
        let seg: Vec<(String, bool, Act)> = [("Instantly", "instant"), ("Every few hours", "interval"), ("Off", "off")]
            .into_iter()
            .map(|(label, m)| {
                let path = path.clone();
                (label.to_string(), mode == m, act(move |s| s.set_folder_mode(path.clone(), m)))
            })
            .collect();
        f.seg(x, y + 52.0, &seg, Some(w - 46.0));
        let target = path.clone();
        f.icon_button(r(x + w - 38.0, y + 51.0, 38.0, 38.0), "\u{E711}", "Stop watching this folder (no files are touched)", true)
            .click(move |s| s.remove_folder(target.clone()));
        y += 100.0;
        f.s.fill(r(x, y, w, 1.0), 0.0, t.line);
    }
    let hours = st.settings["interval_hours"].as_f64().unwrap_or(6.0);
    let mut list = vec![Line::new(if folders.is_empty() { "No folders yet. Add one to sort it automatically." } else { "" }, "", Control::Button(Btn::new("Add folder").icon("\u{E710}"), act(|s| s.add_folder())))];
    if folders.iter().any(|f| f.s("mode") == "interval") {
        let slider = Control::Slider {
            name: "Hours between sorts",
            value: ((hours - 1.0) / 23.0) as f32,
            set: Rc::new(|s, v| s.settings["interval_hours"] = json!((1.0 + f64::from(v) * 23.0).round())),
            done: act(|s| s.save_settings(json!({"interval_hours": s.settings["interval_hours"]}), "Saved")),
            w: 160.0,
        };
        list.push(Line::new(format!("Every {hours} hours"), "For folders set to “Every few hours”.", slider));
    }
    list.push(toggle(st, "show_tray_icon", true, "Show tray icon", "Off = runs completely hidden. Stop it from here."));
    list.push(toggle(st, "start_tray_at_login", true, "Start when I log in", ""));
    list.push(toggle(st, "notifications", true, "Notifications", "Needs the tray icon."));
    let summary = st.settings["summary"].as_str().unwrap_or("daily").to_string();
    list.push(Line::new("Summary notification", "In the evening: how many were sorted and how many are worth a second look.", choice(json!(summary), "summary", &[
        ("Off", json!("off"), "Summary turned off"),
        ("Daily", json!("daily"), "You'll get a daily summary in the evening"),
        ("Weekly", json!("weekly"), "You'll get a weekly summary in the evening"),
    ])));
    let days = st.settings["auto_avif_days"].as_u64().unwrap_or(0);
    let mut avif = Line::new("Shrink older screenshots to AVIF", "About 80% smaller. Originals are kept in the backup folder (Clean up). Online-only OneDrive files are skipped.", choice(json!(days), "auto_avif_days", &[
        ("Off", json!(0), "Auto-shrink turned off"),
        ("After 7 days", json!(7), "Screenshots older than 7 days will be shrunk to AVIF"),
        ("30 days", json!(30), "Screenshots older than 30 days will be shrunk to AVIF"),
        ("90 days", json!(90), "Screenshots older than 90 days will be shrunk to AVIF"),
    ]));
    avif.below = true;
    list.push(avif);
    lines(st, f, list, x, y, w)
}

fn sorting(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let y = f.card_title("\u{E8CB}", "Sorting", "How files are filed and named.", x, y, w);
    let arabic = st.settings.list("languages").iter().any(|l| l == "ar-SA");
    let list = vec![
        toggle(st, "month_folders", false, "Month folders", "League - Stats & Builds / 2026-10 / …"),
        toggle(st, "rename_files", false, "Readable file names", "2026-10-13 234220 Chat - Alex.png"),
        toggle(st, "photos_folder", true, "Photos folder", "Camera photos go to Photos / year-month instead of a screenshot category."),
        toggle(st, "use_look", true, "Sort by look", "Screenshots without text are matched to similar sorted ones."),
        toggle(st, "learn_words", true, "Learn from Review", "When you file a screenshot on the Review page, two telling words from it are added to that category."),
        Line::new("Read Arabic text", "", Control::Switch(String::new(), arabic, act(move |s| {
            let languages: &[&str] = if arabic { &["en-US"] } else { &["en-US", "ar-SA"] };
            s.save_settings(json!({ "languages": languages }), "Saved");
        }))),
        Line::new("Your names", "Left out of file names for chats.", Control::Field { name: "names".into(), w: 180.0, placeholder: "Names".into() }),
    ];
    lines(st, f, list, x, y, w)
}

fn local_ai(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let t = f.t;
    let y = f.card_title("\u{E99A}", "Local AI (optional)", "A model in Ollama on this PC looks at screenshots the rules couldn't place. Nothing leaves your computer. It only runs when you sort by hand (Sort page and Review), never during auto-sort.", x, y, w);
    let on = st.settings.flag("local_ai");
    let current = st.settings.s("local_model").to_string();
    let models: Vec<Value> = st.models.as_ref().map_or(vec![], |m| m.list("models").to_vec());
    let status = match &st.models {
        None => "Checking Ollama…".to_string(),
        Some(m) if !m.flag("ok") => m.s("error").to_string(),
        Some(_) if models.is_empty() => "Ollama is running but has no chat models. Install one, e.g. “ollama pull gemma3”.".into(),
        Some(_) => format!("Ollama is running · {} model{}", models.len(), if models.len() == 1 { "" } else { "s" }),
    };
    let first = models.first().map(|m| m.s("name").to_string());
    let chosen = if current.is_empty() { first.clone() } else { None };
    let switch = Control::Switch(String::new(), on, act(move |s| {
        if on {
            s.save_settings(json!({"local_ai": false}), "Local AI off");
        } else if let Some(m) = chosen.clone() {
            s.save_settings(json!({"local_ai": true, "local_model": m.clone()}), &format!("Local AI on, using {m}"));
        } else {
            s.save_settings(json!({"local_ai": true}), "Local AI on: it helps when you sort by hand");
        }
    }));
    let mut y = lines(st, f, vec![Line::new("Ask the local model about leftovers", status, switch)], x, y, w);
    f.s.fill(r(x, y, w, 1.0), 0.0, t.line);
    y += 11.0;
    f.text("Model", r(x, y, 80.0, 20.0), text(14.0), t.text);
    f.text("Models that can see images work best.", r(x, y + 20.0, w - 220.0, 18.0), text(12.5), t.text3);
    let missing = !current.is_empty() && !models.is_empty() && !models.iter().any(|m| m.s("name") == current);
    let shown = if current.is_empty() { "…".to_string() } else if missing { format!("{current} (not installed)") } else { current };
    let area = r(x + w - 210.0, y, 210.0, 36.0);
    f.s.panel(area, 9.0, t.panel2, t.line);
    f.text(&shown, r(area.x + 11.0, area.y, area.w - 36.0, 36.0), text(13.5), if models.is_empty() { t.text3 } else { t.text });
    f.text("▾", r(area.right() - 22.0, area.y, 14.0, 36.0), text(13.0), t.text3);
    if !models.is_empty() {
        let (mx, my) = (area.x, area.bottom() + 4.0);
        f.hit("Choose model", area).click(move |s| s.model_menu(mx, my));
    }
    y + 40.0
}

fn claude(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let y = f.card_title("\u{E99A}", "Claude (optional)", "For screenshots still unsorted after the steps above. Only those are sent (downscaled) to Anthropic's API and cost a fraction of a cent each on your API account.", x, y, w);
    let has = st.settings.flag("has_claude_key");
    let key = Line {
        label: "API key".into(),
        detail: if has { "A key is saved. Type a new one to replace it." } else { "Or set ANTHROPIC_API_KEY in Windows." }.into(),
        controls: vec![
            Control::Field { name: "key".into(), w: 170.0, placeholder: if has { "••••••••••••" } else { "sk-ant-…" }.into() },
            Control::Button(Btn::new("Test").enabled(!st.busy()), act(|s| s.test_claude())),
        ],
        below: false,
    };
    let list = vec![toggle(st, "claude_enabled", false, "Ask Claude about leftovers", ""), key];
    lines(st, f, list, x, y, w)
}

fn windows_card(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let y = f.card_title("\u{E713}", "Windows", "Shortcuts into the rest of Windows.", x, y, w);
    let zoom = (f64::from(st.zoom()) * 100.0).round() as u32;
    let sizes = Control::Seg([80u32, 90, 100, 110, 125].into_iter().map(|z| (format!("{z}%"), zoom == z, act(move |s| s.set_zoom(f64::from(z) / 100.0)))).collect());
    let theme = st.settings["theme"].as_str().unwrap_or("system").to_string();
    let list = vec![
        toggle(st, "explorer_menu", true, "File Explorer right-click menu", "“Sort with Screenshot Sorter” on any folder (under Show more options on Windows 11)."),
        Line::new("Size", "Ctrl + and Ctrl − also work; Ctrl 0 resets.", sizes),
        Line::new("Theme", "", choice(json!(theme), "theme", &[("System", json!("system"), "Theme saved"), ("Light", json!("light"), "Theme saved"), ("Dark", json!("dark"), "Theme saved")])),
    ];
    lines(st, f, list, x, y, w)
}

pub fn update_text(st: &State) -> String {
    match &st.update {
        _ if st.update_checking => "Checking…".into(),
        None => "Not checked yet.".into(),
        Some(u) if !u.s("error").is_empty() => u.s("error").into(),
        Some(u) if u.flag("available") => format!("Version {} is available.", u.s("latest")),
        Some(_) => "You have the newest version.".into(),
    }
}

fn updates(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let y = f.card_title("\u{E896}", "Updates", &format!("You have version {}. New versions come from github.com/JustSad42/screenshot-sorter.", st.version), x, y, w);
    let mut controls = vec![Control::Button(Btn::new("Check now").enabled(!st.update_checking), act(|s| s.check_for_update()))];
    if st.update.as_ref().is_some_and(|u| u.flag("available")) {
        controls.insert(0, Control::Button(Btn::new("Update now").primary().enabled(!st.update_installing), act(|s| s.install_update())));
    }
    let list = vec![
        toggle(st, "check_updates", true, "Check for updates automatically", "Once a day; you choose when to install."),
        Line { label: update_text(st), detail: String::new(), controls, below: false },
    ];
    lines(st, f, list, x, y, w)
}

pub fn paint(st: &mut State, f: &mut Frame, view: R) {
    let top = f.scroll_begin(st, "settings", view);
    let w = (view.w - 44.0).min(1500.0);
    let x = view.x + (view.w - w) / 2.0;
    let mut y = top + 20.0;
    y += f.header(st, x, y, w, "Settings", "Changes save automatically.", vec![]);
    let cols = (((w + 16.0) / 436.0).floor() as usize).clamp(1, 3);
    let cw = (w - 16.0 * (cols - 1) as f32) / cols as f32;
    let cards: [fn(&mut State, &mut Frame, f32, f32, f32) -> f32; 6] = [auto_sort, sorting, local_ai, claude, windows_card, updates];
    let mut row_h = 0.0f32;
    for (i, card) in cards.into_iter().enumerate() {
        let col = i % cols;
        if col == 0 && i > 0 {
            y += row_h + 16.0;
            row_h = 0.0;
        }
        let h = f.card(st, &format!("settings {i}"), x + col as f32 * (cw + 16.0), y, cw, |f, st, x, y, w| card(st, f, x, y, w));
        row_h = row_h.max(h);
    }
    f.scroll_end(st, "settings", view, y + row_h + 60.0);
}

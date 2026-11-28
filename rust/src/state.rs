//! What the window knows, and how it asks the rest of the app for things: commands run on
//! worker threads (`call`), long ones as jobs with progress (`job`). Each page adds its own
//! actions in `pages/`.

use crate::textbox::TextBox;
use crate::theme;
use crate::thumbs::{Key, Pixels, Thumbs};
use crate::ui::{Act, Drag};
use crate::api;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

// ---------- messages from other threads ----------

pub enum Msg {
    Reply(u64, Result<Value, String>),
    Picture(Key, Option<Pixels>),
}

static QUEUE: Mutex<VecDeque<Msg>> = Mutex::new(VecDeque::new());
/// Commands still running (the tests wait for them).
pub static RUNNING: AtomicUsize = AtomicUsize::new(0);

pub fn post(msg: Msg) {
    QUEUE.lock().unwrap().push_back(msg);
    crate::app::wake();
}

pub fn take() -> Option<Msg> {
    QUEUE.lock().unwrap().pop_front()
}

// ---------- reading the JSON the commands return ----------

pub trait Json {
    fn s(&self, key: &str) -> &str;
    fn n(&self, key: &str) -> f64;
    fn flag(&self, key: &str) -> bool;
    fn list(&self, key: &str) -> &[Value];
}

impl Json for Value {
    fn s(&self, key: &str) -> &str {
        self[key].as_str().unwrap_or("")
    }
    fn n(&self, key: &str) -> f64 {
        self[key].as_f64().unwrap_or(0.0)
    }
    fn flag(&self, key: &str) -> bool {
        self[key].as_bool().unwrap_or(false)
    }
    fn list(&self, key: &str) -> &[Value] {
        self[key].as_array().map_or(&[], Vec::as_slice)
    }
}

/// A screenshot as the commands describe it.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Item {
    /// Full path.
    pub p: String,
    /// File name.
    pub n: String,
    /// Category.
    pub c: String,
    /// Why.
    pub r: String,
    /// Text found in it.
    pub t: String,
    /// Folder name.
    pub f: String,
    /// "YYYY-MM-DD HH:MM" taken.
    pub d: String,
    pub conf: String,
    pub cloud: bool,
}

pub fn items_of(v: &Value) -> Vec<Item> {
    v.as_array().map(|a| a.iter().filter_map(|x| Item::deserialize(x).ok()).collect()).unwrap_or_default()
}

/// The last part of a path.
pub fn base_name(p: &str) -> &str {
    p.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or("")
}

/// 12345 → "12,345".
pub fn count(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn plural(n: usize, one: &str) -> String {
    format!("{} {one}{}", count(n), if n == 1 { "" } else { "s" })
}

// ---------- the pieces of the window ----------

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum View {
    #[default]
    Sort,
    Review,
    Library,
    Activity,
    Categories,
    Cleanup,
    Insights,
    Settings,
}

/// What the Sort page's grid is showing.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Plan,
    Search,
}

#[derive(Default)]
pub struct Scroll {
    pub offset: f32,
    pub max: f32,
    pub view: f32,
}

pub struct Toast {
    pub message: String,
    pub sub: String,
    pub error: bool,
    pub action: Option<(String, Act)>,
    pub until: Instant,
}

pub enum Dialog {
    Confirm { title: String, text: String, ok: String, danger: bool, then: Act },
    Prompt { title: String, text: String, then: Rc<dyn Fn(&mut State, String)> },
    /// Offer words to add to a category.
    Teach { category: String, words: Vec<(String, bool)> },
    /// First run: pick folders.
    Setup { found: Vec<Value>, chosen: Vec<(String, bool)> },
    /// What watching folders would do; (path, mode) per folder.
    Preview { title: String, step: String, setup: bool, results: Vec<Value>, modes: Vec<(String, String)> },
}

pub enum MenuLine {
    Item { label: String, icon: &'static str, swatch: Option<u32>, badge: Option<(String, bool)>, act: Act },
    Separator,
    Label(String),
}

pub struct Menu {
    pub x: f32,
    pub y: f32,
    /// Open upwards from `y`.
    pub above: bool,
    pub lines: Vec<MenuLine>,
}

type Then = Box<dyn FnOnce(&mut State, Result<Value, String>)>;

struct Job {
    id: String,
    label: String,
    then: Option<Then>,
}

#[derive(Default)]
pub struct State {
    pub view: View,
    pub version: String,
    pub folder: String,
    pub settings: Value,
    pub rules: Value,
    pub background: Value,
    /// A screen picked while starting up is kept.
    pub navigated: bool,

    // the grid (Sort, search results, Library)
    pub items: Vec<Item>,
    pub mode: Mode,
    pub filter: String,
    pub selected: HashSet<String>,
    pub last_clicked: Option<String>,
    pub card: f32,
    pub drawer: Option<Item>,
    pub viewer: Option<usize>,
    pub search_all: bool,
    pub search_folders: usize,
    pub last_query: String,
    pub album: Option<String>,
    pub library_all: bool,
    pub timeline: bool,
    pub library_loading: bool,
    /// Ask the timeline to scroll to this month.
    pub jump_month: Option<String>,

    // review
    pub review: Option<[Vec<Item>; 3]>,
    pub review_tab: usize,
    pub review_index: usize,
    pub review_count: usize,
    pub review_text: bool,
    /// The local model's answers, per file.
    pub ai: HashMap<String, Result<Value, String>>,
    pub ai_asking: HashSet<String>,

    // activity
    pub entries: Vec<Value>,
    pub entries_shown: usize,
    pub activity_folder: String,
    pub activity_category: String,
    pub activity_kind: usize,
    pub jobs: Vec<Value>,
    pub unread: Vec<Value>,
    pub undone: HashSet<String>,
    pub open_groups: HashSet<String>,
    pub sorting_all: bool,

    // categories
    pub edit_category: String,
    pub ideas: Option<Value>,
    /// (idea word, extra word) ticked; the idea's own word starts ticked.
    pub idea_words: HashMap<(String, String), bool>,
    pub keyword_weight: f64,
    pub keyword_regex: bool,

    // clean up
    pub duplicates: Vec<Vec<String>>,
    pub duplicates_here: bool,
    pub photo_scan: Option<Value>,
    pub webp: bool,
    pub estimate: Option<(bool, Value)>,

    // insights, settings, updates
    pub insights_tab: usize,
    pub insights: Option<Value>,
    pub league: Option<Value>,
    pub youtube: Option<Value>,
    pub models: Option<Value>,
    pub albums: Vec<Value>,
    pub update: Option<Value>,
    pub update_hidden: String,
    pub update_installing: bool,
    pub update_checking: bool,

    // on top of the page
    pub toasts: Vec<Toast>,
    pub dialog: Option<Dialog>,
    pub menu: Option<Menu>,
    pub status: String,
    pub progress: Option<(usize, usize)>,
    pub drag: Option<Drag>,

    // the window
    pub fields: HashMap<String, TextBox>,
    pub focus: Option<String>,
    pub caret_on: bool,
    pub scroll: HashMap<String, Scroll>,
    /// Box heights from the last frame, so backgrounds can be drawn first.
    pub heights: HashMap<String, f32>,
    /// Ctrl and Shift as of the event being handled.
    pub ctrl: bool,
    pub shift: bool,
    /// Which control the keyboard is on (after Tab).
    pub kb: Option<usize>,
    /// The mouse has rested long enough to show a tip.
    pub tip_ready: bool,
    pub thumbs: Thumbs,
    /// Pixels per design unit, for choosing picture sizes.
    pub scale: f32,
    /// Draw once more: something changed while drawing.
    pub again: bool,
    /// Files to drag out of the window, once this event is handled.
    pub drag_out: Option<Vec<String>>,
    /// The first answers have arrived.
    pub started: bool,
    /// Minimised: nothing needs refreshing.
    pub hidden: bool,

    job: Option<Job>,
    pending: HashMap<u64, Then>,
    next_id: u64,
    next_status: Option<Instant>,
    next_counts: Option<Instant>,
    next_activity: Option<Instant>,
    update_check_at: Option<Instant>,
}

impl State {
    pub fn new() -> State {
        State { card: 210.0, entries_shown: 250, keyword_weight: 1.0, scale: 1.0, caret_on: true, filter: "All".into(), ..Default::default() }
    }

    // ---------- asking the app ----------

    /// Runs a command on a worker thread; `then` gets its answer here.
    pub fn call(&mut self, method: &str, args: Value, then: impl FnOnce(&mut State, Result<Value, String>) + 'static) {
        self.next_id += 1;
        let (id, method) = (self.next_id, method.to_string());
        self.pending.insert(id, Box::new(then));
        RUNNING.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            let args = args.as_array().cloned().unwrap_or_default();
            let result = std::panic::catch_unwind(|| api::dispatch(&method, &args)).unwrap_or_else(|_| Err("Unexpected error".into()));
            post(Msg::Reply(id, result));
            RUNNING.fetch_sub(1, Ordering::SeqCst);
        });
    }

    /// `call`, showing any error as a message.
    pub fn ask(&mut self, method: &str, args: Value, then: impl FnOnce(&mut State, Value) + 'static) {
        self.call(method, args, |s, r| match r {
            Ok(v) => then(s, v),
            Err(e) => s.error("Something went wrong", &e),
        });
    }

    /// A command that only reads memory or is over at once.
    pub fn now(&mut self, method: &str, args: Value) -> Value {
        let args = args.as_array().cloned().unwrap_or_default();
        api::dispatch(method, &args).unwrap_or(Value::Null)
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Starts a long task with a progress bar. One at a time.
    pub fn job(&mut self, kind: &str, args: Value, label: &str, then: impl FnOnce(&mut State, Value) + 'static) {
        self.job_or(kind, args, label, |s, r| match r {
            Ok(v) => then(s, v),
            Err(e) => s.error("Something went wrong", &e),
        });
    }

    pub fn job_or(&mut self, kind: &str, args: Value, label: &str, then: impl FnOnce(&mut State, Result<Value, String>) + 'static) {
        if self.job.is_some() {
            return self.error("Still busy with the last task", "");
        }
        let id = self.now("start_job", json!([kind, args])).as_str().unwrap_or("").to_string();
        self.job = Some(Job { id, label: label.to_string(), then: Some(Box::new(then)) });
        self.status = label.to_string();
        self.progress = Some((0, 0));
    }

    /// Called often while a job runs.
    pub fn poll_job(&mut self) -> bool {
        let Some(job) = &self.job else { return false };
        let (id, label) = (job.id.clone(), job.label.clone());
        let j = self.now("job", json!([id]));
        if j.is_null() {
            return false;
        }
        let p = j.list("progress");
        let (done, total) = (p.first().and_then(Value::as_u64).unwrap_or(0) as usize, p.get(1).and_then(Value::as_u64).unwrap_or(0) as usize);
        self.progress = Some((done, total));
        let message = j.s("message");
        self.status = if total > 0 {
            let what = if !message.is_empty() && !message.starts_with("Reading") { message } else { &label };
            format!("{what} {done}/{total}")
        } else if message.is_empty() {
            label.clone()
        } else {
            message.to_string()
        };
        if j.flag("done") {
            let mut job = self.job.take().expect("job");
            self.progress = None;
            self.status.clear();
            let result = match j["error"].as_str() {
                Some(e) => Err(e.to_string()),
                None => Ok(j["result"].clone()),
            };
            if let Some(then) = job.then.take() {
                then(self, result);
            }
        }
        true
    }

    pub fn message(&mut self, m: Msg) {
        match m {
            Msg::Reply(id, result) => {
                if let Some(then) = self.pending.remove(&id) {
                    then(self, result);
                }
            }
            Msg::Picture(key, pixels) => self.thumbs.arrived(key, pixels),
        }
    }

    /// Several times a second while the window is open. True when something changed.
    pub fn tick(&mut self, now: Instant) -> bool {
        let mut changed = self.poll_job();
        let before = self.toasts.len();
        self.toasts.retain(|t| t.until > now);
        changed |= before != self.toasts.len();
        if !self.started || self.hidden {
            return changed;
        }
        if self.next_status.is_some_and(|t| now >= t) {
            self.next_status = Some(now + Duration::from_secs(8));
            self.call("background_status", json!([]), |s, r| {
                if let Ok(v) = r {
                    s.background = v;
                }
            });
        }
        if self.next_counts.is_some_and(|t| now >= t) {
            self.next_counts = Some(now + Duration::from_secs(60));
            self.refresh_review_count();
            self.load_albums();
        }
        if self.view == View::Activity && self.next_activity.is_none_or(|t| now >= t) {
            // faster while something is running, so progress moves smoothly
            let busy = !self.jobs.is_empty() || !self.background.s("busy").is_empty();
            self.next_activity = Some(now + Duration::from_millis(if busy { 1000 } else { 3000 }));
            self.refresh_activity();
        }
        if self.update_check_at.is_some_and(|t| now >= t) {
            self.update_check_at = None;
            self.call("check_update", json!([false]), |s, r| {
                if let Ok(v) = r {
                    s.update = Some(v);
                }
            });
        }
        changed
    }

    // ---------- starting ----------

    /// Loads what every page needs. `preview`: opened from Explorer to sort a folder.
    pub fn start(&mut self, preview: bool) {
        self.ask("init", json!([]), move |s, v| {
            s.version = v.s("version").into();
            s.folder = v.s("folder").into();
            s.settings = v["settings"].clone();
            s.rules = v["rules"].clone();
            s.background = v["background"].clone();
            s.started = true;
            let now = Instant::now();
            s.next_status = Some(now + Duration::from_secs(8));
            s.next_counts = Some(now + Duration::from_secs(60));
            if !s.navigated {
                s.go(View::Sort);
            } else {
                s.go(s.view);
            }
            if preview {
                s.preview();
            }
            s.load_albums();
            s.refresh_review_count();
            if s.settings.list("folders").is_empty() && !s.settings.flag("setup_done") && !preview {
                s.open_setup();
            }
            if s.settings["check_updates"].as_bool() != Some(false) {
                s.update_check_at = Some(now + Duration::from_millis(1500));
            }
        });
    }

    // ---------- messages and dialogs ----------

    fn push_toast(&mut self, message: &str, sub: &str, error: bool, action: Option<(String, Act)>, ms: u64) {
        self.toasts.push(Toast { message: message.into(), sub: sub.into(), error, action, until: Instant::now() + Duration::from_millis(ms) });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    pub fn toast(&mut self, message: &str, sub: &str) {
        self.push_toast(message, sub, false, None, 5000);
    }

    pub fn toast_for(&mut self, message: &str, sub: &str, ms: u64) {
        self.push_toast(message, sub, false, None, ms);
    }

    pub fn error(&mut self, message: &str, sub: &str) {
        self.push_toast(message, sub, true, None, 6000);
    }

    pub fn toast_action(&mut self, message: &str, sub: &str, label: &str, act: impl Fn(&mut State) + 'static) {
        self.push_toast(message, sub, false, Some((label.into(), Rc::new(act))), 6000);
    }

    pub fn confirm(&mut self, title: &str, text: &str, ok: &str, danger: bool, then: impl Fn(&mut State) + 'static) {
        self.menu = None;
        self.dialog = Some(Dialog::Confirm { title: title.into(), text: text.into(), ok: ok.into(), danger, then: Rc::new(then) });
    }

    pub fn prompt(&mut self, title: &str, text: &str, value: &str, then: impl Fn(&mut State, String) + 'static) {
        self.menu = None;
        let mut field = TextBox::new(false);
        field.set(value);
        field.select_all();
        self.fields.insert("prompt".into(), field);
        self.focus = Some("prompt".into());
        self.dialog = Some(Dialog::Prompt { title: title.into(), text: text.into(), then: Rc::new(then) });
    }

    /// The prompt's OK.
    pub fn answer_prompt(&mut self) {
        let Some(Dialog::Prompt { then, .. }) = &self.dialog else { return };
        let then = then.clone();
        let value = self.field_text("prompt");
        self.dialog = None;
        self.focus = None;
        if !value.is_empty() {
            then(self, value);
        }
    }

    pub fn field_text(&self, name: &str) -> String {
        self.fields.get(name).map(|f| f.text().trim().to_string()).unwrap_or_default()
    }

    pub fn set_field(&mut self, name: &str, value: &str) {
        self.fields.entry(name.into()).or_insert_with(|| TextBox::new(false)).set(value);
    }

    // ---------- categories ----------

    pub fn color(&self, category: &str) -> u32 {
        match self.rules["colors"][category].as_str() {
            Some(c) => theme::hex(c),
            None => theme::hex(if category == "Unsorted" { "9aa1b2" } else { "8a90a0" }),
        }
    }

    /// The category names in rule order.
    pub fn category_names(&self) -> Vec<String> {
        self.rules["data"].list("categories").iter().map(|c| c.s("name").to_string()).collect()
    }

    /// The names, then "Other" and "No Text".
    pub fn all_category_names(&self) -> Vec<String> {
        let mut names = self.category_names();
        let data = &self.rules["data"];
        for (key, default) in [("fallback", "Other"), ("no_text", "No Text")] {
            names.push(data[key].as_str().unwrap_or(default).to_string());
        }
        names
    }

    /// Takes in the answer of any command that changes settings.
    pub fn applied(&mut self, v: &Value) {
        if !v["settings"].is_null() {
            self.settings = v["settings"].clone();
        }
        if !v["background"].is_null() {
            self.background = v["background"].clone();
        }
        for w in v.list("warnings") {
            self.error("Heads up", w.as_str().unwrap_or(""));
        }
    }

    pub fn save_settings(&mut self, values: Value, message: &str) {
        // shown at once; the saved copy follows
        if let (Some(now), Some(new)) = (self.settings.as_object_mut(), values.as_object()) {
            for (k, v) in new.iter().filter(|(k, _)| *k != "claude_api_key") {
                now.insert(k.clone(), v.clone());
            }
        }
        let message = message.to_string();
        self.ask("save_settings", json!([values]), move |s, r| {
            s.applied(&r);
            if !message.is_empty() {
                s.toast(&message, "");
            }
        });
    }

    pub fn zoom(&self) -> f32 {
        self.settings["ui_zoom"].as_f64().unwrap_or(1.0).clamp(0.6, 1.6) as f32
    }

    pub fn set_zoom(&mut self, z: f64) {
        let z = (z.clamp(0.6, 1.6) * 100.0).round() / 100.0;
        let saved = self.now("set_zoom", json!([z]));
        self.settings["ui_zoom"] = saved;
        self.toast_for(&format!("Size {}%", (z * 100.0).round()), "", 1400);
    }

    // ---------- moving between pages ----------

    pub fn go(&mut self, view: View) {
        if view != View::Sort {
            self.album = None;
        }
        self.view = view;
        self.thumbs.forget_failures(); // files may have been downloaded or moved back
        self.drawer = None;
        self.menu = None;
        self.focus = None;
        match view {
            View::Review => self.open_review(),
            View::Library => self.open_library(),
            View::Activity => self.open_activity(),
            View::Cleanup => self.refresh_estimate(),
            View::Insights => self.open_insights(),
            View::Settings => self.open_settings(),
            View::Sort | View::Categories => {}
        }
    }

    pub fn switch_folder(&mut self, folder: String, quiet: bool) {
        self.folder = folder.clone();
        self.items.clear();
        self.duplicates.clear();
        self.mode = Mode::Plan;
        self.selected.clear();
        let view = match self.view {
            v @ (View::Activity | View::Settings | View::Categories | View::Library) => v,
            _ => View::Sort,
        };
        self.go(view);
        if !quiet {
            self.toast("Folder changed", &folder);
        }
    }

    /// Another launch asked for this folder (the Explorer menu).
    pub fn opened_again(&mut self, preview: bool) {
        let folder = api::folder().to_string_lossy().to_string();
        if self.started && folder != self.folder {
            self.switch_folder(folder, true);
        }
        if preview && self.started {
            self.preview();
        }
    }

    // ---------- updates ----------

    pub fn check_for_update(&mut self) {
        self.update_checking = true;
        self.call("check_update", json!([true]), |s, r| {
            s.update_checking = false;
            s.update = Some(r.unwrap_or_else(|e| json!({ "error": e })));
        });
    }

    pub fn install_update(&mut self) {
        let Some(u) = &self.update else { return };
        if !u.flag("can_install") {
            self.call("open_release_page", json!([]), |_, _| {});
            return;
        }
        self.update_installing = true;
        self.progress = Some((0, 0));
        self.call("install_update", json!([]), |s, r| match r {
            Ok(v) => s.toast_for(&format!("Installing {}…", v.as_str().unwrap_or("")), "The app will close and reopen by itself.", 20_000),
            Err(e) => {
                s.update_installing = false;
                s.progress = None;
                s.error("Couldn't update", &e);
            }
        });
    }
}

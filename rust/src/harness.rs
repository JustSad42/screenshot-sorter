//! Walks through the whole window without opening it: made-up screenshots in a temporary
//! folder, real reading and moving of files, clicks on what's drawn, and a picture of every
//! screen in %SS_SNAP%:  `cargo test walkthrough -- --ignored --nocapture`

use crate::gfx::{self, Align, Surface, r};
use crate::input::Input;
use crate::state::{self, Dialog, State, View};
use crate::textbox::Clip;
use crate::theme::Theme;
use crate::ui::Frame;
use crate::{api, settings, shell, sorter};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

struct NoClipboard;
impl Clip for NoClipboard {
    fn get(&mut self) -> Option<String> {
        None
    }
    fn set(&mut self, _: &str) {}
}

struct Walk {
    st: State,
    input: Input,
    surface: Surface,
    w: f32,
    h: f32,
    out: PathBuf,
}

/// A screenshot with words on it.
fn picture(path: &Path, background: u32, lines: &[&str]) {
    let s = Surface::new(900, 560).expect("surface");
    s.begin(1.0, background);
    for (i, line) in lines.iter().enumerate() {
        let colour = if background & 0xFF < 0x80 { 0xFFF0_F0F0 } else { 0xFF10_1010 };
        s.text(line, r(40.0, 50.0 + i as f32 * 62.0, 840.0, 52.0), gfx::text(34.0), colour, Align::Left);
    }
    s.end();
    let rgba: Vec<u8> = s.pixels().chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    image::save_buffer(path, &rgba, 900, 560, image::ExtendedColorType::Rgba8).expect("saved");
}

impl Walk {
    /// Takes in answers until nothing is running.
    fn settle(&mut self) {
        let start = Instant::now();
        let mut quiet = 0;
        while quiet < 4 {
            let mut any = false;
            while let Some(m) = state::take() {
                self.st.message(m);
                any = true;
            }
            self.st.tick(Instant::now());
            let idle = !any && !self.st.busy() && state::RUNNING.load(Ordering::SeqCst) == 0;
            quiet = if idle { quiet + 1 } else { 0 };
            std::thread::sleep(Duration::from_millis(25));
            assert!(start.elapsed() < Duration::from_secs(120), "still busy: {}", self.st.status);
        }
    }

    fn paint(&mut self) {
        for _ in 0..4 {
            self.st.again = false;
            let theme = Theme::current(self.st.settings["theme"].as_str().unwrap_or("dark"));
            let mut f = Frame::new(&self.surface, theme, self.w, self.h, self.input.mouse);
            self.surface.begin(1.0, theme.bg);
            shell::paint(&mut self.st, &mut f);
            self.surface.end();
            self.input.hits = f.hits;
            self.input.wheels = f.wheels;
            if !self.st.again {
                break;
            }
        }
    }

    /// Draws (waiting for pictures to load) and saves what's on screen.
    fn shot(&mut self, name: &str) {
        self.st.toasts.clear();
        self.paint();
        let start = Instant::now();
        loop {
            self.settle();
            self.paint();
            if self.st.thumbs.loading() == 0 || start.elapsed() > Duration::from_secs(20) {
                break;
            }
        }
        self.paint();
        let rgba: Vec<u8> = self.surface.pixels().chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        let (w, h) = (self.surface.w as u32, self.surface.h as u32);
        image::save_buffer(self.out.join(format!("{name}.png")), &rgba, w, h, image::ExtendedColorType::Rgba8).expect("saved");
    }

    fn resize(&mut self, w: f32, h: f32) {
        (self.w, self.h) = (w, h);
        self.surface = Surface::new(w as i32, h as i32).expect("surface");
    }

    /// Clicks the front-most thing with this label, through the same path as the mouse.
    fn click(&mut self, label: &str) {
        self.paint();
        // scroll to it, as you would with the wheel
        if !self.input.hits.iter().any(|h| h.label == label && h.area.h >= 8.0) {
            if let Some((name, full)) = self.input.hits.iter().rev().filter(|h| h.label == label).find_map(|h| h.scrolled.clone()) {
                let view = self.input.wheels.iter().find(|w| w.1 == name).map(|w| w.0).expect("its scrolling area");
                if let Some(s) = self.st.scroll.get_mut(&name) {
                    s.offset = (s.offset + full.y - view.y - view.h / 2.0).clamp(0.0, s.max);
                }
                self.paint();
            }
        }
        let area = self
            .input
            .hits
            .iter()
            .rev()
            .find(|h| h.label == label && h.area.w > 0.0 && h.area.h > 0.0)
            .unwrap_or_else(|| panic!("nothing labelled {label:?}; there is {:?}", self.input.hits.iter().map(|h| &h.label).collect::<Vec<_>>()))
            .area;
        let (x, y) = area.center();
        let front = self.input.hit_at(x, y).map(|h| h.label.clone()).unwrap_or_default();
        assert_eq!(front, label, "{label:?} is covered by {front:?}");
        self.input.mouse_move(&mut self.st, x, y);
        self.input.mouse_down(&mut self.st, x, y);
        self.input.mouse_up(&mut self.st, x, y);
    }

    fn key(&mut self, vk: VIRTUAL_KEY) {
        self.paint();
        self.input.key(&mut self.st, vk, false, &mut NoClipboard);
    }

    fn go(&mut self, name: &str) {
        self.click(name);
        self.settle();
    }
}

#[test]
#[ignore]
fn walkthrough() {
    let out = PathBuf::from(std::env::var("SS_SNAP").expect("SS_SNAP"));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let folder = std::env::temp_dir().join("ss-walkthrough").join("Screenshots");
    let _ = std::fs::remove_dir_all(folder.parent().unwrap());
    std::fs::create_dir_all(&folder).unwrap();
    // this test copy keeps its files next to the test program: start clean
    for f in ["settings.json", "categories.json", "ocr_cache_v2.json", "library.json", "review_state.json", "window_state.json"] {
        let _ = std::fs::remove_file(settings::app_file(f));
    }
    let _ = std::fs::remove_dir_all(settings::app_file("logs"));
    // no "folder" here: the app would treat it as a watched folder from an older version
    std::fs::write(settings::settings_file(), json!({"check_updates": false, "theme": "dark"}).to_string()).unwrap();

    let shots: [(&str, u32, &[&str]); 8] = [
        ("Screenshot 2026-09-12 101010.png", 0xFF10_2030, &["VICTORY   Ranked Solo/Duo", "KDA 7 / 2 / 11   +24 LP", "Summoner's Rift   Champion Mastery", "Damage dealt to champions"]),
        ("Screenshot 2026-10-02 121500.png", 0xFF23_2428, &["Discord", "Alex  Today at 9:41 PM", "hey are you coming tonight?", "Message #general"]),
        ("Screenshot 2026-10-03 150000.png", 0xFFFF_FFFF, &["YouTube Studio   Channel analytics", "Views 12.3K     Watch time (hours) 420", "Subscribers +120     Impressions 54,000", "Last 28 days"]),
        ("Screenshot 2026-10-20 080000.png", 0xFF10_1418, &["Diamond II 45 LP", "Ranked Solo/Duo   Season 2026", "Win Rate 56%   OP.GG"]),
        ("Screenshot 2026-11-05 190000.png", 0xFFF4_F4F4, &["Invoice 4821 from Garden Supplies", "Tomato seeds and compost", "Thank you for gardening with us"]),
        ("Screenshot 2026-11-06 070000.png", 0xFF1E_1E1E, &["PS C:\\> cargo build --release", "Compiling sorter v3.0.0", "error[E0308]: mismatched types", "git commit -m \"fix\""]),
        ("Screenshot 2026-11-07 090000.png", 0xFF33_6699, &[]),
        ("Screenshot 2026-11-08 090000.png", 0xFFF4_F4F4, &["Invoice 4821 from Garden Supplies", "Tomato seeds and compost", "Thank you for gardening with us"]),
    ];
    for (name, background, lines) in shots {
        picture(&folder.join(name), background, lines);
    }

    let mut walk = Walk { st: State::new(), input: Input::default(), surface: Surface::new(1320, 860).unwrap(), w: 1320.0, h: 860.0, out };
    api::open_on(folder.clone());
    walk.st.start(false);
    walk.settle();

    // first run
    assert!(matches!(walk.st.dialog, Some(Dialog::Setup { .. })), "the first-run box shows with no folders");
    walk.shot("01-setup");
    walk.key(VK_ESCAPE);
    walk.settle();
    assert!(walk.st.dialog.is_none() && walk.st.settings["setup_done"] == true);
    walk.shot("02-sort-empty");

    // preview
    walk.click("Preview new screenshots");
    walk.settle();
    assert_eq!(walk.st.items.len(), 8, "every loose picture is planned");
    let planned: Vec<(String, String)> = walk.st.items.iter().map(|i| (i.n.clone(), i.c.clone())).collect();
    println!("planned: {planned:#?}");
    walk.shot("03-sort-preview");
    walk.st.ctrl = true;
    walk.click("Screenshot 2026-11-05 190000.png");
    walk.click("Screenshot 2026-11-08 090000.png");
    walk.st.ctrl = false;
    assert_eq!(walk.st.selected.len(), 2);
    walk.shot("04-selected");
    walk.click("Move to…");
    walk.shot("05-move-menu");
    walk.click("menu: Web & Shopping");
    walk.settle();
    assert_eq!(walk.st.items.iter().filter(|i| i.c == "Web & Shopping").count(), 2, "the plan changed");
    if matches!(walk.st.dialog, Some(Dialog::Teach { .. })) {
        walk.shot("06-teach");
        walk.key(VK_ESCAPE);
    }
    walk.click("Screenshot 2026-10-02 121500.png");
    walk.shot("07-drawer");
    walk.click("enlarge");
    walk.shot("08-viewer");
    walk.key(VK_RIGHT);
    walk.key(VK_ESCAPE);
    walk.key(VK_ESCAPE);
    assert!(walk.st.viewer.is_none() && walk.st.drawer.is_none());

    // sort for real
    walk.click("Sort now");
    walk.settle();
    assert!(sorter::loose_images(&folder).is_empty(), "everything moved into folders");
    assert_eq!(sorter::all_images(&folder).len(), 8);

    // library
    walk.go("Library");
    assert_eq!(walk.st.items.len(), 8);
    walk.shot("09-library");
    walk.click("Timeline");
    walk.shot("10-timeline");
    walk.click("Grid");

    // search, typed
    walk.click("Search");
    for c in "tomato".encode_utf16() {
        walk.input.character(&mut walk.st, c);
    }
    walk.key(VK_RETURN);
    walk.settle();
    assert_eq!((walk.st.view, walk.st.items.len()), (View::Sort, 2), "both invoices are found by their words");
    walk.shot("11-search");
    walk.click("Save as album");
    walk.shot("12-album-prompt");
    walk.key(VK_RETURN);
    walk.settle();
    assert_eq!(walk.st.albums.len(), 1);

    // review: a number key files the one on screen
    walk.go("Review");
    walk.shot("13-review");
    if let Some(it) = walk.st.review_current().cloned() {
        walk.key(VK_1);
        walk.settle();
        assert!(!Path::new(&it.p).exists(), "the reviewed file moved");
    }

    // activity, and undoing a whole sort
    walk.go("Activity");
    walk.shot("14-activity");
    let group = walk.input.hits.iter().find(|h| h.label.starts_with("Undo all")).map(|h| h.label.clone());
    if let Some(label) = group {
        walk.click(&label);
        walk.shot("15-confirm-undo");
        walk.click("Undo all");
        walk.settle();
        walk.shot("16-activity-undone");
    }

    walk.go("Categories");
    walk.shot("17-categories");
    walk.click("Find ideas");
    walk.settle();
    walk.shot("18-ideas");
    // a keyword added by typing
    let before = walk.st.rules["data"]["categories"][0]["keywords"].as_array().unwrap().len();
    walk.click("Add a word or phrase…");
    for c in "penta kill".encode_utf16() {
        walk.input.character(&mut walk.st, c);
    }
    walk.key(VK_RETURN);
    walk.settle();
    assert_eq!(walk.st.rules["data"]["categories"][0]["keywords"].as_array().unwrap().len(), before + 1);

    walk.go("Clean up");
    walk.click("Find duplicates");
    walk.settle();
    assert!(walk.st.duplicates.iter().any(|g| g.len() >= 2 && g.iter().filter(|p| p.contains("2026-11-0") && p.contains("090000.png") || p.contains("190000.png")).count() >= 2), "the two invoices are duplicates: {:?}", walk.st.duplicates);
    walk.shot("19-cleanup");

    walk.go("Insights");
    walk.shot("20-insights");
    walk.click("League");
    walk.settle();
    walk.shot("21-league");
    // charts with more points than the made-up pictures give
    walk.st.league = Some(json!({"wins": 7, "losses": 5, "screens": 40,
        "games": (0..12).map(|i| json!({"d": format!("2026-{:02}-{:02} 20:00", 8 + i / 4, 3 + i * 2), "r": if i % 3 == 0 { "L" } else { "W" }, "kda": [3 + i % 7, 1 + i % 4, 5 + i % 9], "lp": if i % 3 == 0 { -18 } else { 22 }, "p": "x"})).collect::<Vec<_>>(),
        "ranks": (0..8).map(|i| json!({"d": format!("2026-{:02}-15 12:00", 4 + i), "label": "Diamond II 45 LP", "score": 1900 + i * 210, "p": "x"})).collect::<Vec<_>>()}));
    walk.shot("22-league-charts");
    walk.click("YouTube");
    walk.settle();
    walk.shot("23-youtube");

    walk.go("Settings");
    walk.shot("24-settings");
    walk.click("Weekly");
    walk.settle();
    assert_eq!(settings::load().summary, "weekly", "a choice is saved");
    walk.click("Switch folder");
    walk.shot("25-folder-menu");
    walk.key(VK_ESCAPE);
    walk.st.preview_folders(vec![folder.to_string_lossy().to_string()], "Watch Screenshots?".into(), String::new(), false);
    walk.settle();
    walk.shot("26-watch-preview");
    walk.key(VK_ESCAPE);

    // Tab reaches things and Enter presses them
    walk.go("Sort");
    walk.paint();
    walk.key(VK_TAB);
    walk.key(VK_TAB);
    walk.shot("27-keyboard");
    assert!(walk.st.kb.is_some());

    // light, and small
    walk.st.settings["theme"] = json!("light");
    walk.go("Library");
    walk.shot("28-light-library");
    walk.go("Settings");
    walk.shot("29-light-settings");
    walk.resize(760.0, 520.0);
    walk.go("Activity");
    walk.shot("30-small-activity");
    walk.go("Review");
    walk.shot("31-small-review");
    walk.go("Library");
    walk.shot("32-small-library");
    walk.st.settings["theme"] = json!("dark");
    walk.go("Categories");
    walk.shot("33-small-categories");

    // how long a redraw takes: a large window full of pictures
    walk.resize(2560.0, 1400.0);
    walk.go("Library");
    let some = walk.st.items.clone();
    walk.st.items = some.iter().cycle().take(400).cloned().collect();
    walk.shot("34-large-library");
    let start = Instant::now();
    for i in 0..60 {
        walk.st.scroll.get_mut("library").unwrap().offset = (i * 40) as f32;
        walk.paint();
    }
    println!("redraw at 2560x1400 while scrolling: {:.1} ms a frame", start.elapsed().as_secs_f64() * 1000.0 / 60.0);
    let _ = std::fs::remove_dir_all(folder.parent().unwrap());
}

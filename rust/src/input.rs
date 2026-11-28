//! The mouse and keyboard, applied to the state using what the last frame drew.

use crate::state::{State, View};
use crate::textbox::{Clip, Did};
use crate::ui::{Hit, On};
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

struct Pressed {
    on: On,
    label: String,
    field: Option<String>,
    at: (f32, f32),
}

pub struct Input {
    /// What the last frame drew.
    pub hits: Vec<Hit>,
    pub wheels: Vec<(crate::gfx::R, String, u8)>,
    pub mouse: (f32, f32),
    pressed: Option<Pressed>,
    /// (when, label, how many in a row)
    last_click: (Instant, String, u32),
}

impl Default for Input {
    fn default() -> Self {
        Input { hits: vec![], wheels: vec![], mouse: (-1.0, -1.0), pressed: None, last_click: (Instant::now(), String::new(), 0) }
    }
}

/// The hits Tab can reach: those on the front-most layer (messages aside).
pub fn focusable(hits: &[Hit]) -> Vec<usize> {
    let front = hits.iter().filter(|h| h.layer < 5 && (h.focus || h.layer > 1)).map(|h| h.layer).max().unwrap_or(0);
    // the drawer and selection bar share the page; menus, dialogs and the viewer take over
    let from = if front > 1 { front } else { 0 };
    hits.iter().enumerate().filter(|(_, h)| h.focus && h.layer >= from && h.layer < 5).map(|(i, _)| i).collect()
}

impl Input {
    /// The front-most hit under a point.
    fn at(&self, x: f32, y: f32) -> Option<usize> {
        self.hits.iter().rposition(|h| h.area.contains(x, y))
    }

    pub fn hit_at(&self, x: f32, y: f32) -> Option<&Hit> {
        self.at(x, y).map(|i| &self.hits[i])
    }

    /// Returns true when something to be drawn may have changed.
    pub fn mouse_move(&mut self, st: &mut State, x: f32, y: f32) -> bool {
        let before = self.at(self.mouse.0, self.mouse.1);
        self.mouse = (x, y);
        if let Some(p) = &self.pressed {
            if let Some(name) = &p.field {
                if let Some(f) = st.fields.get_mut(name) {
                    f.drag(x, y);
                }
                return true;
            }
            if let Some(press) = p.on.press.clone() {
                press(st, x, y);
                return true;
            }
            let moved = (x - p.at.0).abs() > 5.0 || (y - p.at.1).abs() > 5.0;
            if moved && st.drag.is_none() {
                if let Some(files) = &p.on.drag_out {
                    st.drag_out = Some(files.as_ref().clone());
                    self.pressed = None;
                    return true;
                }
                if let Some((drag, start)) = p.on.drag.clone() {
                    if let Some(start) = start {
                        start(st);
                    }
                    st.drag = Some(drag);
                }
            }
            return st.drag.is_some();
        }
        self.at(x, y) != before
    }

    pub fn mouse_leave(&mut self) {
        if self.pressed.is_none() {
            self.mouse = (-1.0, -1.0);
        }
    }

    pub fn mouse_down(&mut self, st: &mut State, x: f32, y: f32) {
        self.mouse = (x, y);
        st.kb = None;
        let hit = self.at(x, y).map(|i| &self.hits[i]);
        // a click outside an open menu only closes it
        if st.menu.is_some() && hit.is_none_or(|h| h.layer < 2) {
            st.menu = None;
            return;
        }
        let Some(h) = hit else { return st.set_focus(None) };
        let p = Pressed { on: h.on.clone(), label: h.label.clone(), field: h.field.clone(), at: (x, y) };
        let again = self.last_click.1 == p.label && self.last_click.0.elapsed() < Duration::from_millis(500);
        let n = if again { self.last_click.2 + 1 } else { 1 };
        self.last_click = (Instant::now(), p.label.clone(), n);
        st.set_focus(p.field.clone());
        if let Some(name) = &p.field {
            if let Some(f) = st.fields.get_mut(name) {
                f.press(x, y, st.shift, n);
            }
        }
        if let Some(press) = p.on.press.clone() {
            press(st, x, y);
        }
        self.pressed = Some(p);
    }

    pub fn mouse_up(&mut self, st: &mut State, x: f32, y: f32) {
        let Some(p) = self.pressed.take() else {
            st.drag = None;
            return;
        };
        if let Some(release) = &p.on.release {
            return release(st);
        }
        if let Some(drag) = st.drag.take() {
            let target = self.hits.iter().rev().find(|h| h.area.contains(x, y) && h.on.drop.is_some()).and_then(|h| h.on.drop.clone());
            if let Some(drop) = target {
                drop(st, &drag);
            }
            return;
        }
        // released on what was pressed
        if self.hit_at(x, y).is_none_or(|h| h.label != p.label) {
            return;
        }
        if self.last_click.2 == 2 {
            if let Some(double) = &p.on.double {
                self.last_click.2 = 0;
                return double(st);
            }
        }
        if let Some(click) = &p.on.click {
            click(st);
        }
    }

    pub fn right_click(&mut self, st: &mut State, x: f32, y: f32) {
        st.menu = None;
        if let Some(context) = self.hit_at(x, y).and_then(|h| h.on.context.clone()) {
            context(st, x, y);
        }
    }

    /// `notches`: positive is away from you.
    pub fn wheel(&mut self, st: &mut State, notches: f32) {
        if st.ctrl {
            return st.set_zoom(f64::from(st.zoom()) + if notches > 0.0 { 0.1 } else { -0.1 });
        }
        let (x, y) = self.mouse;
        // the front-most area that can still move
        let front = self.hits.iter().rev().find(|h| h.area.contains(x, y)).map_or(0, |h| h.layer);
        let target = self.wheels.iter().rev().filter(|w| w.2 >= front.min(4) && w.0.contains(x, y)).max_by_key(|w| w.2).map(|w| w.1.clone());
        if let Some(s) = target.and_then(|name| st.scroll.get_mut(&name)) {
            s.offset = (s.offset - notches * 80.0).clamp(0.0, s.max);
        }
        if st.menu.is_some() && front < 2 {
            st.menu = None;
        }
    }

    // ---------- the keyboard ----------

    fn move_focus(&mut self, st: &mut State, back: bool) {
        let list = focusable(&self.hits);
        if list.is_empty() {
            return;
        }
        let n = list.len() as isize;
        let now = st.kb.map(|k| k as isize).or_else(|| st.focus.as_ref().and_then(|f| list.iter().position(|&i| self.hits[i].field.as_ref() == Some(f))).map(|p| p as isize));
        let next = match now {
            Some(k) => (k + if back { -1 } else { 1 }).rem_euclid(n),
            None => {
                if back { n - 1 } else { 0 }
            }
        } as usize;
        let h = &self.hits[list[next]];
        let field = h.field.clone();
        st.set_focus(field);
        st.kb = Some(next);
        // bring it into view
        if let Some((name, full)) = h.scrolled.clone() {
            if let Some((view, ..)) = self.wheels.iter().find(|w| w.1 == name) {
                if let Some(s) = st.scroll.get_mut(&name) {
                    if full.y < view.y {
                        s.offset = (s.offset - (view.y - full.y) - 20.0).max(0.0);
                    } else if full.bottom() > view.bottom() {
                        s.offset = (s.offset + full.bottom() - view.bottom() + 20.0).min(s.max);
                    }
                }
            }
        }
    }

    /// Returns true when the key was used (its character must not be typed too).
    pub fn key(&mut self, st: &mut State, vk: VIRTUAL_KEY, alt: bool, clip: &mut dyn Clip) -> bool {
        let (ctrl, shift) = (st.ctrl, st.shift);
        if ctrl && !alt {
            let zoom = match vk {
                VK_OEM_PLUS | VK_ADD => Some(f64::from(st.zoom()) + 0.1),
                VK_OEM_MINUS | VK_SUBTRACT => Some(f64::from(st.zoom()) - 0.1),
                VK_0 | VK_NUMPAD0 => Some(1.0),
                _ => None,
            };
            if let Some(z) = zoom {
                st.set_zoom(z);
                return true;
            }
        }
        if vk == VK_TAB {
            self.move_focus(st, shift);
            return true;
        }
        if vk == VK_ESCAPE {
            st.kb = None;
            if st.menu.take().is_some() {
            } else if st.viewer.take().is_some() {
            } else if st.dialog.is_some() {
                st.dismiss_dialog();
            } else if st.focus.is_some() {
                st.set_focus(None);
            } else if !st.selected.is_empty() {
                st.selected.clear();
            } else {
                st.drawer = None;
            }
            return true;
        }
        if let Some(name) = st.focus.clone() {
            if vk == VK_RETURN {
                st.field_entered(&name);
                return true;
            }
            let did = st.fields.get_mut(&name).map_or(Did::Nothing, |f| f.key(vk, ctrl, shift, clip));
            if did == Did::Changed {
                st.field_changed(&name);
            }
            return did != Did::Nothing;
        }
        // Enter or Space on whatever Tab landed on
        if let Some(k) = st.kb {
            if vk == VK_RETURN || vk == VK_SPACE {
                let click = focusable(&self.hits).get(k).and_then(|&i| self.hits[i].on.click.clone());
                if let Some(click) = click {
                    click(st);
                }
                return true;
            }
        }
        if st.viewer.is_some() {
            return match vk {
                VK_LEFT => {
                    st.step_viewer(-1);
                    true
                }
                VK_RIGHT => {
                    st.step_viewer(1);
                    true
                }
                _ => false,
            };
        }
        if st.dialog.is_some() || st.menu.is_some() || alt {
            return false;
        }
        // scrolling the page
        let page = match st.view {
            View::Sort => "sort".to_string(),
            View::Library => "library".into(),
            View::Review => "review".into(),
            View::Activity => "activity".into(),
            View::Categories => "categories".into(),
            View::Cleanup => "cleanup".into(),
            View::Insights => format!("insights {}", st.insights_tab),
            View::Settings => "settings".into(),
        };
        if matches!(vk, VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END) {
            if let Some(s) = st.scroll.get_mut(&page) {
                let to = match vk {
                    VK_UP => s.offset - 60.0,
                    VK_DOWN => s.offset + 60.0,
                    VK_PRIOR => s.offset - s.view * 0.9,
                    VK_NEXT => s.offset + s.view * 0.9,
                    VK_HOME => 0.0,
                    _ => s.max,
                };
                s.offset = to.clamp(0.0, s.max);
            }
            return true;
        }
        if ctrl {
            if vk == VK_A && matches!(st.view, View::Sort | View::Library) {
                st.select_all();
                return true;
            }
            return false;
        }
        if st.view == View::Review {
            let digit = match vk.0 {
                0x31..=0x39 => Some(usize::from(vk.0 - 0x31)),
                0x61..=0x69 => Some(usize::from(vk.0 - 0x61)),
                _ => None,
            };
            if let Some(name) = digit.and_then(|d| st.category_names().get(d).cloned()) {
                st.review_file(&name);
                return true;
            }
            match vk {
                VK_RETURN if st.review_tab == 1 => st.review_ok(),
                VK_A => {
                    let pick = st.review_current().and_then(|it| st.ai.get(&it.p)).and_then(|a| a.as_ref().ok()).and_then(|a| a["c"].as_str().map(String::from));
                    match pick {
                        Some(c) => st.review_file(&c),
                        None => return false,
                    }
                }
                VK_RIGHT | VK_S => st.review_to(st.review_index as isize + 1),
                VK_LEFT => st.review_to(st.review_index as isize - 1),
                _ => return false,
            }
            return true;
        }
        false
    }

    pub fn character(&mut self, st: &mut State, c: u16) {
        match st.focus.clone() {
            Some(name) => {
                if st.fields.get_mut(&name).map_or(Did::Nothing, |f| f.character(c)) == Did::Changed {
                    st.field_changed(&name);
                }
            }
            None if c == u16::from(b'/') && st.dialog.is_none() => st.set_focus(Some("search".into())),
            None => {}
        }
    }
}

impl State {
    /// Moves the typing cursor; boxes that save do so when left.
    pub fn set_focus(&mut self, to: Option<String>) {
        if self.focus == to {
            return;
        }
        let left = std::mem::replace(&mut self.focus, to);
        self.caret_on = true;
        match left.as_deref() {
            Some("names") => self.save_names(),
            Some("key") => self.save_key(),
            _ => {}
        }
    }

    pub fn field_entered(&mut self, name: &str) {
        match name {
            "search" => {
                let q = self.field_text("search");
                self.set_focus(None);
                self.search(q, None);
            }
            "prompt" => self.answer_prompt(),
            "kw_new" => self.keyword_entered(),
            "names" | "key" => self.set_focus(None),
            _ => {}
        }
    }

    pub fn field_changed(&mut self, name: &str) {
        if name == "act_q" {
            self.entries_shown = 250;
        }
    }
}

//! A small toolkit: each frame the pages draw themselves and record what can be pointed at
//! (`hits`), with what happens then. Nothing is retained between frames.

use crate::gfx::{self, Align, R, Surface, Wrap, bold, fade, r, text};
use crate::state::State;
use crate::theme::Theme;
use crate::thumbs::{Key, Thumb};
use std::rc::Rc;

pub type Act = Rc<dyn Fn(&mut State)>;
/// An action that wants to know where the mouse is.
pub type At = Rc<dyn Fn(&mut State, f32, f32)>;

/// Something being dragged inside the window.
#[derive(Clone, PartialEq)]
pub enum Drag {
    /// The selected screenshots.
    Cards,
    /// A category, to reorder it.
    Category(usize),
}

#[derive(Clone, Default)]
pub struct On {
    pub click: Option<Act>,
    pub double: Option<Act>,
    pub context: Option<At>,
    /// Called when pressed and while dragged (sliders).
    pub press: Option<At>,
    /// Called when a press on it ends (sliders).
    pub release: Option<Act>,
    /// Files that can be dragged out of the window.
    pub drag_out: Option<Rc<Vec<String>>>,
    /// Something to drag onto another part of the window.
    pub drag: Option<(Drag, Option<Act>)>,
    pub drop: Option<Rc<dyn Fn(&mut State, &Drag)>>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Cursor {
    Arrow,
    Hand,
    Text,
}

pub struct Hit {
    pub area: R,
    pub layer: u8,
    /// What it is, for the tests.
    pub label: String,
    pub on: On,
    pub cursor: Cursor,
    pub tip: Option<String>,
    /// Reachable with Tab.
    pub focus: bool,
    /// A text field's name.
    pub field: Option<String>,
    /// The scrolling area it's in, and where it is before clipping.
    pub scrolled: Option<(String, R)>,
}

impl Hit {
    pub fn click(&mut self, f: impl Fn(&mut State) + 'static) -> &mut Self {
        self.on.click = Some(Rc::new(f));
        self.cursor = Cursor::Hand;
        self.focus = true;
        self
    }
    pub fn act(&mut self, f: Act) -> &mut Self {
        self.on.click = Some(f);
        self.cursor = Cursor::Hand;
        self.focus = true;
        self
    }
    pub fn tip(&mut self, t: impl Into<String>) -> &mut Self {
        self.tip = Some(t.into());
        self
    }
}

// ---------- buttons ----------

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Normal,
    Primary,
    Danger,
    /// No box until hovered, in the given colour.
    Ghost(u32),
}

#[derive(Clone)]
pub struct Btn {
    pub icon: &'static str,
    pub label: String,
    pub kind: Kind,
    pub mini: bool,
    pub enabled: bool,
}

impl Btn {
    pub fn new(label: impl Into<String>) -> Btn {
        Btn { icon: "", label: label.into(), kind: Kind::Normal, mini: false, enabled: true }
    }
    pub fn icon(mut self, i: &'static str) -> Btn {
        self.icon = i;
        self
    }
    pub fn primary(mut self) -> Btn {
        self.kind = Kind::Primary;
        self
    }
    pub fn danger(mut self) -> Btn {
        self.kind = Kind::Danger;
        self
    }
    pub fn ghost(mut self, colour: u32) -> Btn {
        self.kind = Kind::Ghost(colour);
        self
    }
    pub fn mini(mut self) -> Btn {
        self.mini = true;
        self
    }
    pub fn enabled(mut self, on: bool) -> Btn {
        self.enabled = on;
        self
    }
    fn font(&self) -> gfx::Font {
        bold(if self.mini { 12.5 } else { 13.5 })
    }
    pub fn height(&self) -> f32 {
        if self.mini { 30.0 } else { 36.0 }
    }
    pub fn width(&self) -> f32 {
        let pad = if self.mini { 10.0 } else { 14.0 };
        let icon = if self.icon.is_empty() { 0.0 } else if self.label.is_empty() { 16.0 } else { 23.0 };
        let label = if self.label.is_empty() { 0.0 } else { width(&self.label, self.font()) };
        pad * 2.0 + icon + label
    }
}

/// The width of one line of text, rounded up.
pub fn width(s: &str, f: gfx::Font) -> f32 {
    gfx::measure(s, f, 4000.0, Wrap::Line).0.ceil() + 1.0
}

/// The height of text wrapped to `w`.
pub fn height(s: &str, f: gfx::Font, w: f32) -> f32 {
    gfx::measure(s, f, w, Wrap::Words).1.ceil()
}

/// A control in a row of controls (page headers, setting lines).
pub enum Control {
    Button(Btn, Act),
    /// A segmented choice: (label, chosen, action).
    Seg(Vec<(String, bool, Act)>),
    Slider { name: &'static str, value: f32, set: Rc<dyn Fn(&mut State, f32)>, done: Act, w: f32 },
    Switch(String, bool, Act),
    Field { name: String, w: f32, placeholder: String },
}

impl Control {
    pub fn width(&self) -> f32 {
        match self {
            Control::Button(b, _) => b.width(),
            Control::Seg(options) => options.iter().map(|o| width(&o.0, bold(13.0)) + 24.0).sum::<f32>() + 6.0 + 2.0 * options.len().saturating_sub(1) as f32,
            Control::Slider { w, .. } | Control::Field { w, .. } => *w,
            Control::Switch(label, ..) => if label.is_empty() { 40.0 } else { width(label, text(13.0)) + 48.0 },
        }
    }
}

// ---------- the frame ----------

pub struct Frame<'a> {
    pub s: &'a Surface,
    pub t: Theme,
    pub w: f32,
    pub h: f32,
    pub mouse: (f32, f32),
    pub hits: Vec<Hit>,
    /// Scrolling areas: (area, name, layer).
    pub wheels: Vec<(R, String, u8)>,
    clips: Vec<R>,
    scrolling: Vec<String>,
    /// 0 the page, 1 drawer and selection bar, 2 menu, 3 dialog, 4 picture viewer, 5 messages.
    pub layer: u8,
    /// Areas covered by something on a higher layer.
    pub blocks: Vec<(u8, R)>,
}

impl<'a> Frame<'a> {
    pub fn new(s: &'a Surface, t: Theme, w: f32, h: f32, mouse: (f32, f32)) -> Frame<'a> {
        Frame { s, t, w, h, mouse, hits: vec![], wheels: vec![], clips: vec![], scrolling: vec![], layer: 0, blocks: vec![] }
    }

    pub fn screen(&self) -> R {
        r(0.0, 0.0, self.w, self.h)
    }

    fn clip(&self) -> R {
        self.clips.last().copied().unwrap_or_else(|| self.screen())
    }

    pub fn push_clip(&mut self, area: R) {
        let c = self.clip().intersect(area);
        self.clips.push(c);
        self.s.push_clip(c);
    }

    pub fn pop_clip(&mut self) {
        self.clips.pop();
        self.s.pop_clip();
    }

    /// Whether any of it can be seen (for skipping off-screen rows).
    pub fn visible(&self, area: R) -> bool {
        let i = self.clip().intersect(area);
        i.w > 0.0 && i.h > 0.0
    }

    /// Is the mouse on it, with nothing in front?
    pub fn hover(&self, area: R) -> bool {
        let (x, y) = self.mouse;
        self.clip().intersect(area).contains(x, y) && !self.blocks.iter().any(|(l, b)| *l > self.layer && b.contains(x, y))
    }

    /// Records something that can be pointed at.
    pub fn hit(&mut self, label: impl Into<String>, area: R) -> &mut Hit {
        let scrolled = self.scrolling.last().map(|s| (s.clone(), area));
        let area = self.clip().intersect(area);
        self.hits.push(Hit { area, layer: self.layer, label: label.into(), on: On::default(), cursor: Cursor::Arrow, tip: None, focus: false, field: None, scrolled });
        self.hits.last_mut().expect("just pushed")
    }

    // ----- text and shapes -----

    pub fn text(&self, s: &str, area: R, f: gfx::Font, c: u32) {
        self.s.text(s, area, f, c, Align::Left)
    }
    pub fn center(&self, s: &str, area: R, f: gfx::Font, c: u32) {
        self.s.text(s, area, f, c, Align::Center)
    }
    pub fn right(&self, s: &str, area: R, f: gfx::Font, c: u32) {
        self.s.text(s, area, f, c, Align::Right)
    }
    pub fn icon(&self, g: &str, area: R, size: f32, c: u32) {
        self.s.glyph(g, area, size, c)
    }
    /// Wrapped text; returns the height it takes.
    pub fn paragraph(&self, s: &str, x: f32, y: f32, w: f32, f: gfx::Font, c: u32) -> f32 {
        let h = height(s, f, w);
        if self.visible(r(x, y, w, h)) {
            self.s.paragraph(s, r(x, y, w, h + 2.0), f, c, Align::Left);
        }
        h
    }
    /// A raised box (cards, panels).
    pub fn boxed(&self, area: R, radius: f32) {
        self.s.panel(area, radius, self.t.panel, self.t.line);
    }
    pub fn shadow(&self, area: R, radius: f32) {
        for step in 1..=6 {
            let d = step as f32 * 2.5;
            self.s.fill(r(area.x - d, area.y - d + 5.0, area.w + 2.0 * d, area.h + 2.0 * d), radius + d, if self.t.dark { 0x12_00_00_00 } else { 0x07_10_18_28 });
        }
    }

    // ----- widgets -----

    /// Draws a button; set what it does on the returned hit.
    pub fn button(&mut self, b: &Btn, x: f32, y: f32) -> &mut Hit {
        let t = self.t;
        let area = r(x, y, b.width(), b.height());
        let hot = b.enabled && self.hover(area);
        let (fill, line, mut fg) = match b.kind {
            Kind::Normal => (t.panel, if hot { t.line2 } else { t.line }, t.text),
            Kind::Primary => (if hot { t.accent2 } else { t.accent }, if hot { t.accent2 } else { t.accent }, 0xFFFF_FFFF),
            Kind::Danger => (t.panel, if hot { t.line2 } else { t.line }, t.danger),
            Kind::Ghost(c) => (if hot { 0x33_7F_7F_7F } else { 0 }, 0, c),
        };
        let (mut fill, mut line) = (fill, line);
        if !b.enabled {
            (fill, line, fg) = (fade(fill, 0.5), fade(line, 0.5), fade(fg, 0.5));
        }
        self.s.panel(area, 9.0, fill, line);
        let pad = if b.mini { 10.0 } else { 14.0 };
        let mut tx = area.x + pad;
        if !b.icon.is_empty() {
            self.icon(b.icon, r(tx, area.y, 16.0, area.h), if b.mini { 12.0 } else { 13.5 }, fg);
            tx += 23.0;
        }
        if !b.label.is_empty() {
            self.text(&b.label, r(tx, area.y, area.right() - tx, area.h), b.font(), fg);
        }
        let label = if b.label.is_empty() { b.icon.to_string() } else { b.label.clone() };
        let enabled = b.enabled;
        let hit = self.hit(label, area);
        if enabled {
            hit.cursor = Cursor::Hand;
        } else {
            // swallows clicks without doing anything
            hit.label = format!("{} (off)", hit.label);
        }
        hit
    }

    /// A button with its action.
    pub fn press(&mut self, b: &Btn, x: f32, y: f32, act: Act) -> f32 {
        let (w, on) = (b.width(), b.enabled);
        let hit = self.button(b, x, y);
        if on {
            hit.act(act);
        }
        w
    }

    pub fn icon_button(&mut self, area: R, glyph: &str, tip: &str, boxed: bool) -> &mut Hit {
        let t = self.t;
        let hot = self.hover(area);
        if boxed {
            self.s.panel(area, 9.0, t.panel, if hot { t.line2 } else { t.line });
        } else if hot {
            self.s.fill(area, 8.0, t.panel2);
        }
        self.icon(glyph, area, 13.0, if hot { t.text } else { t.text2 });
        let hit = self.hit(if tip.is_empty() { glyph.to_string() } else { tip.to_string() }, area);
        hit.cursor = Cursor::Hand;
        if !tip.is_empty() {
            hit.tip(tip);
        }
        hit
    }

    /// A filter chip; returns its width.
    pub fn chip_width(label: &str, count: Option<&str>, swatch: Option<u32>) -> f32 {
        24.0 + width(label, bold(13.0)) + count.map_or(0.0, |c| width(c, text(12.0)) + 8.0) + swatch.map_or(0.0, |_| 17.0)
    }

    pub fn chip(&mut self, x: f32, y: f32, label: &str, count: Option<&str>, swatch: Option<u32>, on: bool) -> &mut Hit {
        let t = self.t;
        let area = r(x, y, Self::chip_width(label, count, swatch), 32.0);
        let hot = self.hover(area);
        let (fill, line, fg) = if on { (t.text, t.text, t.bg) } else { (t.panel, if hot { t.line2 } else { t.line }, if hot { t.text } else { t.text2 }) };
        self.s.panel(area, 16.0, fill, line);
        let mut cx = x + 12.0;
        if let Some(c) = swatch {
            self.s.fill(r(cx, y + 11.5, 9.0, 9.0), 3.0, c);
            cx += 17.0;
        }
        let lw = width(label, bold(13.0));
        self.text(label, r(cx, y, lw, 32.0), bold(13.0), fg);
        if let Some(n) = count {
            self.text(n, r(cx + lw + 8.0, y, area.right() - cx - lw - 8.0, 32.0), text(12.0), fade(fg, 0.7));
        }
        let hit = self.hit(label.to_string(), area);
        hit.cursor = Cursor::Hand;
        hit
    }

    /// A segmented choice; returns its width. `stretch` widens the options to fill a width.
    pub fn seg(&mut self, x: f32, y: f32, options: &[(String, bool, Act)], stretch: Option<f32>) -> f32 {
        let t = self.t;
        let n = options.len();
        let natural: Vec<f32> = options.iter().map(|o| width(&o.0, bold(13.0)) + 24.0).collect();
        let gaps = 6.0 + 2.0 * n.saturating_sub(1) as f32;
        let extra = stretch.map_or(0.0, |w| ((w - gaps - natural.iter().sum::<f32>()) / n.max(1) as f32).max(0.0));
        let total = natural.iter().sum::<f32>() + extra * n as f32 + gaps;
        self.s.panel(r(x, y, total, 36.0), 10.0, t.panel2, t.line);
        let mut cx = x + 3.0;
        for ((label, on, act), w) in options.iter().zip(natural) {
            let area = r(cx, y + 3.0, w + extra, 30.0);
            if *on {
                self.s.panel(area, 7.0, t.panel, t.line);
            }
            let fg = if *on || self.hover(area) { t.text } else { t.text2 };
            self.center(label, area, bold(13.0), fg);
            self.hit(label.clone(), area).act(act.clone());
            cx += area.w + 2.0;
        }
        total
    }

    pub fn switch(&mut self, x: f32, y: f32, on: bool, label: &str, act: Act) {
        let t = self.t;
        let area = r(x, y, 40.0, 23.0);
        self.s.fill(area, 11.5, if on { t.accent } else { t.line2 });
        self.s.circle(if on { x + 28.5 } else { x + 11.5 }, y + 11.5, 8.5, 0xFFFF_FFFF);
        self.hit(label.to_string(), area).act(act);
    }

    pub fn checkbox(&mut self, x: f32, y: f32, on: bool, label: &str, act: Act) -> f32 {
        let t = self.t;
        let tick = r(x, y + 3.0, 16.0, 16.0);
        if on {
            self.s.fill(tick, 4.0, t.accent);
            self.icon("\u{E73E}", tick, 10.0, 0xFFFF_FFFF);
        } else {
            self.s.panel(tick, 4.0, t.panel2, t.text3);
        }
        let w = width(label, text(13.0));
        self.text(label, r(x + 24.0, y, w, 22.0), text(13.0), t.text2);
        self.hit(label.to_string(), r(x, y, 24.0 + w, 22.0)).act(act);
        24.0 + w
    }

    /// A text field (its contents live in the state, by name).
    pub fn field(&mut self, st: &mut State, name: &str, area: R, placeholder: &str) {
        let t = self.t;
        let focused = st.focus.as_deref() == Some(name);
        if focused {
            self.s.fill(area.inset(-3.0), 12.0, t.accent_soft);
        }
        self.s.panel(area, 9.0, t.panel2, if focused { t.accent } else { t.line });
        let inner = r(area.x + 11.0, area.y + 2.0, area.w - 22.0, area.h - 4.0);
        let caret = focused && st.caret_on;
        let field = st.fields.entry(name.to_string()).or_insert_with(|| crate::textbox::TextBox::new(false));
        if field.is_empty() && !placeholder.is_empty() {
            self.s.text(placeholder, inner, text(13.0), t.text3, Align::Left);
        }
        // clicks only count where the field can be seen
        self.push_clip(area);
        field.draw(self.s, inner, text(13.5), t.text, fade(t.accent, 0.35), caret);
        let hit = self.hit(if placeholder.is_empty() { name } else { placeholder }.to_string(), area);
        hit.cursor = Cursor::Text;
        hit.focus = true;
        hit.field = Some(name.to_string());
        self.pop_clip();
    }

    /// A horizontal slider. `set` gets 0..1 while dragging, `done` when let go.
    pub fn slider(&mut self, area: R, value: f32, name: &str, set: Rc<dyn Fn(&mut State, f32)>, done: Act) {
        let t = self.t;
        let (track_x, track_w) = (area.x + 8.0, area.w - 16.0);
        let cy = area.y + area.h / 2.0;
        let x = track_x + track_w * value.clamp(0.0, 1.0);
        self.s.fill(r(track_x, cy - 2.0, track_w, 4.0), 2.0, t.line2);
        self.s.fill(r(track_x, cy - 2.0, x - track_x, 4.0), 2.0, t.accent);
        self.s.circle(x, cy, 7.0, t.accent);
        let hit = self.hit(name.to_string(), area);
        hit.cursor = Cursor::Hand;
        hit.on.press = Some(Rc::new(move |st, mx, _| set(st, ((mx - track_x) / track_w).clamp(0.0, 1.0))));
        hit.on.release = Some(done);
    }

    pub fn control(&mut self, st: &mut State, c: Control, x: f32, y: f32) {
        match c {
            Control::Button(b, act) => {
                self.press(&b, x, y + (36.0 - b.height()) / 2.0, act);
            }
            Control::Seg(options) => {
                self.seg(x, y, &options, None);
            }
            Control::Slider { name, value, set, done, w } => self.slider(r(x, y + 6.0, w, 24.0), value, name, set, done),
            Control::Switch(label, on, act) => {
                let mut cx = x;
                if !label.is_empty() {
                    let w = width(&label, text(13.0));
                    self.text(&label, r(x, y, w, 36.0), text(13.0), self.t.text3);
                    cx += w + 8.0;
                }
                self.switch(cx, y + 6.5, on, &label, act);
            }
            Control::Field { name, w, placeholder } => self.field(st, &name, r(x, y, w, 36.0), &placeholder),
        }
    }

    /// A page title with its subtitle and controls on the right (below, if they don't fit).
    /// Returns the height used.
    pub fn header(&mut self, st: &mut State, x: f32, y: f32, w: f32, title: &str, sub: &str, controls: Vec<Control>) -> f32 {
        let t = self.t;
        let total: f32 = controls.iter().map(|c| c.width() + 8.0).sum::<f32>() - 8.0;
        let title_w = width(title, gfx::display(22.0)).max(width(sub, text(13.0)).min(420.0));
        let beside = controls.is_empty() || title_w + 24.0 + total <= w;
        let text_w = if beside && !controls.is_empty() { (w - total - 24.0).max(120.0) } else { w };
        self.text(title, r(x, y, text_w, 30.0), gfx::display(22.0), t.text);
        let sub_h = if sub.is_empty() { 0.0 } else { self.paragraph(sub, x, y + 33.0, text_w, text(13.0), t.text3) };
        let mut bottom = y + 33.0 + sub_h;
        if !controls.is_empty() {
            let (mut cx, mut cy) = if beside { (x + w - total, (bottom - 36.0).max(y)) } else { (x, bottom + 10.0) };
            for c in controls {
                let cw = c.width();
                if cx + cw > x + w + 0.5 && cx > x {
                    (cx, cy) = (x, cy + 44.0);
                }
                self.control(st, c, cx, cy);
                cx += cw + 8.0;
            }
            bottom = bottom.max(cy + 36.0);
        }
        bottom - y + 14.0
    }

    /// A rounded label with an optional colour dot; returns its width.
    pub fn pill(&self, x: f32, y: f32, label: &str, dot: Option<u32>, max: f32) -> f32 {
        let t = self.t;
        let w = (width(label, text(12.0)) + 18.0 + dot.map_or(0.0, |_| 14.0)).min(max);
        self.s.panel(r(x, y, w, 22.0), 11.0, t.panel2, t.line);
        let mut cx = x + 9.0;
        if let Some(c) = dot {
            self.s.circle(cx + 4.0, y + 11.0, 4.0, c);
            cx += 14.0;
        }
        self.text(label, r(cx, y, x + w - cx - 6.0, 22.0), text(12.0), t.text);
        w
    }

    /// A small status label; returns its width.
    pub fn badge(&self, x: f32, y: f32, label: &str, colour: Option<u32>) -> f32 {
        let t = self.t;
        let w = width(label, text(11.5)) + 18.0;
        let (fg, line, fill) = match colour {
            Some(c) => (c, fade(c, 0.45), fade(c, 0.08)),
            None => (t.text2, t.line, t.panel2),
        };
        self.s.panel(r(x, y, w, 20.0), 10.0, fill, line);
        self.center(label, r(x, y, w, 20.0), text(11.5), fg);
        w
    }

    /// The middle-of-the-page message when there is nothing to show. Returns the y below it.
    pub fn empty(&mut self, x: f32, y: f32, w: f32, glyph: &str, title: &str, message: &str) -> f32 {
        let t = self.t;
        let cx = x + w / 2.0;
        let mut y = y + 56.0;
        if !glyph.is_empty() {
            self.s.fill(r(cx - 37.0, y, 74.0, 74.0), 22.0, t.accent_soft);
            self.icon(glyph, r(cx - 37.0, y, 74.0, 74.0), 30.0, t.accent);
            y += 90.0;
        }
        if !title.is_empty() {
            self.center(title, r(x, y, w, 24.0), gfx::display(17.0), t.text);
            y += 30.0;
        }
        if !message.is_empty() {
            let mw = w.min(430.0);
            let h = height(message, text(14.0), mw);
            self.s.paragraph(message, r(cx - mw / 2.0, y, mw, h + 2.0), text(14.0), t.text3, Align::Center);
            y += h;
        }
        y + 18.0
    }

    /// A picture. `cover` fills the box (cropping); otherwise it fits inside, centred.
    /// Returns where it was drawn.
    pub fn picture(&mut self, st: &mut State, path: &str, source: u32, area: R, radius: f32, cover: bool) -> Option<R> {
        if !self.visible(area) {
            return None;
        }
        let t = self.t;
        let scale = st.scale;
        // whole steps of 16 pixels, so a window being resized doesn't reload everything
        let step = |v: f32| ((v * scale / 16.0).ceil() * 16.0) as u32;
        let fit = if cover { (step(area.w), step(area.h)) } else { (0, 0) };
        match st.thumbs.get(&Key { path: path.to_string(), source, fit }) {
            Thumb::Ready(img) => {
                if cover {
                    self.s.cover(&img, area, radius);
                    Some(area)
                } else {
                    let k = (area.w / img.w as f32).min(area.h / img.h as f32).min(1.0 / scale);
                    let (w, h) = (img.w as f32 * k, img.h as f32 * k);
                    let shown = r(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
                    self.s.image(&img, shown, 1.0);
                    Some(shown)
                }
            }
            Thumb::Loading => {
                self.s.fill(area, radius, t.panel2);
                None
            }
            Thumb::Bad => {
                self.s.fill(area, radius, t.panel2);
                self.icon("\u{E91B}", area, (area.h / 3.0).min(22.0), t.text3);
                None
            }
        }
    }

    /// A raised card around `body`, which draws at (x, y, width) and returns where it ended.
    /// Returns the card's height.
    pub fn card(&mut self, st: &mut State, name: &str, x: f32, y: f32, w: f32, body: impl FnOnce(&mut Frame, &mut State, f32, f32, f32) -> f32) -> f32 {
        let last = st.heights.get(name).copied().unwrap_or(120.0);
        if self.visible(r(x, y, w, last)) {
            self.boxed(r(x, y, w, last), 14.0);
        }
        let height = body(self, st, x + 18.0, y + 18.0, w - 36.0) - y + 18.0;
        if (height - last).abs() > 0.5 {
            st.heights.insert(name.to_string(), height);
            st.again = true; // draw once more with the right background
        }
        height
    }

    /// A card's heading with its icon; returns the y below it.
    pub fn card_title(&mut self, glyph: &str, title: &str, description: &str, x: f32, y: f32, w: f32) -> f32 {
        let t = self.t;
        self.icon(glyph, r(x, y, 18.0, 22.0), 14.0, t.accent);
        self.text(title, r(x + 26.0, y, w - 26.0, 22.0), bold(15.0), t.text);
        let mut y = y + 28.0;
        if !description.is_empty() {
            y += self.paragraph(description, x, y, w, text(13.0), t.text3) + 12.0;
        }
        y
    }

    /// A card's picture: rounded where the card is, square along the bottom.
    pub fn card_picture(&mut self, st: &mut State, path: &str, area: R, radius: f32) {
        self.picture(st, path, 480, area, radius, true);
        let lower = r(area.x, area.bottom() - radius, area.w, radius);
        if self.visible(lower) {
            self.push_clip(lower);
            self.picture(st, path, 480, area, 0.0, true);
            // the second drawing is not another thing to point at
            self.pop_clip();
        }
    }

    // ----- scrolling -----

    /// Starts a scrolling area; returns the y to start drawing at. End with `scroll_end`.
    pub fn scroll_begin(&mut self, st: &mut State, name: &str, view: R) -> f32 {
        self.wheels.push((self.clip().intersect(view), name.to_string(), self.layer));
        let offset = st.scroll.get(name).map_or(0.0, |s| s.offset);
        self.push_clip(view);
        self.scrolling.push(name.to_string());
        view.y - offset.round()
    }

    /// `bottom` is where the content ended (in the same coordinates).
    pub fn scroll_end(&mut self, st: &mut State, name: &str, view: R, bottom: f32) {
        self.scrolling.pop();
        self.pop_clip();
        let entry = st.scroll.entry(name.to_string()).or_default();
        let content = bottom - (view.y - entry.offset.round());
        entry.max = (content - view.h).max(0.0);
        entry.view = view.h;
        if entry.offset > entry.max {
            entry.offset = entry.max;
            st.again = true;
        }
        let (offset, max) = (entry.offset, entry.max);
        if max > 0.5 {
            let thumb = (view.h * view.h / content).clamp(30.0, view.h);
            let y = view.y + (view.h - thumb) * (offset / max);
            let grab = r(view.right() - 12.0, view.y, 12.0, view.h);
            let hot = self.hover(grab);
            self.s.fill(r(view.right() - if hot { 8.0 } else { 6.0 }, y, if hot { 6.0 } else { 4.0 }, thumb), 3.0, self.t.line2);
            let name = name.to_string();
            let (top, h) = (view.y, view.h);
            let hit = self.hit(format!("scrollbar {name}"), grab);
            hit.on.press = Some(Rc::new(move |st, _, my| {
                if let Some(s) = st.scroll.get_mut(&name) {
                    s.offset = ((my - top - thumb / 2.0) / (h - thumb).max(1.0) * s.max).clamp(0.0, s.max);
                }
            }));
        }
    }
}

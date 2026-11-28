//! The app: one process with the window, the tray icon and background auto-sort. Closing the
//! window frees everything it used; launching the app again brings one back.

use crate::gfx::Surface;
use crate::input::Input;
use crate::state::{self, State};
use crate::textbox;
use crate::theme::Theme;
use crate::ui::{Cursor, Frame};
use crate::win::wide;
use crate::{api, background, settings, shell, sorter};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{BOOL, HRESULT, PCWSTR, implement, w};

static HOST: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

const WM_WAKE: u32 = WM_APP;
const WM_TRAY: u32 = WM_APP + 1;
const WM_REFRESH_TRAY: u32 = WM_APP + 2;
const WM_QUIT_APP: u32 = WM_APP + 3;
const WM_SHOW: u32 = WM_APP + 4;
const TIMER_TICK: usize = 1;
const TIMER_ANIMATE: usize = 2;
const SECOND_LAUNCH: usize = 0x5353;

struct Window {
    hwnd: HWND,
    state: State,
    input: Input,
    surface: Option<Surface>,
    scale: f32,
    dark: Option<bool>,
    tracking: bool,
    swallow: bool,
    animating: bool,
    moved_at: Instant,
    blinked_at: Instant,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

/// The window, if there is one and it isn't busy further up the stack.
fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    WINDOW.with(|w| w.try_borrow_mut().ok().and_then(|mut w| w.as_mut().map(f)))
}

fn host() -> HWND {
    HWND(HOST.load(Ordering::SeqCst) as _)
}

fn post_host(message: u32) {
    if HOST.load(Ordering::SeqCst) != 0 {
        unsafe {
            let _ = PostMessageW(Some(host()), message, WPARAM(0), LPARAM(0));
        }
    }
}

/// Called from worker threads when they have something for the window.
pub fn wake() {
    post_host(WM_WAKE);
}

pub fn refresh_tray() {
    post_host(WM_REFRESH_TRAY);
}

pub fn notify(title: &str, body: &str) {
    let _ = notify_rust::Notification::new().summary(title).body(body).appname("Screenshot Sorter").show();
}

// ---------- the window ----------

fn geometry_file() -> PathBuf {
    settings::app_file("window_state.json")
}

fn saved_geometry() -> Value {
    std::fs::read_to_string(geometry_file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(json!({}))
}

/// Remember where the window was, to open it there next time.
fn save_geometry(hwnd: HWND) {
    let max = unsafe { IsZoomed(hwnd).as_bool() };
    let mut g = saved_geometry();
    g["max"] = json!(max);
    if !max && !unsafe { IsIconic(hwnd).as_bool() } {
        let (mut outer, mut inner) = (RECT::default(), RECT::default());
        unsafe {
            if GetWindowRect(hwnd, &mut outer).is_ok() && GetClientRect(hwnd, &mut inner).is_ok() {
                (g["x"], g["y"], g["w"], g["h"]) = (json!(outer.left), json!(outer.top), json!(inner.right), json!(inner.bottom));
            }
        }
    }
    let _ = settings::write_atomic(&geometry_file(), g.to_string().as_bytes());
}

/// Where to put a new window: where it was last (if still on a screen), else centred at a size
/// that fits.
fn place(hwnd: HWND) {
    unsafe {
        let g = saved_geometry();
        let get = |k: &str| g[k].as_i64().map(|v| v as i32);
        let flags = SWP_NOZORDER | SWP_NOACTIVATE;
        let outer_size = |w: i32, h: i32, dpi: u32| {
            let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
            let _ = AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE(0), dpi);
            (r.right - r.left, r.bottom - r.top)
        };
        if let (Some(x), Some(y), Some(w), Some(h)) = (get("x"), get("y"), get("w"), get("h")) {
            let grab = POINT { x: x + 120, y: y + 40 };
            if w >= 400 && h >= 300 && !MonitorFromPoint(grab, MONITOR_DEFAULTTONULL).is_invalid() {
                // on that monitor first, so its scaling is known
                let _ = SetWindowPos(hwnd, None, x, y, 400, 300, flags);
                let (ow, oh) = outer_size(w, h, GetDpiForWindow(hwnd));
                let _ = SetWindowPos(hwnd, None, x, y, ow, oh, flags);
                return;
            }
        }
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let _ = GetMonitorInfoW(monitor, &mut info);
        let work = info.rcWork;
        let dpi = GetDpiForWindow(hwnd);
        let k = dpi as f32 / 96.0;
        let w = ((1320.0 * k) as i32).min(((work.right - work.left) as f32 * 0.9) as i32);
        let h = ((860.0 * k) as i32).min(((work.bottom - work.top) as f32 * 0.88) as i32);
        let (ow, oh) = outer_size(w, h, dpi);
        let _ = SetWindowPos(hwnd, None, (work.left + work.right - ow) / 2, (work.top + work.bottom - oh) / 2, ow, oh, flags);
    }
}

/// Shows the window, creating it if needed. `preview`: start a preview of the open folder.
fn open_window(preview: bool) {
    if let Some(hwnd) = with(|w| w.hwnd) {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        force_foreground(hwnd);
        with(|w| w.state.opened_again(preview));
        invalidate(hwnd);
        return;
    }
    let class = wide("ScreenshotSorterWindow");
    let hwnd = unsafe {
        let instance = GetModuleHandleW(None).ok().map(|m| HINSTANCE(m.0));
        let icon = LoadIconW(instance, PCWSTR(1 as _)).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance.unwrap_or_default(), lpszClassName: PCWSTR(class.as_ptr()), hIcon: icon, style: CS_DBLCLKS, ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(WINDOW_EX_STYLE(0), PCWSTR(class.as_ptr()), w!("Screenshot Sorter"), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, None, None, instance, None)
    };
    let Ok(hwnd) = hwnd else { return };
    place(hwnd);
    let now = Instant::now();
    let mut state = State::new();
    state.start(preview);
    let window = Window { hwnd, state, input: Input::default(), surface: None, scale: 1.0, dark: None, tracking: false, swallow: false, animating: false, moved_at: now, blinked_at: now };
    WINDOW.with_borrow_mut(|w| *w = Some(window));
    unsafe {
        let show = if saved_geometry()["max"].as_bool() == Some(true) { SW_SHOWMAXIMIZED } else { SW_SHOW };
        let _ = ShowWindow(hwnd, show);
        SetTimer(Some(hwnd), TIMER_TICK, 180, None);
    }
    force_foreground(hwnd);
}

fn force_foreground(hwnd: HWND) {
    unsafe {
        use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        let front = GetForegroundWindow();
        let other = GetWindowThreadProcessId(front, None);
        let mine = GetCurrentThreadId();
        // never attach to a hung window: that would hang us with it
        if !front.0.is_null() && other != mine && !IsHungAppWindow(front).as_bool() && AttachThreadInput(mine, other, true).as_bool() {
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            let _ = AttachThreadInput(mine, other, false);
        } else {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

fn invalidate(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

impl Window {
    fn theme(&mut self) -> Theme {
        let theme = Theme::current(self.state.settings["theme"].as_str().unwrap_or("system"));
        if self.dark != Some(theme.dark) {
            self.dark = Some(theme.dark);
            // a title bar in the window's own colour
            let dark = BOOL::from(theme.dark);
            let bgr = |c: u32| COLORREF((c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16 & 0xFF));
            unsafe {
                let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
                let caption = bgr(theme.sidebar);
                let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_CAPTION_COLOR, &caption as *const _ as _, 4);
            }
        }
        theme
    }

    fn paint(&mut self) {
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut client);
        }
        let (pw, ph) = (client.right.max(1), client.bottom.max(1));
        let theme = self.theme();
        self.scale = unsafe { GetDpiForWindow(self.hwnd) } as f32 / 96.0 * self.state.zoom();
        self.state.scale = self.scale;
        if self.surface.as_ref().is_none_or(|s| s.w != pw || s.h != ph) {
            self.surface = Surface::new(pw, ph);
        }
        let Some(surface) = &self.surface else { return };
        let (w, h) = (pw as f32 / self.scale, ph as f32 / self.scale);
        // a second pass when a box turned out a different size than last time
        for _ in 0..3 {
            self.state.again = false;
            let mut frame = Frame::new(surface, theme, w, h, self.input.mouse);
            surface.begin(self.scale, theme.bg);
            shell::paint(&mut self.state, &mut frame);
            surface.end();
            self.input.hits = frame.hits;
            self.input.wheels = frame.wheels;
            if !self.state.again {
                break;
            }
        }
    }

    /// After anything that changed the state: animation timer on or off.
    fn settle(&mut self) {
        let spinning = matches!(self.state.progress, Some((_, 0)));
        if spinning != self.animating {
            self.animating = spinning;
            unsafe {
                if spinning {
                    SetTimer(Some(self.hwnd), TIMER_ANIMATE, 40, None);
                } else {
                    let _ = KillTimer(Some(self.hwnd), TIMER_ANIMATE);
                }
            }
        }
        invalidate(self.hwnd);
    }

    fn tick(&mut self) {
        let now = Instant::now();
        self.state.hidden = unsafe { IsIconic(self.hwnd).as_bool() };
        let mut changed = self.state.tick(now);
        if !self.state.tip_ready && now.duration_since(self.moved_at) > Duration::from_millis(450) {
            self.state.tip_ready = true;
            changed |= self.input.hit_at(self.input.mouse.0, self.input.mouse.1).is_some_and(|h| h.tip.is_some());
        }
        if self.state.focus.is_some() && now.duration_since(self.blinked_at) > Duration::from_millis(530) {
            self.blinked_at = now;
            self.state.caret_on = !self.state.caret_on;
            changed = true;
        }
        if changed {
            self.settle();
        }
    }

    fn modifiers(&mut self) {
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(k.0)) } < 0;
        self.state.ctrl = down(VK_CONTROL);
        self.state.shift = down(VK_SHIFT);
    }
}

/// Handles an event on the window, redraws, then does what must happen with nothing borrowed.
fn event(f: impl FnOnce(&mut Window)) {
    let drag = with(|w| {
        f(w);
        w.settle();
        w.state.drag_out.take()
    });
    if let Some(Some(files)) = drag {
        drag_files(&files);
    }
}

fn point(lp: LPARAM) -> (i32, i32) {
    (i32::from(lp.0 as i16), i32::from((lp.0 >> 16) as i16))
}

unsafe extern "system" fn window_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let design = |w: &Window| {
        let (x, y) = point(lp);
        (x as f32 / w.scale, y as f32 / w.scale)
    };
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = unsafe { BeginPaint(h, &mut ps) };
            with(|w| {
                w.paint();
                if let Some(s) = &w.surface {
                    unsafe {
                        let _ = BitBlt(dc, 0, 0, s.w, s.h, Some(s.dc), 0, 0, SRCCOPY);
                    }
                }
            });
            unsafe {
                let _ = EndPaint(h, &ps);
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => invalidate(h),
        WM_GETMINMAXINFO => {
            let info = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
            let k = unsafe { GetDpiForWindow(h) } as f32 / 96.0;
            info.ptMinTrackSize = POINT { x: (760.0 * k) as i32, y: (520.0 * k) as i32 };
        }
        WM_DPICHANGED => {
            let r = unsafe { &*(lp.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        WM_SETTINGCHANGE => {
            with(|w| w.dark = None);
            invalidate(h);
        }
        WM_TIMER => match wp.0 {
            TIMER_TICK => {
                with(Window::tick);
            }
            _ => invalidate(h),
        },
        WM_MOUSEMOVE => {
            let drag = with(|w| {
                if !w.tracking {
                    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    w.tracking = unsafe { TrackMouseEvent(&mut t).is_ok() };
                }
                let (x, y) = design(w);
                if (x, y) != w.input.mouse {
                    w.moved_at = Instant::now();
                    let had_tip = std::mem::take(&mut w.state.tip_ready);
                    if w.input.mouse_move(&mut w.state, x, y) || had_tip {
                        w.settle();
                    }
                }
                w.state.drag_out.take()
            });
            if let Some(Some(files)) = drag {
                drag_files(&files);
            }
        }
        WM_MOUSELEAVE => {
            with(|w| {
                w.tracking = false;
                w.input.mouse_leave();
                w.state.tip_ready = false;
                w.settle();
            });
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            unsafe {
                SetCapture(h);
                let _ = SetFocus(Some(h));
            }
            event(|w| {
                w.modifiers();
                w.state.tip_ready = false;
                w.moved_at = Instant::now();
                let (x, y) = design(w);
                w.input.mouse_down(&mut w.state, x, y);
            });
        }
        WM_LBUTTONUP => {
            event(|w| {
                w.modifiers();
                let (x, y) = design(w);
                w.input.mouse_up(&mut w.state, x, y);
            });
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        WM_CAPTURECHANGED => {
            with(|w| {
                if w.state.drag.take().is_some() {
                    w.settle();
                }
            });
        }
        WM_RBUTTONUP => event(|w| {
            let (x, y) = design(w);
            w.input.right_click(&mut w.state, x, y);
        }),
        WM_MOUSEWHEEL => event(|w| {
            w.modifiers();
            w.state.tip_ready = false;
            w.input.wheel(&mut w.state, f32::from((wp.0 >> 16) as i16) / 120.0);
        }),
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = VIRTUAL_KEY(wp.0 as u16);
            if msg == WM_SYSKEYDOWN && matches!(vk, VK_F4 | VK_SPACE) {
                return unsafe { DefWindowProcW(h, msg, wp, lp) };
            }
            let mut used = false;
            event(|w| {
                w.modifiers();
                w.state.caret_on = true;
                let alt = unsafe { GetKeyState(i32::from(VK_MENU.0)) } < 0;
                used = w.input.key(&mut w.state, vk, alt, &mut Clipboard(h));
                w.swallow = used;
            });
            if !used {
                return unsafe { DefWindowProcW(h, msg, wp, lp) };
            }
        }
        WM_CHAR => event(|w| {
            if !std::mem::take(&mut w.swallow) {
                w.input.character(&mut w.state, wp.0 as u16);
            }
        }),
        WM_IME_STARTCOMPOSITION => {
            with(|w| {
                if let Some(field) = w.state.focus.as_ref().and_then(|f| w.state.fields.get(f)) {
                    let (x, y, _) = field.caret_point();
                    set_ime_position(h, (x * w.scale) as i32, (y * w.scale) as i32);
                }
            });
            return unsafe { DefWindowProcW(h, msg, wp, lp) };
        }
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            let cursor = with(|w| {
                let mut p = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut p);
                    let _ = ScreenToClient(h, &mut p);
                }
                w.input.hit_at(p.x as f32 / w.scale, p.y as f32 / w.scale).map_or(Cursor::Arrow, |h| h.cursor)
            });
            let id = match cursor {
                Some(Cursor::Hand) => IDC_HAND,
                Some(Cursor::Text) => IDC_IBEAM,
                _ => IDC_ARROW,
            };
            unsafe {
                SetCursor(LoadCursorW(None, id).ok());
            }
            return LRESULT(1);
        }
        WM_CLOSE => {
            save_geometry(h);
            let auto = settings::load().auto_on();
            unsafe {
                let _ = DestroyWindow(h);
            }
            // closing the window keeps auto-sort running; with nothing to do, quit
            if !auto {
                post_host(WM_QUIT_APP);
            }
        }
        WM_DESTROY => {
            // everything the window held goes with it
            WINDOW.with(|w| {
                if let Ok(mut w) = w.try_borrow_mut() {
                    *w = None;
                }
            });
            while state::take().is_some() {}
            crate::gfx::forget_layouts();
        }
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    LRESULT(0)
}

fn set_ime_position(h: HWND, x: i32, y: i32) {
    unsafe {
        let context = ImmGetContext(h);
        if !context.is_invalid() {
            let form = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: POINT { x, y }, ..Default::default() };
            let _ = ImmSetCompositionWindow(context, &form);
            let _ = ImmReleaseContext(h, context);
        }
    }
}

// ---------- clipboard and drag-and-drop ----------

fn global(bytes: &[u8]) -> Option<HGLOBAL> {
    unsafe {
        let g = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)).ok()?;
        let p = GlobalLock(g) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(g));
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let _ = GlobalUnlock(g);
        Some(g)
    }
}

const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u16 = 15;

/// Text fields' copy and paste.
struct Clipboard(HWND);

impl textbox::Clip for Clipboard {
    fn get(&mut self) -> Option<String> {
        unsafe {
            OpenClipboard(Some(self.0)).ok()?;
            let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|h| {
                let g = HGLOBAL(h.0);
                let p = GlobalLock(g) as *const u16;
                if p.is_null() {
                    return None;
                }
                let units = std::slice::from_raw_parts(p, GlobalSize(g) / 2);
                let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
                let s = String::from_utf16_lossy(&units[..end]);
                let _ = GlobalUnlock(g);
                Some(s)
            });
            let _ = CloseClipboard();
            text
        }
    }

    fn set(&mut self, text: &str) {
        let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        unsafe {
            if OpenClipboard(Some(self.0)).is_err() {
                return;
            }
            if EmptyClipboard().is_ok() {
                if let Some(g) = global(&bytes) {
                    // on success the clipboard owns the memory
                    if SetClipboardData(CF_UNICODETEXT, Some(HANDLE(g.0))).is_err() {
                        let _ = GlobalFree(Some(g));
                    }
                }
            }
            let _ = CloseClipboard();
        }
    }
}

/// A DROPFILES block naming these files.
fn drop_files(paths: &[String]) -> Vec<u8> {
    let header = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, fWide: true.into(), ..Default::default() };
    let mut out = unsafe { std::slice::from_raw_parts(&header as *const _ as *const u8, size_of::<DROPFILES>()) }.to_vec();
    for p in paths {
        out.extend(p.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    }
    out.extend([0, 0]);
    out
}

fn data_object(paths: &[String]) -> Option<IDataObject> {
    unsafe {
        let data: IDataObject = SHCreateDataObject(None, None, None::<&IDataObject>).ok()?;
        let g = global(&drop_files(paths))?;
        let how = FORMATETC { cfFormat: CF_HDROP, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
        let medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: g }, pUnkForRelease: std::mem::ManuallyDrop::new(None) };
        // true: the object now owns the memory
        if data.SetData(&how, &medium, true).is_err() {
            let _ = GlobalFree(Some(g));
            return None;
        }
        Some(data)
    }
}

#[implement(IDropSource)]
struct DragSource;

impl IDropSource_Impl for DragSource_Impl {
    fn QueryContinueDrag(&self, esc: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if esc.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }
    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Drags pictures out of the app, into Discord, a browser, Explorer…
fn drag_files(files: &[String]) {
    let files: Vec<String> = files.iter().filter(|p| api::allowed(&PathBuf::from(p))).take(50).cloned().collect();
    // only while the button is still down: a drag begun later would drop at the next click
    let held = unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } < 0;
    if files.is_empty() || !held {
        return;
    }
    let Some(data) = data_object(&files) else { return };
    let source: IDropSource = DragSource.into();
    let mut effect = DROPEFFECT(0);
    unsafe {
        let _ = DoDragDrop(&data, &source, DROPEFFECT_COPY | DROPEFFECT_LINK, &mut effect);
        let _ = ReleaseCapture();
    }
    with(|w| {
        w.input = Input::default();
        invalidate(w.hwnd);
    });
}

// ---------- the tray icon ----------

fn tray_data() -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: host(), uID: 1, ..Default::default() }
}

/// Adds, updates or removes the icon to match the settings.
fn update_tray() {
    let mut data = tray_data();
    if !settings::load().show_tray_icon {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        }
        return;
    }
    static ICON: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
    let icon = *ICON.get_or_init(|| unsafe {
        CreateIconFromResourceEx(include_bytes!("../icons/tray.png"), true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR).map_or(0, |i| i.0 as isize)
    });
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = WM_TRAY;
    data.hIcon = HICON(icon as _);
    for (slot, c) in data.szTip.iter_mut().zip(background::summary().encode_utf16().take(127)) {
        *slot = c;
    }
    unsafe {
        if !Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() {
            let _ = Shell_NotifyIconW(NIM_ADD, &data);
        }
    }
}

fn tray_menu() {
    let items: [(usize, &str); 6] = [(1, "Open Screenshot Sorter"), (2, "Sort now"), (3, "Pause auto-sort"), (4, "Undo last sort"), (5, "Check for updates"), (6, "Quit")];
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        for (id, label) in items {
            if id == 6 {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            }
            let flags = if id == 3 && background::is_paused() { MF_STRING | MF_CHECKED } else { MF_STRING };
            let label = wide(label);
            let _ = AppendMenuW(menu, flags, id, PCWSTR(label.as_ptr()));
        }
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // or the menu wouldn't close on a click elsewhere
        let _ = SetForegroundWindow(host());
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, host(), None);
        let _ = DestroyMenu(menu);
        id.0
    };
    match chosen {
        1 => open_window(false),
        2 => {
            std::thread::spawn(|| {
                if let Some(w) = background::WORKER.get() {
                    if w.sort_all_now() == 0 {
                        notify("Screenshot Sorter", "Nothing new to sort.");
                    }
                }
            });
        }
        3 => background::set_paused(!background::is_paused()),
        4 => {
            std::thread::spawn(|| {
                let (n, had) = sorter::undo_last();
                notify("Screenshot Sorter", &if had { format!("Moved {n} file(s) back.") } else { "Nothing to undo.".into() });
            });
        }
        5 => {
            std::thread::spawn(|| {
                let v = crate::updater::check(true);
                if let Some(e) = v["error"].as_str() {
                    notify("Couldn't check for updates", e);
                } else if v["available"] == true {
                    notify("Update available", &format!("Version {} is out.", v["latest"].as_str().unwrap_or("")));
                    post_host(WM_SHOW);
                } else {
                    notify("Screenshot Sorter", &format!("You have the newest version ({}).", crate::updater::VERSION));
                }
            });
        }
        6 => quit(),
        _ => {}
    }
}

// ---------- the process ----------

fn quit() {
    if let Some(hwnd) = with(|w| w.hwnd) {
        save_geometry(hwnd);
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
    let data = tray_data();
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        PostQuitMessage(0);
    }
}

/// Another launch of the app (Start menu, Explorer menu, login) ends up here.
fn second_launch(args: &[&str]) {
    match args.first() {
        Some(&"--tray") => {}
        Some(&"--gui-folder") => {
            if let Some(f) = args.get(1) {
                api::open_on(PathBuf::from(f));
            }
            open_window(true);
        }
        _ => open_window(false),
    }
}

unsafe extern "system" fn host_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_WAKE => {
            // messages wait in the queue while the window is busy; the tick picks them up
            let open = WINDOW.with(|w| w.try_borrow().map(|w| w.is_some()).ok());
            match open {
                Some(true) => event(|w| {
                    while let Some(m) = state::take() {
                        w.state.message(m);
                    }
                }),
                Some(false) => while state::take().is_some() {},
                None => unsafe {
                    SetTimer(Some(h), 1, 30, None);
                },
            }
        }
        WM_TIMER => {
            unsafe {
                let _ = KillTimer(Some(h), wp.0);
            }
            wake();
        }
        WM_TRAY => match lp.0 as u32 {
            WM_LBUTTONDBLCLK => open_window(false),
            WM_RBUTTONUP => tray_menu(),
            _ => {}
        },
        WM_REFRESH_TRAY => update_tray(),
        WM_SHOW => open_window(false),
        WM_QUIT_APP => quit(),
        WM_COPYDATA => {
            let data = unsafe { &*(lp.0 as *const COPYDATASTRUCT) };
            if data.dwData == SECOND_LAUNCH {
                let bytes = unsafe { std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize) };
                let text = String::from_utf8_lossy(bytes).into_owned();
                let args: Vec<&str> = text.split('\n').filter(|a| !a.is_empty()).collect();
                second_launch(&args);
            }
            return LRESULT(1);
        }
        WM_ENDSESSION => {
            if let Some(hwnd) = with(|w| w.hwnd) {
                save_geometry(hwnd);
            }
        }
        m if m == TASKBAR_CREATED.load(Ordering::SeqCst) && m != 0 => update_tray(),
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    LRESULT(0)
}

/// Test copies get their own names, so they never talk to the real app.
fn host_class() -> &'static str {
    if std::env::var_os("SS_TEST").is_some() { "ScreenshotSorterHostTest" } else { "ScreenshotSorterHost" }
}

/// The first copy gets the lock (held while it runs); a later one hands over its arguments.
fn single_instance() -> Option<HANDLE> {
    let name = wide(&format!(r"Local\{}", host_class()));
    unsafe {
        let held = CreateMutexW(None, true, PCWSTR(name.as_ptr())).ok()?;
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return Some(held);
        }
        let class = wide(host_class());
        // the first copy may still be starting
        for _ in 0..50 {
            if let Ok(other) = FindWindowW(PCWSTR(class.as_ptr()), None) {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let args = std::env::args().skip(1).collect::<Vec<_>>().join("\n");
                let data = COPYDATASTRUCT { dwData: SECOND_LAUNCH, cbData: args.len() as u32, lpData: args.as_ptr() as _ };
                SendMessageW(other, WM_COPYDATA, Some(WPARAM(0)), Some(LPARAM(&data as *const _ as isize)));
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }
}

/// The app. `show_window` false = start in the background (at login).
pub fn run_app(show_window: bool, start_folder: Option<PathBuf>, preview: bool) {
    unsafe {
        let _ = OleInitialize(None);
    }
    let Some(_lock) = single_instance() else { return };
    if let Some(f) = start_folder {
        api::open_on(f);
    }
    let class = wide(host_class());
    let window = unsafe {
        let instance = GetModuleHandleW(None).ok().map(|m| HINSTANCE(m.0));
        let wc = WNDCLASSW { lpfnWndProc: Some(host_proc), hInstance: instance.unwrap_or_default(), lpszClassName: PCWSTR(class.as_ptr()), ..Default::default() };
        RegisterClassW(&wc);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::SeqCst);
        // top-level (not message-only), so it hears about the taskbar and shutdown
        CreateWindowExW(WS_EX_TOOLWINDOW, PCWSTR(class.as_ptr()), PCWSTR(class.as_ptr()), WS_POPUP, 0, 0, 0, 0, None, None, instance, None)
    };
    let Ok(window) = window else { return };
    HOST.store(window.0 as isize, Ordering::SeqCst);
    background::claim_app(|| post_host(WM_QUIT_APP));
    let _ = background::ON_CHANGE.set(Box::new(refresh_tray));
    update_tray();
    background::start(Some(Box::new(notify)));
    if show_window {
        open_window(preview);
    }
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if let Some(w) = background::WORKER.get() {
        w.shutdown();
    }
}

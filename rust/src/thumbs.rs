//! Pictures for the window, read on a few worker threads, newest request first (what's on
//! screen right now). Online-only OneDrive files have their own lane so they never hold up
//! local ones. The most recently used stay in memory, within a budget.

use crate::gfx::Image;
use crate::{api, imageio, ocr, tools};
use image::RgbaImage;
use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Condvar, Mutex};

/// Which picture, at which size.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub path: String,
    /// The cached thumbnail to start from (160, 480, 820, 1400), or 0 for the picture itself.
    pub source: u32,
    /// Cut to exactly this many pixels, filling them. (0, 0) = keep the picture's shape.
    pub fit: (u32, u32),
}

#[derive(Clone)]
pub enum Thumb {
    Loading,
    Bad,
    Ready(Rc<Image>),
}

/// A loaded picture on its way back to the window.
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

const BUDGET: usize = 96 << 20;
/// Requests waiting beyond this are forgotten (they scrolled past long ago).
const WAITING: usize = 150;

#[derive(Default)]
pub struct Thumbs {
    map: HashMap<Key, (Thumb, u64)>,
    clock: u64,
    bytes: usize,
}

impl Thumbs {
    pub fn get(&mut self, key: &Key) -> Thumb {
        self.clock += 1;
        if let Some(e) = self.map.get_mut(key) {
            e.1 = self.clock;
            return e.0.clone();
        }
        self.map.insert(key.clone(), (Thumb::Loading, self.clock));
        if let Some(dropped) = submit(key.clone()) {
            self.map.remove(&dropped);
        }
        Thumb::Loading
    }

    pub fn arrived(&mut self, key: Key, pixels: Option<Pixels>) {
        let thumb = match pixels {
            Some(p) => {
                self.bytes += p.px.len();
                Thumb::Ready(Rc::new(Image { w: p.w, h: p.h, px: p.px }))
            }
            None => Thumb::Bad,
        };
        self.clock += 1;
        self.map.insert(key, (thumb, self.clock));
        while self.bytes > BUDGET {
            let oldest = self.map.iter().filter(|(_, e)| matches!(e.0, Thumb::Ready(_))).min_by_key(|(_, e)| e.1).map(|(k, _)| k.clone());
            let Some(k) = oldest else { break };
            if let Some((Thumb::Ready(i), _)) = self.map.remove(&k) {
                self.bytes -= i.px.len();
            }
        }
    }

    #[cfg(test)]
    pub fn loading(&self) -> usize {
        self.map.values().filter(|e| matches!(e.0, Thumb::Loading)).count()
    }

    /// Try failed pictures again (a file may have been downloaded or moved back).
    pub fn forget_failures(&mut self) {
        self.map.retain(|_, e| !matches!(e.0, Thumb::Bad));
    }
}

// ---------- the workers ----------

struct Queue {
    items: Mutex<Vec<Key>>,
    ready: Condvar,
}

fn lane(workers: usize, com: bool) -> &'static Queue {
    let q: &'static Queue = Box::leak(Box::new(Queue { items: Mutex::new(Vec::new()), ready: Condvar::new() }));
    for _ in 0..workers {
        std::thread::spawn(move || {
            if com {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
                }
            }
            loop {
                let key = {
                    let mut g = q.items.lock().unwrap();
                    while g.is_empty() {
                        g = q.ready.wait(g).unwrap();
                    }
                    g.pop().unwrap()
                };
                let loaded = std::panic::catch_unwind(|| load(&key)).ok().flatten();
                crate::state::post(crate::state::Msg::Picture(key, loaded));
            }
        });
    }
    q
}

static LOCAL: Lazy<&'static Queue> = Lazy::new(|| lane(4, false));
static CLOUD: Lazy<&'static Queue> = Lazy::new(|| lane(2, true));

/// Queues a request; returns one that had to be dropped to make room.
fn submit(key: Key) -> Option<Key> {
    let q: &Queue = if ocr::online_only(&PathBuf::from(&key.path)) { &CLOUD } else { &LOCAL };
    let mut items = q.items.lock().unwrap();
    let dropped = (items.len() >= WAITING).then(|| items.remove(0));
    items.push(key);
    q.ready.notify_one();
    dropped
}

fn load(key: &Key) -> Option<Pixels> {
    let p = PathBuf::from(&key.path);
    if !api::allowed(&p) {
        return None;
    }
    let img = if key.source == 0 {
        let full = imageio::open(&p)?;
        if full.width().max(full.height()) > 2560 { full.thumbnail(2560, 2560) } else { full }
    } else {
        let bytes = if ocr::online_only(&p) { tools::cloud_thumb_bytes(&p, key.source) } else { tools::thumb_bytes(&p, key.source) };
        image::load_from_memory(&bytes?).ok()?
    };
    let (w, h) = key.fit;
    let img = if w > 0 && h > 0 { img.resize_to_fill(w, h, image::imageops::FilterType::Triangle) } else { img };
    Some(premultiplied(img.into_rgba8()))
}

/// RGBA to the premultiplied BGRA that Direct2D draws.
fn premultiplied(img: RgbaImage) -> Pixels {
    let (w, h) = img.dimensions();
    let mut px = img.into_raw();
    for p in px.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        let mul = |c: u8| ((u32::from(c) * a + 127) / 255) as u8;
        (p[0], p[1], p[2]) = (mul(p[2]), mul(p[1]), mul(p[0]));
    }
    Pixels { w, h, px }
}

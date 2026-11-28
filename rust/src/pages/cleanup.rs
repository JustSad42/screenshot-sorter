//! Clean up: camera photos, duplicates, and shrinking pictures.

use super::grid::act;
use crate::gfx::{R, bold, r, text};
use crate::state::{Json, State, base_name, count, plural};
use crate::ui::{Btn, Frame};
use serde_json::{Value, json};

/// (name, what it converts, size afterwards as a part, explanation)
const FORMATS: [(&str, &str, f64, &str); 2] = [
    ("AVIF", "PNG and WebP", 0.15, "Converts PNG and WebP screenshots to AVIF (quality 80). Usually 80-90% smaller and looks the same, text included - but it is not pixel-for-pixel identical. Originals are kept in a backup folder next to the app until you delete them."),
    ("WebP", "PNG", 0.6, "Converts PNG screenshots to lossless WebP - pixel-for-pixel identical, usually 30-50% smaller. Originals go to the Recycle Bin."),
];

fn megabytes(bytes: f64) -> String {
    count((bytes / 1e6).round() as usize)
}

impl State {
    pub fn refresh_estimate(&mut self) {
        let webp = self.webp;
        self.call("size_estimate", json!([if webp { "webp" } else { "avif" }]), move |s, r| {
            if let Ok(v) = r {
                s.estimate = Some((webp, v));
            }
        });
    }

    fn find_photos(&mut self) {
        self.job("photos_scan", json!({}), "Looking for camera photos…", |s, r| s.photo_scan = Some(r));
    }

    fn move_photos(&mut self) {
        let n = self.photo_scan.as_ref().map_or(0, |p| p.n("count") as usize);
        self.confirm("Move photos", &format!("Move {} camera photos to Photos (a folder per month)? It's one batch you can undo from Activity.", count(n)), "Move", false, |s| {
            s.job("photos", json!({}), "Moving photos…", |s, r| {
                s.photo_scan = None;
                s.refresh_estimate();
                s.toast(&format!("Moved {} photos to Photos", count(r.n("moved") as usize)), "Undo all from Activity if you change your mind.");
            });
        });
    }

    fn find_duplicates(&mut self) {
        self.job("dups", json!({"all": !self.duplicates_here}), "Comparing pictures…", |s, r| {
            s.duplicates = r.list("groups").iter().filter_map(Value::as_array).map(|g| g.iter().filter_map(Value::as_str).map(String::from).collect()).collect();
            let n = s.duplicates.len();
            s.toast(&if n > 0 { format!("{} of duplicates", plural(n, "group")) } else { "No duplicates found".into() }, "");
        });
    }

    fn recycle_duplicates(&mut self) {
        // everything but the best copy of each group
        let extra: Vec<String> = self.duplicates.iter().flat_map(|g| g.iter().skip(1).cloned()).collect();
        self.confirm("Recycle extra copies", &format!("Send {} extra copies to the Recycle Bin? You can restore them from there.", extra.len()), "Recycle", true, move |s| {
            s.job("recycle", json!({"paths": extra.clone()}), "Recycling…", |s, r| {
                s.duplicates.clear();
                s.refresh_estimate();
                s.toast(&format!("Sent {} files to the Recycle Bin", r.n("removed")), "");
            });
        });
    }

    fn convert(&mut self, files: usize, size: f64) {
        let webp = self.webp;
        let format = FORMATS[usize::from(webp)];
        let message = if webp {
            format!("Convert {files} PNGs ({} MB) to lossless WebP? Pictures stay identical; originals go to the Recycle Bin.", megabytes(size))
        } else {
            format!("Convert {files} screenshots ({} MB) to AVIF? They'll look the same but won't be pixel-identical. The originals move to the backup folder, so you can check the results before deleting them.", megabytes(size))
        };
        self.confirm(&format!("Convert to {}", format.0), &message, "Convert", false, move |s| {
            s.job("shrink", json!({"mode": if webp { "webp" } else { "avif" }}), &format!("Converting to {}…", format.0), |s, r| {
                s.toast(&format!("Converted {} files", r.n("converted")), &format!("{} MB → {} MB", megabytes(r.n("before")), megabytes(r.n("after"))));
                s.refresh_estimate();
            });
        });
    }
}

pub fn paint(st: &mut State, f: &mut Frame, view: R) {
    let top = f.scroll_begin(st, "cleanup", view);
    let w = (view.w - 44.0).min(1500.0);
    let x = view.x + (view.w - w) / 2.0;
    let mut y = top + 20.0;
    y += f.header(st, x, y, w, "Clean up", "Free up space and remove copies. Anything removed goes to the Recycle Bin.", vec![]);
    let cols = (((w + 16.0) / 356.0).floor() as usize).clamp(1, 3);
    let cw = (w - 16.0 * (cols - 1) as f32) / cols as f32;
    let mut row_h = 0.0f32;
    for i in 0..3 {
        let col = i % cols;
        if col == 0 && i > 0 {
            y += row_h + 16.0;
            row_h = 0.0;
        }
        let cx = x + col as f32 * (cw + 16.0);
        let h = f.card(st, &format!("cleanup {i}"), cx, y, cw, |f, st, x, y, w| match i {
            0 => photos(f, st, x, y, w),
            1 => duplicates(f, st, x, y, w),
            _ => space(f, st, x, y, w),
        });
        row_h = row_h.max(h);
    }
    f.scroll_end(st, "cleanup", view, y + row_h + 60.0);
}

fn photos(f: &mut Frame, st: &mut State, x: f32, y: f32, w: f32) -> f32 {
    let t = f.t;
    let mut y = f.card_title("\u{E722}", "Photos", "Camera photos aren't screenshots. This finds pictures taken with a camera or phone (they carry camera details) and moves them to Photos, in a folder per month. New photos are filed there automatically.", x, y, w);
    let mut found = 0;
    if let Some(scan) = st.photo_scan.clone() {
        found = scan.n("count") as usize;
        let message = if found > 0 {
            let folders: Vec<String> = scan.list("folders").iter().map(|f| format!("{}: {}", f[0].as_str().unwrap_or(""), count(f[1].as_u64().unwrap_or(0) as usize))).collect();
            format!("{} filed as screenshots or loose ({})", plural(found, "camera photo"), folders.join(", "))
        } else {
            "No camera photos outside Photos.".into()
        };
        y += f.paragraph(&message, x, y, w, text(13.5), t.text2) + 10.0;
        let samples = scan.list("samples");
        let mut sx = x;
        for p in samples.iter().filter_map(Value::as_str) {
            if sx + 72.0 > x + w {
                break;
            }
            f.picture(st, p, 160, r(sx, y, 72.0, 46.0), 7.0, true);
            f.hit(format!("photo {p}"), r(sx, y, 72.0, 46.0)).tip(base_name(p));
            sx += 78.0;
        }
        if !samples.is_empty() {
            y += 56.0;
        }
    }
    let idle = !st.busy();
    let bw = f.press(&Btn::new("Find photos").icon("\u{E721}").enabled(idle), x, y, act(|s| s.find_photos()));
    f.press(&Btn::new("Move to Photos").icon("\u{E8DE}").primary().enabled(idle && found > 0), x + bw + 8.0, y, act(|s| s.move_photos()));
    y + 36.0
}

fn duplicates(f: &mut Frame, st: &mut State, x: f32, y: f32, w: f32) -> f32 {
    let t = f.t;
    let mut y = f.card_title("\u{E8C8}", "Duplicates", "Finds pictures that look the same. The best copy in each group is kept: the sharpest, then the one already in a category.", x, y, w);
    let here = st.duplicates_here;
    f.checkbox(x, y, !here, "Compare across all watched folders", act(move |s| s.duplicates_here = !here));
    y += 32.0;
    let idle = !st.busy();
    let bw = f.press(&Btn::new("Find duplicates").primary().enabled(idle), x, y, act(|s| s.find_duplicates()));
    let recycle = Btn::new("Recycle extra copies").enabled(idle && !st.duplicates.is_empty());
    let (rx, ry) = if bw + 8.0 + recycle.width() > w { (x, y + 44.0) } else { (x + bw + 8.0, y) };
    f.press(&recycle, rx, ry, act(|s| s.recycle_duplicates()));
    y = ry + 48.0;
    // the groups, each in rows of cards
    let (n, cw) = super::grid::columns(w, 150.0);
    let row = (cw * 0.625).round() + 46.0;
    let groups = std::mem::take(&mut st.duplicates);
    for group in &groups {
        let h = group.len().div_ceil(n) as f32 * (row + 10.0) + 10.0;
        if f.visible(r(x, y, w, h)) {
            f.s.fill(r(x, y, w, 1.0), 0.0, t.line);
            for (i, p) in group.iter().enumerate() {
                let area = r(x + (i % n) as f32 * (cw + 14.0), y + 10.0 + (i / n) as f32 * (row + 10.0), cw, row);
                if !f.visible(area) {
                    continue;
                }
                f.boxed(area, 10.0);
                let pic = r(area.x + 1.0, area.y + 1.0, area.w - 2.0, area.h - 46.0);
                f.card_picture(st, p, pic, 9.0);
                let (label, fill) = if i == 0 { ("keep", t.good) } else { ("extra", 0xA60F_1115) };
                let tag = r(pic.right() - 52.0, pic.y + 8.0, 44.0, 18.0);
                f.s.fill(tag, 9.0, fill);
                f.center(label, tag, bold(11.0), 0xFFFF_FFFF);
                f.text(base_name(p), r(area.x + 9.0, pic.bottom() + 5.0, area.w - 18.0, 18.0), bold(12.5), t.text);
                let parts: Vec<&str> = p.split('\\').collect();
                let place = parts[parts.len().saturating_sub(3)..parts.len().saturating_sub(1)].join(" › ");
                f.text(&place, r(area.x + 9.0, pic.bottom() + 23.0, area.w - 18.0, 17.0), text(11.5), t.text3);
                let target = p.clone();
                let hit = f.hit(format!("duplicate {p}"), area);
                hit.tip(p.clone());
                hit.on.double = Some(act(move |s| s.call("open", json!([target.clone()]), |_, _| {})));
            }
        }
        y += h;
    }
    st.duplicates = groups;
    y
}

fn space(f: &mut Frame, st: &mut State, x: f32, y: f32, w: f32) -> f32 {
    let t = f.t;
    let mut y = f.card_title("\u{F012}", "Save space", "", x, y, w);
    let webp = st.webp;
    let formats: Vec<_> = [("AVIF · much smaller", false), ("WebP · identical", true)]
        .into_iter()
        .map(|(label, v)| (label.to_string(), webp == v, act(move |s| {
            s.webp = v;
            s.estimate = None;
            s.refresh_estimate();
        })))
        .collect();
    f.seg(x, y, &formats, None);
    y += 48.0;
    let format = FORMATS[usize::from(webp)];
    y += f.paragraph(format.3, x, y, w, text(13.0), t.text3) + 12.0;
    let estimate = st.estimate.clone().filter(|e| e.0 == webp).map(|e| e.1);
    let (files, size) = estimate.as_ref().map_or((0, 0.0), |e| (e.n("count") as usize, e.n("size")));
    match &estimate {
        None => y += f.paragraph("Checking…", x, y, w, text(13.5), t.text2),
        Some(_) if files == 0 => y += f.paragraph(&format!("No {} files to convert.", format.1), x, y, w, text(13.5), t.text2),
        Some(_) => {
            y += f.paragraph(&format!("{} {} files · {} MB", count(files), format.1, megabytes(size)), x, y, w, bold(13.5), t.text2) + 10.0;
            f.s.fill(r(x, y, w, 10.0), 5.0, t.panel2);
            f.s.fill(r(x, y, w * format.2 as f32, 10.0), 5.0, t.accent);
            y += 16.0;
            let after = format!("Estimated after converting: about {} MB (saves ~{} MB)", megabytes(size * format.2), megabytes(size * (1.0 - format.2)));
            y += f.paragraph(&after, x, y, w, text(12.0), t.text3);
        }
    }
    y += 12.0;
    f.press(&Btn::new(format!("Convert to {}…", format.0)).icon("\u{F012}").primary().enabled(!st.busy() && files > 0), x, y, act(move |s| s.convert(files, size)));
    y += 36.0;
    if let Some(e) = estimate.filter(|e| e.n("backup_count") > 0.0) {
        let (n, bytes) = (e.n("backup_count") as usize, e.n("backup_size"));
        y += 14.0;
        y += f.paragraph(&format!("Backup of originals: {} files · {} MB", count(n), megabytes(bytes)), x, y, w, text(13.0), t.text2) + 8.0;
        let bw = f.press(&Btn::new("Open backup folder").icon("\u{E8A7}"), x, y, act(|s| s.call("open_originals", json!([]), |_, _| {})));
        let delete = Btn::new("Delete backup…").icon("\u{E74D}").danger();
        let (dx, dy) = if bw + 8.0 + delete.width() > w { (x, y + 44.0) } else { (x + bw + 8.0, y) };
        f.press(&delete, dx, dy, act(move |s| {
            s.confirm("Delete backup of originals", &format!("Permanently delete {n} original files ({} MB)? This can't be undone - only do it once you're happy with the converted screenshots.", megabytes(bytes)), "Delete permanently", true, |s| {
                s.ask("empty_originals", json!([]), |s, r| {
                    s.toast(&format!("Deleted {} backed-up originals", r.n("removed")), &format!("{} MB freed", megabytes(r.n("size"))));
                    s.refresh_estimate();
                });
            });
        }));
        y = dy + 36.0;
    }
    y
}

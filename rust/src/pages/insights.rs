//! Insights: counts by category and month, and what League and YouTube Studio screenshots say,
//! as charts.

use super::grid::act;
use crate::gfx::{R, bold, display, r, text};
use crate::state::{Json, State, View, count};
use crate::ui::{Btn, Control, Frame, width};
use chrono::{Datelike, NaiveDate, NaiveDateTime};
use serde_json::{Value, json};

const TABS: [&str; 3] = ["Overview", "League", "YouTube"];
const TIERS: [&str; 8] = ["Iron", "Bronze", "Silver", "Gold", "Plat", "Emerald", "Diamond", "Master"];
const METRICS: [(&str, &str); 4] = [("views", "Views"), ("watch", "Watch time (hours)"), ("subs", "Subscribers gained"), ("impr", "Impressions")];

// ---------- numbers ----------

/// 1234 → "1.2K".
pub fn short(v: f64) -> String {
    let trim = |s: String| s.trim_end_matches(".0").to_string();
    if v.abs() >= 1e6 {
        trim(format!("{:.1}", v / 1e6)) + "M"
    } else if v.abs() >= 1e4 {
        format!("{}K", (v / 1e3).round())
    } else if v.abs() >= 1e3 {
        trim(format!("{:.1}", v / 1e3)) + "K"
    } else {
        format!("{}", (v * 10.0).round() / 10.0)
    }
}

/// The next round number at or above `v`.
pub fn nice_max(v: f64) -> f64 {
    if v <= 5.0 {
        return 5.0;
    }
    let m = 10f64.powf(v.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|k| k * m).find(|x| v <= *x).unwrap_or(v)
}

/// Where the grid lines go (0..1), landing on round numbers.
pub fn tick_places(span: f64) -> Vec<f64> {
    let nice = |x: f64| {
        let k = x / 10f64.powf(x.log10().floor());
        [1.0, 2.0, 2.5, 5.0].iter().any(|n| (k - n).abs() < 1e-6)
    };
    let n = [5, 4, 6, 3].into_iter().find(|&n| span > 0.0 && nice(span / n as f64)).unwrap_or(4);
    (0..=n).map(|i| i as f64 / n as f64).collect()
}

fn when(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").ok().or_else(|| NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()?.and_hms_opt(12, 0, 0))
}

fn short_date(s: &str) -> String {
    when(s).map_or_else(|| s.to_string(), |d| d.format("%-d %b %Y").to_string())
}

// ---------- charts ----------

const CHART_H: f32 = 230.0;

struct Point {
    date: String,
    y: f64,
    tip: String,
}

/// One series over time, thin line and dots, each with a tip.
fn line_chart(f: &mut Frame, name: &str, points: &[Point], range: Option<(f64, f64)>, ticks: Option<Vec<(f64, String)>>, x: f32, y: f32, w: f32) -> f32 {
    let t = f.t;
    if points.is_empty() || !f.visible(r(x, y, w, CHART_H)) {
        return y + CHART_H;
    }
    let (left, right, top, bottom) = (64.0, 14.0, 12.0, 26.0);
    let times: Vec<f64> = points.iter().map(|p| when(&p.date).map_or(0.0, |d| d.and_utc().timestamp() as f64)).collect();
    let t0 = times.iter().cloned().fold(f64::MAX, f64::min);
    let mut t1 = times.iter().cloned().fold(f64::MIN, f64::max);
    if t1 <= t0 {
        t1 = t0 + 86_400.0;
    }
    let (low, high) = range.unwrap_or_else(|| {
        let low = points.iter().map(|p| p.y).fold(0.0, f64::min);
        let high = points.iter().map(|p| p.y).fold(0.0, f64::max);
        (low, nice_max(if high == 0.0 { 1.0 } else { high }))
    });
    let span = if high > low { high - low } else { 1.0 };
    let px = |time: f64| x + left + (w - left - right) * ((time - t0) / (t1 - t0)) as f32;
    let py = |v: f64| y + top + (CHART_H - top - bottom) * (1.0 - ((v - low) / span) as f32);
    let ticks = ticks.unwrap_or_else(|| tick_places(span).into_iter().map(|k| (low + span * k, short(low + span * k))).collect());
    for (v, label) in ticks {
        let gy = py(v).round() + 0.5;
        f.s.line((x + left, gy), (x + w - right, gy), t.line, 1.0);
        f.right(&label, r(x, gy - 9.0, left - 6.0, 18.0), text(11.0), t.text3);
    }
    let long = t1 - t0 > 300.0 * 86_400.0;
    for (i, time) in [t0, (t0 + t1) / 2.0, t1].into_iter().enumerate() {
        let label = chrono::DateTime::from_timestamp(time as i64, 0).map_or_else(String::new, |d| d.format(if long { "%-d %b %y" } else { "%-d %b" }).to_string());
        let lw = width(&label, text(11.0));
        let lx = px(time) - lw * i as f32 / 2.0;
        f.text(&label, r(lx, y + CHART_H - 18.0, lw, 16.0), text(11.0), t.text3);
    }
    f.s.line((x + left, py(low)), (x + w - right, py(low)), t.line2, 1.0);
    for i in 1..points.len() {
        f.s.line((px(times[i - 1]), py(points[i - 1].y)), (px(times[i]), py(points[i].y)), t.s1, 2.0);
    }
    for (i, p) in points.iter().enumerate() {
        let (cx, cy) = (px(times[i]), py(p.y));
        let spot = r(cx - 9.0, cy - 9.0, 18.0, 18.0);
        let radius = if f.hover(spot) { 6.0 } else { 4.0 };
        f.s.circle(cx, cy, radius + 2.0, t.panel);
        f.s.circle(cx, cy, radius, t.s1);
        f.hit(format!("{name} point {i}"), spot).tip(p.tip.clone());
    }
    y + CHART_H
}

/// Columns side by side per group, rounded at the top.
fn column_chart(f: &mut Frame, groups: &[(String, [u32; 2])], names: [&str; 2], x: f32, y: f32, w: f32) -> f32 {
    let t = f.t;
    if !f.visible(r(x, y, w, CHART_H)) {
        return y + CHART_H;
    }
    let (left, right, top, bottom) = (44.0, 10.0, 12.0, 26.0);
    let high = nice_max(groups.iter().flat_map(|g| g.1).max().unwrap_or(1).max(1) as f64);
    let gw = (w - left - right) / groups.len().max(1) as f32;
    let bw = ((gw * 0.72 - 2.0) / 2.0).min(22.0).max(1.0);
    let base = y + CHART_H - bottom;
    let py = |v: f64| y + top + (CHART_H - top - bottom) * (1.0 - (v / high) as f32);
    for k in tick_places(high) {
        let gy = py(high * k).round() + 0.5;
        f.s.line((x + left, gy), (x + w - right, gy), t.line, 1.0);
        f.right(&short(high * k), r(x, gy - 9.0, left - 6.0, 18.0), text(11.0), t.text3);
    }
    let every = groups.len().div_ceil(14).max(1);
    for (gi, (label, values)) in groups.iter().enumerate() {
        let gx = x + left + gi as f32 * gw + (gw - (bw * 2.0 + 2.0)) / 2.0;
        for (si, &v) in values.iter().enumerate() {
            let cx = gx + si as f32 * (bw + 2.0);
            let cy = py(v as f64);
            let h = base - cy;
            if h > 0.0 {
                let colour = if si == 0 { t.s1 } else { t.s2 };
                let radius = (bw / 2.0).min(4.0).min(h);
                f.s.fill(r(cx, cy, bw, h), radius, colour);
                f.s.fill(r(cx, base - radius.min(h), bw, radius.min(h)), 0.0, colour);
            }
            f.hit(format!("column {gi} {si}"), r(cx - 1.0, y + top, bw + 2.0, CHART_H - top - bottom)).tip(format!("{label} · {}: {v}", names[si]));
        }
        if gi % every == 0 {
            f.center(label, r(gx + bw + 1.0 - 30.0, base + 6.0, 60.0, 16.0), text(11.0), t.text3);
        }
    }
    f.s.line((x + left, base), (x + w - right, base), t.line2, 1.0);
    y + CHART_H
}

// ---------- the page ----------

impl State {
    pub fn open_insights(&mut self) {
        match self.insights_tab {
            1 => {
                self.league = None;
                self.ask("league", json!([]), |s, v| s.league = Some(v));
            }
            2 => {
                self.youtube = None;
                self.ask("youtube", json!([]), |s, v| s.youtube = Some(v));
            }
            _ => {
                if !self.busy() {
                    self.job("insights", json!({}), "Counting…", |s, r| s.insights = Some(r));
                }
            }
        }
    }
}

pub fn paint(st: &mut State, f: &mut Frame, view: R) {
    let name = format!("insights {}", st.insights_tab);
    let top = f.scroll_begin(st, &name, view);
    let w = (view.w - 44.0).min(1500.0);
    let x = view.x + (view.w - w) / 2.0;
    let mut y = top + 20.0;
    let tabs: Vec<_> = TABS.iter().enumerate().map(|(i, t)| (t.to_string(), st.insights_tab == i, act(move |s| {
        s.insights_tab = i;
        s.go(View::Insights);
    }))).collect();
    let report = Control::Button(Btn::new("Full report").icon("\u{E9F9}").enabled(!st.busy()), act(|s| s.job("report", json!({}), "Building report…", |s, _| s.toast("Report opened in your browser", ""))));
    y += f.header(st, x, y, w, "Insights", "What your screenshots are about, and what they say.", vec![Control::Seg(tabs), report]);
    y = match st.insights_tab {
        1 => league(st, f, x, y, w),
        2 => youtube(st, f, x, y, w),
        _ => overview(st, f, x, y, w),
    };
    f.scroll_end(st, &name, view, y + 60.0);
}

/// A row of big numbers; (value, label).
fn tiles(f: &mut Frame, tiles: &[(String, String)], x: f32, mut y: f32, w: f32) -> f32 {
    let t = f.t;
    let cols = (((w + 14.0) / 184.0).floor() as usize).clamp(1, tiles.len().max(1));
    let cw = (w - 14.0 * (cols - 1) as f32) / cols as f32;
    for (i, (value, label)) in tiles.iter().enumerate() {
        if i % cols == 0 && i > 0 {
            y += 104.0;
        }
        let area = r(x + (i % cols) as f32 * (cw + 14.0), y, cw, 90.0);
        f.boxed(area, 14.0);
        let size = if width(value, display(28.0)) > cw - 30.0 { 19.0 } else { 28.0 };
        f.text(value, r(area.x + 16.0, area.y + 12.0, cw - 28.0, 40.0), display(size), t.text);
        f.text(label, r(area.x + 16.0, area.y + 56.0, cw - 28.0, 20.0), text(13.0), t.text3);
    }
    y + 106.0
}

fn overview(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let Some(r_) = st.insights.clone() else { return f.empty(x, y, w, "", "", "Counting…") };
    let pairs = |key: &str| -> Vec<(String, u64)> { r_.list(key).iter().map(|p| (p[0].as_str().unwrap_or("").to_string(), p[1].as_u64().unwrap_or(0))).collect() };
    let (cats, months) = (pairs("cats"), pairs("months"));
    let busiest = months.iter().fold(("-".to_string(), 0), |a, b| if b.1 > a.1 { b.clone() } else { a });
    let mut y = tiles(f, &[
        (count(r_.n("total") as usize), "screenshots".into()),
        (cats.len().to_string(), "categories".into()),
        (format!("{:.0} MB", r_.n("size") / 1e6), "on disk".into()),
        (busiest.0.clone(), format!("busiest month ({})", busiest.1)),
    ], x, y, w);
    let two = w > 760.0;
    let cw = if two { (w - 16.0) / 2.0 } else { w };
    let most = cats.iter().map(|c| c.1).max().unwrap_or(1).max(1) as f32;
    let h = f.card(st, "by category", x, y, cw, |f, st, x, mut y, w| {
        let t = f.t;
        f.text("By category", r(x, y, w, 22.0), bold(15.0), t.text);
        y += 34.0;
        let name_w = (w * 0.38).min(220.0);
        for (c, n) in &cats {
            f.text(c, r(x, y, name_w, 18.0), text(13.0), t.text);
            let track = r(x + name_w + 10.0, y + 4.0, w - name_w - 70.0, 10.0);
            f.s.fill(track, 5.0, t.panel2);
            f.s.fill(r(track.x, track.y, track.w * *n as f32 / most, 10.0), 5.0, st.color(c));
            f.right(&count(*n as usize), r(x, y, w, 18.0), text(13.0), t.text2);
            f.hit(format!("bar {c}"), r(x, y, w, 18.0)).tip(format!("{c}: {n}"));
            y += 25.0;
        }
        y
    });
    let (mx, my) = if two { (x + cw + 16.0, y) } else { (x, y + h + 16.0) };
    let mh = f.card(st, "per month", mx, my, cw, |f, _, x, mut y, w| {
        let t = f.t;
        f.text("Per month", r(x, y, w, 22.0), bold(15.0), t.text);
        y += 34.0;
        let most = months.iter().map(|m| m.1).max().unwrap_or(1).max(1) as f32;
        let step = w / months.len().max(1) as f32;
        let every = (44.0 / step).ceil().max(1.0) as usize;
        for (i, (m, n)) in months.iter().enumerate() {
            let cx = x + i as f32 * step;
            let h = 140.0 * *n as f32 / most;
            let bw = (step - 8.0).clamp(2.0, 46.0);
            let bar = r(cx + (step - bw) / 2.0, y + 140.0 - h, bw, h);
            f.s.fill(bar, 4.0, if f.hover(r(cx, y, step, 140.0)) { t.accent2 } else { t.accent });
            if i % every == 0 {
                f.center(m.get(2..).unwrap_or(m), r(cx + step / 2.0 - 24.0, y + 146.0, 48.0, 16.0), text(11.0), t.text3);
            }
            f.hit(format!("month bar {m}"), r(cx, y, step, 140.0)).tip(format!("{m}: {n}"));
        }
        y + 166.0
    });
    y = if two { y + h.max(mh) } else { my + mh };
    y
}

/// A table with an Open button on each row. Returns the y below it.
fn table(st: &mut State, f: &mut Frame, name: &str, title: &str, head: &[&str], rows: &[(Vec<String>, String)], x: f32, y: f32, w: f32) -> f32 {
    y + f.card(st, name, x, y, w, |f, _, x, mut y, w| {
        let t = f.t;
        f.text(title, r(x, y, w, 22.0), bold(15.0), t.text);
        y += 30.0;
        let cw = (w - 52.0) / head.len() as f32;
        for (i, h) in head.iter().enumerate() {
            f.text(h, r(x + i as f32 * cw + 8.0, y, cw - 10.0, 26.0), bold(13.0), t.text3);
        }
        y += 28.0;
        for (cells, path) in rows {
            f.s.fill(r(x, y, w, 1.0), 0.0, t.line);
            if f.visible(r(x, y, w, 38.0)) {
                if f.hover(r(x, y, w, 38.0)) {
                    f.s.fill(r(x, y, w, 38.0), 0.0, t.panel2);
                }
                for (i, c) in cells.iter().enumerate() {
                    f.text(c, r(x + i as f32 * cw + 8.0, y, cw - 10.0, 38.0), text(13.0), t.text);
                }
                let path = path.clone();
                f.press(&Btn::new("").icon("\u{E8A7}").mini(), x + w - 40.0, y + 4.0, act(move |s| s.call("open", json!([path.clone()]), |_, _| {})));
            }
            y += 39.0;
        }
        y
    }) + 16.0
}

fn chart_card(st: &mut State, f: &mut Frame, name: &str, title: &str, note: &str, x: f32, y: f32, w: f32, chart: impl FnOnce(&mut Frame, f32, f32, f32) -> f32) -> f32 {
    y + f.card(st, name, x, y, w, |f, _, x, mut y, w| {
        let t = f.t;
        f.text(title, r(x, y, w, 22.0), bold(15.0), t.text);
        y += 28.0;
        if !note.is_empty() {
            y += f.paragraph(note, x, y, w, text(13.0), t.text3) + 8.0;
        }
        chart(f, x, y, w)
    }) + 16.0
}

fn league(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let Some(r_) = st.league.clone() else { return f.empty(x, y, w, "", "", "Reading League screenshots…") };
    let (games, ranks) = (r_.list("games"), r_.list("ranks"));
    if games.is_empty() && ranks.is_empty() {
        let message = format!("This reads end-of-game and profile screenshots in your League categories ({} checked). Screenshots of a single game result (Victory/Defeat with a KDA) and rank (like “Diamond II 45 LP”) show up here.", r_.n("screens"));
        return f.empty(x, y, w, "\u{E9D2}", "No League numbers found yet", &message);
    }
    let kda = |g: &Value| -> Option<(f64, f64, f64)> { Some((g["kda"][0].as_f64()?, g["kda"][1].as_f64()?, g["kda"][2].as_f64()?)) };
    let ratio = |k: (f64, f64, f64)| (k.0 + k.2) / k.1.max(1.0);
    let ratios: Vec<f64> = games.iter().filter_map(|g| kda(g).map(ratio)).collect();
    let won = |g: &Value| g.s("r") == "W";
    let n = games.len();
    let wins = r_.n("wins");
    let last = ranks.last();
    let mut y = tiles(f, &[
        (n.to_string(), "games found".into()),
        (format!("{wins}–{}", r_.n("losses")), format!("wins–losses ({}%)", if n > 0 { (100.0 * wins / n as f64).round() } else { 0.0 })),
        (if ratios.is_empty() { "–".into() } else { format!("{:.2}", ratios.iter().sum::<f64>() / ratios.len() as f64) }, "average KDA".into()),
        (last.map_or("–".into(), |l| l.s("label").to_string()), last.map_or("latest rank seen".into(), |l| format!("latest rank seen · {}", short_date(l.s("d"))))),
    ], x, y, w);
    if !ranks.is_empty() {
        let scores: Vec<f64> = ranks.iter().map(|v| v.n("score")).collect();
        let low = ((scores.iter().cloned().fold(f64::MAX, f64::min) / 400.0).floor() * 400.0).max(0.0);
        let high = ((scores.iter().cloned().fold(f64::MIN, f64::max) + 1.0) / 400.0).ceil() * 400.0;
        let ticks: Vec<(f64, String)> = (0..)
            .map(|i| low + i as f64 * 400.0)
            .take_while(|v| *v <= high)
            .map(|v| (v, if v < 2800.0 { TIERS[(v / 400.0) as usize].to_string() } else if v == 2800.0 { "Master".into() } else { format!("Master +{}", v - 2800.0) }))
            .collect();
        let points: Vec<Point> = ranks.iter().map(|v| Point { date: v.s("d").into(), y: v.n("score"), tip: format!("{}\n{}", v.s("label"), short_date(v.s("d"))) }).collect();
        y = chart_card(st, f, "rank", "Rank over time", "Each dot is a screenshot that showed your rank and LP.", x, y, w, |f, x, y, w| line_chart(f, "rank", &points, Some((low, high)), Some(ticks), x, y, w));
    }
    // wins and losses per week (weeks start on Monday)
    let mut weeks: std::collections::BTreeMap<NaiveDate, [u32; 2]> = Default::default();
    for g in games {
        if let Some(d) = when(g.s("d")) {
            let monday = d.date() - chrono::Duration::days(d.weekday().num_days_from_monday() as i64);
            weeks.entry(monday).or_default()[usize::from(!won(g))] += 1;
        }
    }
    if !weeks.is_empty() {
        let skip = weeks.len().saturating_sub(20);
        let groups: Vec<(String, [u32; 2])> = weeks.iter().skip(skip).map(|(d, v)| (d.format("%-d %b").to_string(), *v)).collect();
        y = chart_card(st, f, "weeks", "Wins and losses per week", "From screenshots of single game results.", x, y, w, |f, x, mut y, w| {
            let t = f.t;
            let mut lx = x;
            for (name, c) in [("Wins", t.s1), ("Losses", t.s2)] {
                f.s.fill(r(lx, y + 5.0, 10.0, 10.0), 3.0, c);
                f.text(name, r(lx + 16.0, y, 60.0, 20.0), text(12.5), t.text2);
                lx += 80.0;
            }
            y += 26.0;
            column_chart(f, &groups, ["Wins", "Losses"], x, y, w)
        });
    }
    if ratios.len() > 1 {
        let points: Vec<Point> = games
            .iter()
            .filter_map(|g| {
                let k = kda(g)?;
                Some(Point { date: g.s("d").into(), y: (ratio(k) * 100.0).round() / 100.0, tip: format!("{} {}/{}/{}\n{}", if won(g) { "Victory" } else { "Defeat" }, k.0, k.1, k.2, short_date(g.s("d"))) })
            })
            .collect();
        y = chart_card(st, f, "kda", "KDA per game", "(Kills + assists) ÷ deaths.", x, y, w, |f, x, y, w| line_chart(f, "kda", &points, None, None, x, y, w));
    }
    let rows: Vec<(Vec<String>, String)> = games
        .iter()
        .rev()
        .take(40)
        .map(|g| {
            let lp = g["lp"].as_f64().map_or("–".into(), |v| format!("{}{v}", if v > 0.0 { "+" } else { "" }));
            let score = kda(g).map_or("–".into(), |k| format!("{} / {} / {}", k.0, k.1, k.2));
            (vec![short_date(g.s("d")), if won(g) { "Victory" } else { "Defeat" }.into(), score, lp], g.s("p").to_string())
        })
        .collect();
    table(st, f, "recent games", "Recent games", &["Date", "Result", "KDA", "LP"], &rows, x, y, w)
}

fn youtube(st: &mut State, f: &mut Frame, x: f32, y: f32, w: f32) -> f32 {
    let t = f.t;
    let Some(r_) = st.youtube.clone() else { return f.empty(x, y, w, "", "", "Reading YouTube Studio screenshots…") };
    let points = r_.list("points");
    if points.is_empty() {
        let message = format!("Screenshots of YouTube Studio analytics (views, watch time, subscribers, impressions) show up here. {} checked.", r_.n("screens"));
        return f.empty(x, y, w, "\u{E9D2}", "No YouTube Studio numbers found yet", &message);
    }
    let latest: Vec<(String, String)> = METRICS.iter().map(|(k, l)| (points.iter().rev().find_map(|p| p[*k].as_f64()).map_or("–".into(), short), format!("{l} (latest)"))).collect();
    let mut y = tiles(f, &latest, x, y, w);
    y += f.paragraph("Each dot is a Studio screenshot. Studio usually shows totals for a period (like the last 28 days), so these are snapshots, not daily numbers.", x, y - 4.0, w, text(13.0), t.text3) + 10.0;
    for (key, label) in METRICS {
        let series: Vec<Point> = points
            .iter()
            .filter_map(|p| Some(Point { date: p.s("d").into(), y: p[key].as_f64()?, tip: format!("{} {}\n{}", short(p[key].as_f64()?), label.to_lowercase(), short_date(p.s("d"))) }))
            .collect();
        if !series.is_empty() {
            y = chart_card(st, f, key, label, "", x, y, w, |f, x, y, w| line_chart(f, key, &series, None, None, x, y, w));
        }
    }
    let rows: Vec<(Vec<String>, String)> = points
        .iter()
        .rev()
        .take(60)
        .map(|p| {
            let mut cells = vec![short_date(p.s("d"))];
            cells.extend(METRICS.iter().map(|(k, _)| p[*k].as_f64().map_or("–".into(), short)));
            (cells, p.s("p").to_string())
        })
        .collect();
    table(st, f, "snapshots", "All snapshots", &["Date", "Views", "Watch (h)", "Subs", "Impressions"], &rows, x, y, w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_numbers_on_the_charts() {
        assert_eq!((short(950.0), short(1000.0), short(12_340.0), short(2_500_000.0)), ("950".into(), "1K".into(), "12K".into(), "2.5M".into()));
        assert_eq!((nice_max(3.0), nice_max(7.0), nice_max(230.0)), (5.0, 10.0, 250.0));
        assert_eq!(tick_places(5.0).len(), 6);
        assert_eq!(tick_places(20.0).len(), 5);
    }
}

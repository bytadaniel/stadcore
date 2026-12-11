//! Адаптер визуализатора для мира `datsescape` (`FE-013`).
//!
//! Поддерживает:
//! - Чтение логов бота из `logs/` и живой HTTP `/api/arena`
//! - Трёхслойный туман войны, безопасные тропы (`verified_safe`), рельсы шаров (`ball_lanes`)
//! - Открытые стационарные ловушки (`PIT` / `TP`) с 6-ходовым кулдауном
//! - Плавную 60 FPS интерполяцию по шагам `bot_paths`
//! - Хвосты пройденного пути (`trails`), будущие пути (`bot_paths`), крестики погибших мышей с причиной смерти
//! - Боковую панель телеметрии с ролями отряда, поколениями, HP-событиями и трекингом камеры

use super::{HttpPollMethod, HttpPollSpec, WorldAdapter};
use crate::renderer::Camera2D;
use crate::source::SnapshotEnvelope;
use eframe::egui::{self, Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, Vec2};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::time::Instant;

const PALETTE: [Color32; 10] = [
    Color32::from_rgb(74, 222, 128),
    Color32::from_rgb(56, 189, 248),
    Color32::from_rgb(251, 146, 60),
    Color32::from_rgb(250, 204, 21),
    Color32::from_rgb(167, 139, 250),
    Color32::from_rgb(45, 212, 191),
    Color32::from_rgb(244, 114, 182),
    Color32::from_rgb(163, 230, 53),
    Color32::from_rgb(129, 140, 248),
    Color32::from_rgb(52, 211, 153),
];

#[derive(Debug, Clone)]
struct DamageEvent {
    turn: u64,
    delta: i64,
    reason: String,
}

#[derive(Debug, Clone)]
struct DeadMouseInfo {
    id: String,
    position: [i32; 2],
    death_turn: u64,
    last_hp: i64,
    death_reason: String,
}

struct DatsEscapeVizState {
    seed: String,
    last_len: usize,
    last_cursor: usize,
    last_tick: u64,

    explored_cells: HashSet<[i32; 2]>,
    explored_walls: HashSet<[i32; 2]>,
    verified_safe: HashSet<[i32; 2]>,
    ball_lanes: HashSet<[i32; 2]>,
    known_static_traps: HashMap<[i32; 2], (String, u64)>,

    trails: HashMap<String, Vec<[i32; 2]>>,
    dead_mice: Vec<DeadMouseInfo>,
    hp_events: HashMap<String, Vec<DamageEvent>>,
    expedition_total: usize,

    prev_positions: HashMap<String, [i32; 2]>,
    prev_paths: HashMap<String, Vec<[i32; 2]>>,
    anim_start: Instant,

    mouse_colors: HashMap<String, usize>,
    follow_mouse_id: Option<String>,
    pending_camera: Option<Vec2>,

    show_trails: bool,
    show_paths: bool,
    show_balls: bool,
    show_safe: bool,
    show_legend: bool,
}

impl Default for DatsEscapeVizState {
    fn default() -> Self {
        Self {
            seed: String::new(),
            last_len: 0,
            last_cursor: usize::MAX,
            last_tick: u64::MAX,
            explored_cells: HashSet::new(),
            explored_walls: HashSet::new(),
            verified_safe: HashSet::new(),
            ball_lanes: HashSet::new(),
            known_static_traps: HashMap::new(),
            trails: HashMap::new(),
            dead_mice: Vec::new(),
            hp_events: HashMap::new(),
            expedition_total: 0,
            prev_positions: HashMap::new(),
            prev_paths: HashMap::new(),
            anim_start: Instant::now(),
            mouse_colors: HashMap::new(),
            follow_mouse_id: None,
            pending_camera: None,
            show_trails: true,
            show_paths: true,
            show_balls: true,
            show_safe: true,
            show_legend: true,
        }
    }
}

impl DatsEscapeVizState {
    fn color_for(&mut self, id: &str) -> Color32 {
        let next_idx = self.mouse_colors.len();
        let idx = *self
            .mouse_colors
            .entry(id.to_string())
            .or_insert(next_idx % PALETTE.len());
        PALETTE[idx % PALETTE.len()]
    }

    fn rebuild_to_cursor(&mut self, frames: &VecDeque<SnapshotEnvelope>, cursor: usize) {
        self.explored_cells.clear();
        self.explored_walls.clear();
        self.verified_safe.clear();
        self.ball_lanes.clear();
        self.known_static_traps.clear();
        self.trails.clear();
        self.dead_mice.clear();
        self.hp_events.clear();
        self.prev_positions.clear();
        self.prev_paths.clear();

        if frames.is_empty() {
            return;
        }
        let end = cursor.min(frames.len() - 1);

        let mut exp_start = end;
        for k in (1..=end).rev() {
            let cur_m = extract_mice_map(&frames[k].world_state);
            let prev_m = extract_mice_map(&frames[k - 1].world_state);
            if cur_m.is_empty() || (prev_m.is_empty() && !cur_m.is_empty()) {
                exp_start = k;
                break;
            }
            let mut min_jump: Option<i32> = None;
            for (mid, (p, _)) in &cur_m {
                if let Some((pp, _)) = prev_m.get(mid) {
                    let d = (p[0] - pp[0]).abs() + (p[1] - pp[1]).abs();
                    min_jump = Some(min_jump.map_or(d, |m| m.min(d)));
                }
            }
            if let Some(j) = min_jump
                && j > 30
            {
                exp_start = k;
                break;
            }
            exp_start = k - 1;
        }

        for frame in frames.iter().take(end + 1) {
            let ws = &frame.world_state;
            let turn = ws
                .get("turnNo")
                .and_then(Value::as_u64)
                .unwrap_or(frame.tick);
            if let Some(cells) = ws.get("cells").and_then(Value::as_array) {
                for c in cells {
                    if let Some(pt) = parse_i32_xy(c) {
                        self.explored_cells.insert(pt);
                    }
                }
            }
            if let Some(walls) = ws.get("walls").and_then(Value::as_array) {
                for w in walls {
                    if let Some(pt) = parse_i32_xy(w) {
                        self.explored_walls.insert(pt);
                    }
                }
            }
            if let Some(mice) = ws.get("mice").and_then(Value::as_array) {
                for m in mice {
                    if let Some(pt) = m.get("position").and_then(parse_i32_xy) {
                        self.verified_safe.insert(pt);
                    }
                }
            }
            if let Some(moves) = ws.get("moves").and_then(Value::as_array) {
                for mv in moves {
                    let rs = mv.get("reason").and_then(Value::as_str).unwrap_or("");
                    if (rs == "trap" || rs == "teleport")
                        && let Some(pt) = mv.get("position").and_then(parse_i32_xy)
                    {
                        self.known_static_traps.insert(pt, (rs.to_string(), turn));
                        self.verified_safe.remove(&pt);
                    }
                }
            }
            if let Some(evs) = ws.get("trapEvents").and_then(Value::as_array) {
                for ev in evs {
                    let tt = ev
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("trap")
                        .to_lowercase();
                    if tt != "ball"
                        && let Some(pt) = ev.get("position").and_then(parse_i32_xy)
                    {
                        self.known_static_traps.insert(pt, (tt, turn));
                        self.verified_safe.remove(&pt);
                    }
                }
            }
            if let Some(traps) = ws.get("traps").and_then(Value::as_array) {
                for tr in traps {
                    let pt_opt = tr
                        .get("position")
                        .or_else(|| tr.get("pos"))
                        .and_then(parse_i32_xy)
                        .or_else(|| parse_i32_xy(tr));
                    if let Some(bpt) = pt_opt {
                        self.ball_lanes.insert(bpt);
                        if let Some(dv) = tr
                            .get("facing")
                            .and_then(Value::as_str)
                            .and_then(facing_delta)
                        {
                            for sgn in [1_i32, -1] {
                                for step in 1..18 {
                                    let c =
                                        [bpt[0] + dv[0] * sgn * step, bpt[1] + dv[1] * sgn * step];
                                    if self.explored_walls.contains(&c) {
                                        break;
                                    }
                                    self.ball_lanes.insert(c);
                                }
                            }
                        }
                    }
                }
            }
        }

        // Хвосты для живых мышей на кадре end
        let cur_mice = extract_mice_map(&frames[end].world_state);
        let start_trail = exp_start.max(end.saturating_sub(29));
        for (mid, (cur_p, _)) in &cur_mice {
            let mut pts = Vec::new();
            let mut prev_p = *cur_p;
            for k in (start_trail..=end).rev() {
                let m = extract_mice_map(&frames[k].world_state);
                if let Some((p, _)) = m.get(mid) {
                    if (p[0] - prev_p[0]).abs() + (p[1] - prev_p[1]).abs() > 20 {
                        break;
                    }
                    pts.push(*p);
                    prev_p = *p;
                } else {
                    break;
                }
            }
            pts.reverse();
            self.trails.insert(mid.clone(), pts);
        }

        // Причины потерь HP и погибшие мыши текущего похода
        let mut seen_in_exp: HashMap<String, ([i32; 2], u64, i64)> = HashMap::new();
        let mut death_reasons: HashMap<String, String> = HashMap::new();

        for k in exp_start..=end {
            let ws = &frames[k].world_state;
            let t = ws
                .get("turnNo")
                .and_then(Value::as_u64)
                .unwrap_or(frames[k].tick);
            let m_map = extract_mice_map(ws);
            let prev_ws = if k > exp_start {
                Some(&frames[k - 1].world_state)
            } else {
                None
            };
            let prev_map = prev_ws.map(extract_mice_map).unwrap_or_default();

            for (mid, (p, hp)) in &m_map {
                seen_in_exp.insert(mid.clone(), (*p, t, *hp));
                if let Some((_, php)) = prev_map.get(mid)
                    && *hp < *php
                {
                    let reason = classify_damage_reason(mid, Some(*p), ws, prev_ws);
                    let list = self.hp_events.entry(mid.clone()).or_default();
                    list.push(DamageEvent {
                        turn: t,
                        delta: *hp - *php,
                        reason,
                    });
                    if list.len() > 4 {
                        list.remove(0);
                    }
                }
            }
            for (mid, (pp, _)) in &prev_map {
                if !m_map.contains_key(mid) {
                    death_reasons.insert(
                        mid.clone(),
                        classify_damage_reason(mid, Some(*pp), ws, prev_ws),
                    );
                }
            }
        }

        self.expedition_total = seen_in_exp.len();
        for (mid, (last_p, last_t, last_hp)) in seen_in_exp {
            if !cur_mice.contains_key(&mid) {
                let reason = death_reasons
                    .get(&mid)
                    .cloned()
                    .unwrap_or_else(|| "unknown".to_string());
                self.dead_mice.push(DeadMouseInfo {
                    id: mid,
                    position: last_p,
                    death_turn: last_t,
                    last_hp,
                    death_reason: reason,
                });
            }
        }

        if end > exp_start {
            let prev_ws = &frames[end - 1].world_state;
            for (mid, (p, _)) in extract_mice_map(prev_ws) {
                self.prev_positions.insert(mid, p);
            }
            if let Some(paths) = prev_ws.get("bot_paths").and_then(Value::as_object) {
                for (mid, arr_v) in paths {
                    if let Some(arr) = arr_v.as_array() {
                        let pts: Vec<[i32; 2]> = arr.iter().filter_map(parse_i32_xy).collect();
                        if !pts.is_empty() {
                            self.prev_paths.insert(mid.clone(), pts);
                        }
                    }
                }
            }
        }
        self.anim_start = Instant::now();
    }
}

#[derive(Default)]
pub struct DatsEscapeAdapter {
    state: Mutex<DatsEscapeVizState>,
}

fn world_to_screen(pt: [f32; 2], rect: Rect, cam: &Camera2D) -> Pos2 {
    let c = rect.center();
    Pos2::new(
        c.x + (pt[0] - cam.center.x) * cam.zoom,
        c.y + (pt[1] - cam.center.y) * cam.zoom,
    )
}

fn parse_xy(v: &Value) -> Option<[f32; 2]> {
    let arr = v.as_array()?;
    if arr.len() >= 2 {
        Some([arr[0].as_f64()? as f32, arr[1].as_f64()? as f32])
    } else {
        None
    }
}

fn parse_i32_xy(v: &Value) -> Option<[i32; 2]> {
    let arr = v.as_array()?;
    if arr.len() >= 2 {
        Some([arr[0].as_i64()? as i32, arr[1].as_i64()? as i32])
    } else {
        None
    }
}

fn facing_delta(s: &str) -> Option<[i32; 2]> {
    match s.to_lowercase().as_str() {
        "up" => Some([0, -1]),
        "down" => Some([0, 1]),
        "left" => Some([-1, 0]),
        "right" => Some([1, 0]),
        _ => None,
    }
}

fn extract_mice_map(ws: &Value) -> HashMap<String, ([i32; 2], i64)> {
    let mut map = HashMap::new();
    if let Some(mice) = ws.get("mice").and_then(Value::as_array) {
        for m in mice {
            if let (Some(id), Some(p)) = (
                m.get("id").and_then(Value::as_str),
                m.get("position").and_then(parse_i32_xy),
            ) {
                let hp = m.get("hp").and_then(Value::as_i64).unwrap_or(100);
                map.insert(id.to_string(), (p, hp));
            }
        }
    }
    map
}

fn classify_damage_reason(
    mid: &str,
    pos: Option<[i32; 2]>,
    ws: &Value,
    prev_ws: Option<&Value>,
) -> String {
    if let Some(evs) = ws.get("trapEvents").and_then(Value::as_array) {
        for ev in evs {
            if ev.get("mouseId").and_then(Value::as_str) == Some(mid) {
                let tt = ev.get("type").and_then(Value::as_str).unwrap_or("trap");
                return format!("trap:{tt}");
            }
        }
    }
    if let Some(moves) = ws.get("moves").and_then(Value::as_array) {
        for mv in moves {
            if mv.get("mouseId").and_then(Value::as_str) == Some(mid) {
                let rs = mv.get("reason").and_then(Value::as_str).unwrap_or("");
                if matches!(rs, "trap" | "teleport" | "spawn") {
                    return rs.to_string();
                }
            }
        }
    }
    if let Some(p) = pos {
        for source_ws in [prev_ws, Some(ws)].into_iter().flatten() {
            if let Some(enemies) = source_ws.get("enemy").and_then(Value::as_array) {
                for en in enemies {
                    if let Some(ep) = en.get("position").and_then(parse_i32_xy)
                        && (ep[0] - p[0]).abs() + (ep[1] - p[1]).abs() <= 12
                    {
                        return "enemy dash".to_string();
                    }
                }
            }
        }
    }
    "trap / combat".to_string()
}

fn infer_exit_center(ws: &Value, explored_cells: &HashSet<[i32; 2]>) -> [i32; 2] {
    for key in ["evacuationCells", "exitCells", "exits"] {
        if let Some(arr) = ws.get(key).and_then(Value::as_array) {
            let mut sx = 0_i64;
            let mut sy = 0_i64;
            let mut cnt = 0_i64;
            for item in arr {
                let pt = item
                    .get("position")
                    .and_then(parse_i32_xy)
                    .or_else(|| parse_i32_xy(item));
                if let Some(p) = pt {
                    sx += i64::from(p[0]);
                    sy += i64::from(p[1]);
                    cnt += 1;
                }
            }
            if cnt > 0 {
                return [(sx / cnt) as i32, (sy / cnt) as i32];
            }
        }
    }
    if let Some(ms) = ws
        .get("mapSize")
        .or_else(|| ws.get("arenaSize"))
        .and_then(parse_i32_xy)
        && ms[0] > 10
        && ms[1] > 10
    {
        return [ms[0] / 2, ms[1] / 2];
    }
    let mut has_neg = false;
    let mut has_large = false;
    for p in explored_cells {
        if p[0] < 0 || p[1] < 0 {
            has_neg = true;
        }
        if p[0] > 100 || p[1] > 100 {
            has_large = true;
        }
    }
    if !has_neg && has_large {
        [450, 450]
    } else {
        [0, 0]
    }
}

fn interp_along_path(
    prev_pos: Option<[i32; 2]>,
    cur_pos: [i32; 2],
    path_pts: Option<&Vec<[i32; 2]>>,
    alpha: f32,
) -> [f32; 2] {
    let cur_f = [cur_pos[0] as f32, cur_pos[1] as f32];
    let Some(pp) = prev_pos else {
        return cur_f;
    };
    let jump = (cur_pos[0] - pp[0]).abs() + (cur_pos[1] - pp[1]).abs();
    if jump == 0 || jump > 15 {
        return cur_f;
    }
    if let Some(pts) = path_pts
        && pts.len() >= 2
        && pts[pts.len() - 1] == cur_pos
    {
        let segs = (pts.len() - 1) as f32;
        let t = alpha * segs;
        let idx = (t.floor() as usize).min(pts.len() - 2);
        let local = t - (idx as f32);
        let a = pts[idx];
        let b = pts[idx + 1];
        return [
            a[0] as f32 + (b[0] - a[0]) as f32 * local,
            a[1] as f32 + (b[1] - a[1]) as f32 * local,
        ];
    }
    [
        pp[0] as f32 + (cur_pos[0] - pp[0]) as f32 * alpha,
        pp[1] as f32 + (cur_pos[1] - pp[1]) as f32 * alpha,
    ]
}

fn draw_heading_triangle(painter: &Painter, pos: Pos2, radius: f32, dir: &str, color: Color32) {
    let Some(dv) = facing_delta(dir) else {
        return;
    };
    let fx = dv[0] as f32;
    let fy = dv[1] as f32;
    let px = -fy;
    let py = fx;
    let tip = Pos2::new(pos.x + fx * radius * 1.5, pos.y + fy * radius * 1.5);
    let b1 = Pos2::new(
        pos.x + fx * radius * 0.4 + px * radius * 0.6,
        pos.y + fy * radius * 0.4 + py * radius * 0.6,
    );
    let b2 = Pos2::new(
        pos.x + fx * radius * 0.4 - px * radius * 0.6,
        pos.y + fy * radius * 0.4 - py * radius * 0.6,
    );
    painter.add(egui::Shape::convex_polygon(
        vec![tip, b1, b2],
        color,
        Stroke::NONE,
    ));
}

impl WorldAdapter for DatsEscapeAdapter {
    fn id(&self) -> &'static str {
        "datsescape"
    }

    fn http_poll_spec(&self) -> HttpPollSpec {
        HttpPollSpec {
            method: HttpPollMethod::Get,
            default_url: "https://games-test.datsteam.dev/api/arena",
            default_poll_ms: 1500,
        }
    }

    fn try_normalize(&self, raw: &Value, fallback_tick: u64) -> Option<SnapshotEnvelope> {
        let obj = raw.as_object()?;
        if !obj.contains_key("mice") && !obj.contains_key("cells") {
            return None;
        }
        let tick = obj
            .get("turnNo")
            .and_then(Value::as_u64)
            .unwrap_or(fallback_tick);
        let seed = obj
            .get("roundId")
            .and_then(Value::as_str)
            .unwrap_or("datsescape")
            .to_string();
        Some(SnapshotEnvelope {
            phase: "running".to_string(),
            game: "datsescape".to_string(),
            seed,
            tick,
            round_elapsed_ms: tick * 1500,
            world_state: raw.clone(),
            summary: None,
        })
    }

    fn initial_camera(&self, snap: &SnapshotEnvelope) -> Option<(Vec2, f32)> {
        let mice = snap.world_state.get("mice")?.as_array()?;
        let pos = mice.first()?.get("position").and_then(parse_xy)?;
        Some((Vec2::new(pos[0], pos[1]), 16.0))
    }

    fn observe_timeline(&self, frames: &VecDeque<SnapshotEnvelope>, cursor: usize) {
        let mut st = self.state.lock().expect("datsescape viz lock");
        let cur_tick = frames.get(cursor).map_or(0, |s| s.tick);
        let cur_seed = frames.get(cursor).map(|s| s.seed.as_str()).unwrap_or("");
        if st.seed != cur_seed
            || st.last_len != frames.len()
            || st.last_cursor != cursor
            || st.last_tick != cur_tick
        {
            st.seed = cur_seed.to_string();
            st.last_len = frames.len();
            st.last_cursor = cursor;
            st.last_tick = cur_tick;
            st.rebuild_to_cursor(frames, cursor);
        }
    }

    fn take_camera_override(&self) -> Option<Vec2> {
        let mut st = self.state.lock().expect("datsescape viz lock");
        st.pending_camera.take()
    }

    fn render(
        &self,
        ui: &mut egui::Ui,
        painter: &Painter,
        rect: Rect,
        cam: &Camera2D,
        snap: &SnapshotEnvelope,
    ) {
        let ws = &snap.world_state;
        let z = cam.zoom.max(3.0);
        let turn_no = ws
            .get("turnNo")
            .and_then(Value::as_u64)
            .unwrap_or(snap.tick);

        // Забираем снимок состояния кэша
        let mut st = self.state.lock().expect("datsescape viz lock");
        let raw_alpha = (st.anim_start.elapsed().as_secs_f32() / 0.42).clamp(0.0, 1.0);
        let alpha = 1.0 - (1.0 - raw_alpha).powi(2);

        // 1. Разведанный ландшафт в тумане войны
        let fog_half = (z - 0.5).max(1.5) * 0.5;
        for &c in &st.explored_cells {
            let s = world_to_screen([c[0] as f32, c[1] as f32], rect, cam);
            if rect.contains(s) {
                painter.rect_filled(
                    Rect::from_center_size(s, Vec2::splat(fog_half * 2.0)),
                    0.0,
                    Color32::from_rgb(15, 21, 32),
                );
            }
        }
        for &w in &st.explored_walls {
            let s = world_to_screen([w[0] as f32, w[1] as f32], rect, cam);
            if rect.contains(s) {
                painter.rect_filled(
                    Rect::from_center_size(s, Vec2::splat(z)),
                    0.0,
                    Color32::from_rgb(30, 41, 59),
                );
            }
        }

        // 2. Текущий активный обзор + Safe Routes + Ball Rails + Объёмные стены
        if let Some(cells) = ws.get("cells").and_then(Value::as_array) {
            for c in cells {
                if let Some(p) = parse_xy(c) {
                    let s = world_to_screen(p, rect, cam);
                    if rect.contains(s) {
                        painter.rect_filled(
                            Rect::from_center_size(s, Vec2::splat(fog_half * 2.0)),
                            0.0,
                            Color32::from_rgb(25, 35, 51),
                        );
                    }
                }
            }
        }
        if st.show_safe {
            for &sc in &st.verified_safe {
                let s = world_to_screen([sc[0] as f32, sc[1] as f32], rect, cam);
                if rect.contains(s) {
                    painter.rect_filled(
                        Rect::from_center_size(s, Vec2::splat(fog_half * 2.0)),
                        0.0,
                        Color32::from_rgba_unmultiplied(16, 185, 129, 32),
                    );
                }
            }
        }
        if st.show_balls {
            for &bl in &st.ball_lanes {
                let s = world_to_screen([bl[0] as f32, bl[1] as f32], rect, cam);
                if rect.contains(s) {
                    painter.rect_filled(
                        Rect::from_center_size(s, Vec2::splat(fog_half * 2.0)),
                        0.0,
                        Color32::from_rgba_unmultiplied(244, 63, 94, 40),
                    );
                }
            }
        }
        if let Some(walls) = ws.get("walls").and_then(Value::as_array) {
            for w in walls {
                if let Some(p) = parse_xy(w) {
                    let s = world_to_screen(p, rect, cam);
                    if rect.contains(s) {
                        let r = Rect::from_center_size(s, Vec2::splat(z));
                        painter.rect_filled(r, 1.0, Color32::from_rgb(71, 85, 105));
                        if z >= 8.0 {
                            let top = Rect::from_min_size(
                                r.min + Vec2::splat(1.0),
                                Vec2::new((z - 2.0).max(1.0), (z * 0.25).max(2.0)),
                            );
                            painter.rect_filled(top, 0.0, Color32::from_rgb(100, 116, 139));
                        }
                    }
                }
            }
        }

        // 3. Зона эвакуации EXIT 5x5
        let exit_center = infer_exit_center(ws, &st.explored_cells);
        let r5 = if exit_center == [0, 0] { 1.0 } else { 5.0 };
        let ex_s = world_to_screen([exit_center[0] as f32, exit_center[1] as f32], rect, cam);
        let ex_rect = Rect::from_center_size(ex_s, Vec2::splat(z * r5));
        painter.rect_filled(
            ex_rect,
            2.0,
            Color32::from_rgba_unmultiplied(56, 189, 248, 38),
        );
        painter.rect_stroke(
            ex_rect,
            2.0,
            Stroke::new(1.5, Color32::from_rgb(56, 189, 248)),
            egui::StrokeKind::Middle,
        );
        if z >= 6.0 {
            painter.text(
                ex_s,
                Align2::CENTER_CENTER,
                "EXIT",
                FontId::monospace((z * 0.5).clamp(9.0, 16.0)),
                Color32::from_rgb(125, 211, 252),
            );
        }

        // 4. Открытые стационарные ловушки (PIT / TP)
        for (&pt, (ttype, trig_turn)) in &st.known_static_traps {
            let s = world_to_screen([pt[0] as f32, pt[1] as f32], rect, cam);
            if !rect.contains(s) {
                continue;
            }
            let active = turn_no >= trig_turn + 6;
            let alpha_u = if active { 235 } else { 95 };
            let col = if ttype == "teleport" {
                Color32::from_rgba_unmultiplied(6, 182, 212, alpha_u)
            } else {
                Color32::from_rgba_unmultiplied(249, 115, 22, alpha_u)
            };
            let d = (z * 0.36).max(3.5);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(s.x, s.y - d),
                    Pos2::new(s.x + d, s.y),
                    Pos2::new(s.x, s.y + d),
                    Pos2::new(s.x - d, s.y),
                ],
                col,
                Stroke::NONE,
            ));
            if z >= 10.0 {
                painter.text(
                    Pos2::new(s.x, s.y - d - 3.0),
                    Align2::CENTER_BOTTOM,
                    if ttype == "teleport" { "TP" } else { "PIT" },
                    FontId::monospace((z * 0.42).clamp(8.0, 13.0)),
                    Color32::WHITE,
                );
            }
        }

        // 5. Различимый лут: монеты, сыр, экипировка (B/C/A/L), мешки
        if let Some(coins) = ws.get("coins").and_then(Value::as_array) {
            for c in coins {
                if let Some(p) = parse_xy(c) {
                    let s = world_to_screen(p, rect, cam);
                    let r = (z * 0.28).max(2.5);
                    painter.circle_filled(s, r, Color32::from_rgb(245, 158, 11));
                    painter.circle_stroke(s, r, Stroke::new(1.0, Color32::from_rgb(254, 240, 138)));
                }
            }
        }
        if let Some(cheese) = ws.get("cheese").and_then(Value::as_array) {
            for c in cheese {
                if let Some(p) = parse_xy(c) {
                    let s = world_to_screen(p, rect, cam);
                    let r = (z * 0.28).max(2.5);
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            Pos2::new(s.x, s.y - r),
                            Pos2::new(s.x + r, s.y + r * 0.8),
                            Pos2::new(s.x - r, s.y + r * 0.8),
                        ],
                        Color32::from_rgb(253, 224, 71),
                        Stroke::NONE,
                    ));
                }
            }
        }
        for (key, col, lbl) in [
            ("boots", Color32::from_rgb(56, 189, 248), "B"),
            ("caps", Color32::from_rgb(192, 132, 252), "C"),
            ("armors", Color32::from_rgb(203, 213, 225), "A"),
            ("belts", Color32::from_rgb(251, 146, 60), "L"),
        ] {
            if let Some(arr) = ws.get(key).and_then(Value::as_array) {
                for item in arr {
                    let p_opt = item
                        .get("position")
                        .and_then(parse_xy)
                        .or_else(|| parse_xy(item));
                    if let Some(p) = p_opt {
                        let s = world_to_screen(p, rect, cam);
                        let sz = (z * 0.5).max(4.0);
                        painter.rect_filled(Rect::from_center_size(s, Vec2::splat(sz)), 2.0, col);
                        if z >= 10.0 {
                            painter.text(
                                s,
                                Align2::CENTER_CENTER,
                                lbl,
                                FontId::monospace((z * 0.42).clamp(8.0, 13.0)),
                                Color32::from_rgb(11, 15, 20),
                            );
                        }
                    }
                }
            }
        }
        if let Some(bags) = ws.get("bags").and_then(Value::as_array) {
            for bg in bags {
                let p_opt = bg
                    .get("position")
                    .and_then(parse_xy)
                    .or_else(|| parse_xy(bg));
                if let Some(p) = p_opt {
                    let s = world_to_screen(p, rect, cam);
                    let r = Rect::from_center_size(s, Vec2::splat((z * 0.46).max(3.5)));
                    painter.rect_filled(r, 2.0, Color32::from_rgb(126, 34, 206));
                    if bg.get("coins").and_then(Value::as_i64).unwrap_or(0) > 0 {
                        painter.rect_stroke(
                            r,
                            2.0,
                            Stroke::new(1.5, Color32::from_rgb(251, 191, 36)),
                            egui::StrokeKind::Middle,
                        );
                    }
                }
            }
        }

        // Подготавливаем интерполированные позиции живых мышей
        let mice_arr = ws
            .get("mice")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut live_mice: Vec<(String, [f32; 2], Value)> = Vec::with_capacity(mice_arr.len());
        for m in &mice_arr {
            if let (Some(mid), Some(cur_p)) = (
                m.get("id").and_then(Value::as_str),
                m.get("position").and_then(parse_i32_xy),
            ) {
                let prev_p = st.prev_positions.get(mid).copied();
                let ppath = st.prev_paths.get(mid);
                let interp = interp_along_path(prev_p, cur_p, ppath, alpha);
                live_mice.push((mid.to_string(), interp, m.clone()));
            }
        }
        if let Some(fid) = st.follow_mouse_id.clone()
            && let Some((_, pos, _)) = live_mice.iter().find(|(id, _, _)| *id == fid)
        {
            st.pending_camera = Some(Vec2::new(pos[0], pos[1]));
        }

        // 6. Хвосты пройденного пути (Trails)
        if st.show_trails {
            for (mid, interp_p, _) in &live_mice {
                let col = st.color_for(mid);
                if let Some(pts) = st.trails.get(mid).cloned()
                    && pts.len() >= 2
                {
                    let n = pts.len() as f32;
                    for i in 1..pts.len() {
                        let a = ((0.15 + 0.5 * (i as f32 / n)) * 255.0) as u8;
                        let sc = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), a);
                        let p0 = world_to_screen(
                            [pts[i - 1][0] as f32, pts[i - 1][1] as f32],
                            rect,
                            cam,
                        );
                        let p1 = world_to_screen([pts[i][0] as f32, pts[i][1] as f32], rect, cam);
                        painter.line_segment([p0, p1], Stroke::new((z * 0.13).max(1.2), sc));
                    }
                    if let Some(last_pt) = pts.last() {
                        let p0 = world_to_screen([last_pt[0] as f32, last_pt[1] as f32], rect, cam);
                        let p1 = world_to_screen(*interp_p, rect, cam);
                        painter.line_segment([p0, p1], Stroke::new((z * 0.14).max(1.5), col));
                    }
                }
            }
        }

        // 7. Будущие пути бота (bot_paths)
        if st.show_paths
            && let Some(paths) = ws.get("bot_paths").and_then(Value::as_object)
        {
            for (mid, pts_val) in paths {
                let col = st.color_for(mid);
                if let Some(pts) = pts_val.as_array() {
                    let screen_pts: Vec<Pos2> = pts
                        .iter()
                        .filter_map(parse_xy)
                        .map(|p| world_to_screen(p, rect, cam))
                        .collect();
                    if screen_pts.len() >= 2 {
                        let pc = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 200);
                        painter.add(egui::Shape::line(screen_pts.clone(), Stroke::new(1.8, pc)));
                        if let Some(&last_s) = screen_pts.last() {
                            painter.circle_filled(last_s, (z * 0.14).max(2.2), col);
                        }
                    }
                }
            }
        }

        // 8. Крестики погибших мышей текущего похода
        for dm in &st.dead_mice {
            let s = world_to_screen([dm.position[0] as f32, dm.position[1] as f32], rect, cam);
            let r = (z * 0.36).max(4.0);
            let stroke = Stroke::new((z * 0.16).max(2.0), Color32::from_rgb(239, 68, 68));
            painter.line_segment(
                [Pos2::new(s.x - r, s.y - r), Pos2::new(s.x + r, s.y + r)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(s.x + r, s.y - r), Pos2::new(s.x - r, s.y + r)],
                stroke,
            );
            if z >= 9.0 {
                let short_id = &dm.id[..dm.id.len().min(4)];
                painter.text(
                    Pos2::new(s.x, s.y - r - 3.0),
                    Align2::CENTER_BOTTOM,
                    format!("{short_id} ({})", dm.death_reason),
                    FontId::monospace((z * 0.45).clamp(9.0, 13.0)),
                    Color32::from_rgb(252, 165, 165),
                );
            }
        }

        // 9. Катящиеся шары (+ вектор 6 клеток)
        if let Some(traps) = ws.get("traps").and_then(Value::as_array) {
            for tr in traps {
                let pt = tr
                    .get("position")
                    .or_else(|| tr.get("pos"))
                    .and_then(parse_xy)
                    .or_else(|| parse_xy(tr));
                if let Some(p) = pt {
                    let s = world_to_screen(p, rect, cam);
                    if st.show_balls
                        && let Some(dv) = tr
                            .get("facing")
                            .and_then(Value::as_str)
                            .and_then(facing_delta)
                    {
                        let end_s = world_to_screen(
                            [p[0] + (dv[0] * 6) as f32, p[1] + (dv[1] * 6) as f32],
                            rect,
                            cam,
                        );
                        painter.line_segment(
                            [s, end_s],
                            Stroke::new(
                                (z * 0.18).max(1.8),
                                Color32::from_rgba_unmultiplied(236, 72, 153, 150),
                            ),
                        );
                    }
                    painter.circle_filled(s, (z * 0.36).max(3.2), Color32::from_rgb(236, 72, 153));
                }
            }
        }

        // 10. Враги
        let enemies = ws
            .get("enemy")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for en in &enemies {
            if let Some(p) = en.get("position").and_then(parse_xy) {
                let s = world_to_screen(p, rect, cam);
                let rad = (z * 0.38).max(3.5);
                if let Some(f) = en.get("facing").and_then(Value::as_str) {
                    draw_heading_triangle(painter, s, rad, f, Color32::from_rgb(248, 113, 113));
                }
                painter.circle_filled(s, rad, Color32::from_rgb(239, 68, 68));
                if z >= 10.0 {
                    let hp = en.get("hp").and_then(Value::as_i64).unwrap_or(100);
                    painter.text(
                        Pos2::new(s.x, s.y - rad - 3.0),
                        Align2::CENTER_BOTTOM,
                        format!("{hp}"),
                        FontId::monospace((z * 0.45).clamp(9.0, 12.0)),
                        Color32::from_rgb(254, 202, 202),
                    );
                }
            }
        }

        // 11. Живые свои мыши
        for (mid, interp_p, m) in &live_mice {
            let col = st.color_for(mid);
            let s = world_to_screen(*interp_p, rect, cam);
            let rad = (z * 0.4).max(4.0);
            if st.follow_mouse_id.as_deref() == Some(mid.as_str()) {
                painter.circle_stroke(s, rad * 1.65, Stroke::new(2.0, Color32::WHITE));
            }
            if let Some(f) = m.get("facing").and_then(Value::as_str) {
                draw_heading_triangle(painter, s, rad, f, col);
            }
            painter.circle_filled(s, rad, col);

            let eq = m.get("equipment");
            let has_armor = eq
                .and_then(|e| e.get("armor"))
                .and_then(Value::as_i64)
                .unwrap_or(0)
                > 0;
            let has_cap = eq
                .and_then(|e| e.get("cap"))
                .and_then(Value::as_i64)
                .unwrap_or(0)
                > 0;
            if has_armor || has_cap {
                let ring = if has_armor {
                    Color32::from_rgb(226, 232, 240)
                } else {
                    Color32::from_rgb(192, 132, 252)
                };
                painter.circle_stroke(s, rad * 1.2, Stroke::new(1.5, ring));
            }

            if z >= 10.0 {
                let hp = m
                    .get("hp")
                    .and_then(Value::as_i64)
                    .unwrap_or(100)
                    .clamp(0, 100);
                let bw = (z * 1.1).max(18.0);
                let bar_bg = Rect::from_min_size(
                    Pos2::new(s.x - bw * 0.5, s.y - rad - 7.0),
                    Vec2::new(bw, 3.5),
                );
                painter.rect_filled(bar_bg, 1.0, Color32::from_rgba_unmultiplied(0, 0, 0, 170));
                let hp_col = if hp > 60 {
                    Color32::from_rgb(34, 197, 94)
                } else if hp > 30 {
                    Color32::from_rgb(234, 179, 8)
                } else {
                    Color32::from_rgb(239, 68, 68)
                };
                let bar_fg =
                    Rect::from_min_size(bar_bg.min, Vec2::new(bw * (hp as f32 / 100.0), 3.5));
                painter.rect_filled(bar_fg, 1.0, hp_col);
                let coins = m
                    .get("pocket")
                    .and_then(|p| p.get("coins"))
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let short_id = &mid[..mid.len().min(4)];
                let lbl = if coins > 0 {
                    format!("{short_id} ·{coins}c")
                } else {
                    short_id.to_string()
                };
                painter.text(
                    Pos2::new(s.x, s.y - rad - 10.0),
                    Align2::CENTER_BOTTOM,
                    lbl,
                    FontId::monospace((z * 0.45).clamp(9.0, 13.0)),
                    Color32::from_rgb(226, 232, 240),
                );
            }
        }

        // 12. Легенда (левый нижний угол)
        if st.show_legend {
            egui::Area::new(egui::Id::new("datsescape_legend"))
                .fixed_pos(rect.left_bottom() + Vec2::new(12.0, -108.0))
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.strong("Legend");
                        ui.label("■ Visible / Fog / Safe (emerald) / Ball Rail (rose)");
                        ui.label("● Coin (gold) · ▲ Cheese · ■ B/C/A/L Gear · ✕ Dead");
                        ui.label("◆ PIT (orange) / TP (cyan) · ● Ball (pink) · □ EXIT 5x5");
                    });
                });
        }

        // 13. Боковая панель телеметрии и трекинга (правый край)
        let roles_obj = ws.get("bot_roles").and_then(Value::as_object);
        let generation = ws.get("bot_generation").and_then(Value::as_u64);
        let next_in = ws.get("nextTurnIn").and_then(Value::as_f64).unwrap_or(0.0);
        let pocket_coins: i64 = mice_arr
            .iter()
            .map(|m| {
                m.get("pocket")
                    .and_then(|p| p.get("coins"))
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
            })
            .sum();
        let min_exit_dist = mice_arr
            .iter()
            .filter_map(|m| m.get("position").and_then(parse_i32_xy))
            .map(|p| (p[0] - exit_center[0]).abs() + (p[1] - exit_center[1]).abs())
            .min();

        egui::Area::new(egui::Id::new("datsescape_sidebar"))
            .fixed_pos(Pos2::new(
                (rect.right() - 335.0).max(rect.left() + 10.0),
                rect.top() + 10.0,
            ))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(315.0);
                    ui.set_max_height((rect.height() - 24.0).max(200.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.strong("DatsEscape");
                        ui.toggle_value(&mut st.show_trails, "Trails");
                        ui.toggle_value(&mut st.show_paths, "Paths");
                        ui.toggle_value(&mut st.show_balls, "Rails");
                        ui.toggle_value(&mut st.show_safe, "Safe");
                        ui.toggle_value(&mut st.show_legend, "Legend");
                    });
                    if let Some(fid) = st.follow_mouse_id.clone() {
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                Color32::LIGHT_BLUE,
                                format!("Tracking: {}", &fid[..fid.len().min(8)]),
                            );
                            if ui.button("Unfollow").clicked() {
                                st.follow_mouse_id = None;
                            }
                        });
                    }
                    ui.separator();
                    let gen_txt = generation.map_or(String::new(), |g| format!(" · Gen #{g}"));
                    ui.label(format!(
                        "Turn: {turn_no} (next {next_in:.2}s) | Alive: {}/{}{}",
                        mice_arr.len(),
                        st.expedition_total.max(mice_arr.len()),
                        gen_txt
                    ));
                    ui.label(format!(
                        "Min Exit Dist: {} | Pocket Coins: {pocket_coins} | En: {}",
                        min_exit_dist.map_or("--".to_string(), |d| d.to_string()),
                        enemies.len()
                    ));
                    ui.separator();

                    egui::ScrollArea::vertical()
                        .max_height((rect.height() - 180.0).max(140.0))
                        .show(ui, |ui| {
                            for (mid, _, m) in &live_mice {
                                let col = st.color_for(mid);
                                let hp = m.get("hp").and_then(Value::as_i64).unwrap_or(100);
                                let spd = m.get("speed").and_then(Value::as_i64).unwrap_or(5);
                                let facing = m.get("facing").and_then(Value::as_str).unwrap_or("");
                                let coins = m
                                    .get("pocket")
                                    .and_then(|p| p.get("coins"))
                                    .and_then(Value::as_i64)
                                    .unwrap_or(0);
                                let cheese = m
                                    .get("pocket")
                                    .and_then(|p| p.get("cheese"))
                                    .and_then(Value::as_i64)
                                    .unwrap_or(0);
                                let p = m.get("position").and_then(parse_i32_xy).unwrap_or([0, 0]);
                                let dist =
                                    (p[0] - exit_center[0]).abs() + (p[1] - exit_center[1]).abs();
                                let role = roles_obj
                                    .and_then(|ro| ro.get(mid))
                                    .and_then(Value::as_str)
                                    .unwrap_or("");
                                let is_tracked =
                                    st.follow_mouse_id.as_deref() == Some(mid.as_str());

                                ui.group(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.colored_label(
                                            col,
                                            format!("● {}", &mid[..mid.len().min(8)]),
                                        );
                                        if !role.is_empty() {
                                            ui.colored_label(
                                                Color32::from_rgb(125, 211, 252),
                                                role,
                                            );
                                        }
                                        if ui
                                            .selectable_label(is_tracked, format!("d={dist}"))
                                            .clicked()
                                        {
                                            st.follow_mouse_id =
                                                if is_tracked { None } else { Some(mid.clone()) };
                                        }
                                    });
                                    ui.label(format!(
                                        "HP:{hp} Spd:{spd} {facing} | [{},{}] | C:{coins} Ch:{cheese}",
                                        p[0], p[1]
                                    ));
                                    if let Some(evs) = st.hp_events.get(mid) {
                                        for ev in evs.iter().rev().take(2) {
                                            ui.colored_label(
                                                Color32::from_rgb(252, 165, 165),
                                                format!(
                                                    "t={} {}HP ({})",
                                                    ev.turn, ev.delta, ev.reason
                                                ),
                                            );
                                        }
                                    }
                                });
                            }

                            for dm in st.dead_mice.clone() {
                                ui.group(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.colored_label(
                                            Color32::from_rgb(239, 68, 68),
                                            format!(
                                                "✕ {} (t={})",
                                                &dm.id[..dm.id.len().min(8)],
                                                dm.death_turn
                                            ),
                                        );
                                        if ui.button("Center").clicked() {
                                            st.follow_mouse_id = None;
                                            st.pending_camera = Some(Vec2::new(
                                                dm.position[0] as f32,
                                                dm.position[1] as f32,
                                            ));
                                        }
                                    });
                                    ui.colored_label(
                                        Color32::from_rgb(252, 165, 165),
                                        format!(
                                            "Cause: {} (hp={}) at [{},{}]",
                                            dm.death_reason,
                                            dm.last_hp,
                                            dm.position[0],
                                            dm.position[1]
                                        ),
                                    );
                                });
                            }
                        });
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn datsescape_normalize_preserves_round_turn_and_bot_meta() {
        let adapter = DatsEscapeAdapter::default();
        let raw = json!({
            "roundId": "18513-cb8b3a",
            "turnNo": 42,
            "mice": [{"id": "m1", "position": [10, 20], "hp": 100}],
            "cells": [[10, 20]],
            "bot_paths": {"m1": [[10, 20], [11, 20]]},
            "bot_roles": {"m1": "SCOUT"},
            "bot_generation": 2
        });
        let norm = adapter
            .try_normalize(&raw, 1)
            .expect("normalize datsescape");
        assert_eq!(norm.game, "datsescape");
        assert_eq!(norm.tick, 42);
        assert_eq!(norm.seed, "18513-cb8b3a");
        assert_eq!(norm.world_state["bot_generation"], 2);
        assert_eq!(norm.world_state["bot_roles"]["m1"], "SCOUT");
        assert!(norm.world_state["bot_paths"]["m1"].is_array());
    }

    #[test]
    fn observe_timeline_tracks_fog_traps_lanes_and_deaths() {
        let adapter = DatsEscapeAdapter::default();
        let mut frames = VecDeque::new();
        frames.push_back(SnapshotEnvelope {
            phase: "running".to_string(),
            game: "datsescape".to_string(),
            seed: "r1".to_string(),
            tick: 1,
            round_elapsed_ms: 0,
            world_state: json!({
                "turnNo": 1,
                "cells": [[10, 10], [11, 10]],
                "walls": [[9, 10]],
                "mice": [
                    {"id": "m1", "position": [10, 10], "hp": 100},
                    {"id": "m2", "position": [12, 10], "hp": 100}
                ],
                "traps": [{"position": [15, 10], "facing": "right"}]
            }),
            summary: None,
        });
        frames.push_back(SnapshotEnvelope {
            phase: "running".to_string(),
            game: "datsescape".to_string(),
            seed: "r1".to_string(),
            tick: 2,
            round_elapsed_ms: 1000,
            world_state: json!({
                "turnNo": 2,
                "cells": [[11, 10]],
                "mice": [{"id": "m1", "position": [11, 10], "hp": 70}],
                "trapEvents": [
                    {"type": "pit", "position": [12, 10], "mouseId": "m2"},
                    {"type": "ball", "position": [11, 10], "mouseId": "m1"}
                ]
            }),
            summary: None,
        });

        adapter.observe_timeline(&frames, 1);
        let st = adapter.state.lock().expect("lock");
        assert!(st.explored_cells.contains(&[10, 10]));
        assert!(st.explored_walls.contains(&[9, 10]));
        assert!(st.verified_safe.contains(&[11, 10]));
        assert!(st.ball_lanes.contains(&[16, 10]));
        assert!(st.known_static_traps.contains_key(&[12, 10]));
        assert_eq!(st.hp_events["m1"].len(), 1);
        assert_eq!(st.hp_events["m1"][0].reason, "trap:ball");
        assert_eq!(st.dead_mice.len(), 1);
        assert_eq!(st.dead_mice[0].id, "m2");
        assert_eq!(st.dead_mice[0].death_reason, "trap:pit");
    }

    #[test]
    fn sample_source_loads_raw_datsescape_jsonl_and_scans_dir() {
        let mut dir = std::env::temp_dir();
        dir.push(format!("fe_de_scan_{}", std::process::id()));
        let sub = dir.join("datsescape");
        std::fs::create_dir_all(&sub).expect("mkdir");
        let file_path = sub.join("dats-escape-test-5.jsonl");
        let line = json!({
            "roundId": "18513",
            "turnNo": 7,
            "mice": [{"id": "m1", "position": [10, 10], "hp": 100}],
            "cells": [[10, 10]],
            "bot_paths": {"m1": [[10, 10], [11, 10]]}
        });
        std::fs::write(&file_path, format!("{line}\n")).expect("write jsonl");

        let root_str = dir.to_string_lossy().to_string();
        let found = crate::source::scan_jsonl_files(&[&root_str]);
        assert_eq!(found.len(), 1);

        let src = crate::source::SampleFileSource::from_file(&file_path).expect("parse raw jsonl");
        assert_eq!(src.snapshots().len(), 1);
        assert_eq!(src.snapshots()[0].game, "datsescape");
        assert_eq!(src.snapshots()[0].tick, 7);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn interp_along_path_handles_normal_and_teleport_jumps() {
        let path = vec![[10, 10], [11, 10], [12, 10]];
        let mid = interp_along_path(Some([10, 10]), [12, 10], Some(&path), 0.5);
        assert!((mid[0] - 11.0).abs() < 1e-4);
        assert!((mid[1] - 10.0).abs() < 1e-4);

        let tp = interp_along_path(Some([10, 10]), [100, 10], None, 0.5);
        assert!((tp[0] - 100.0).abs() < 1e-4);
    }
}

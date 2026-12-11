use arena_visualizer::adapters::WorldAdapterRegistry;
use arena_visualizer::renderer::{Camera2D, render_no_signal};
use arena_visualizer::source::{
    HostKind, HostProfile, HttpPollSource, JsonlAppendWriter, RemoteSourceMode, SampleFileSource,
    SampleTailSource, SnapshotEnvelope, SourceStatus, StateSource, WebSocketSource,
    scan_jsonl_files,
};
use arena_visualizer::timeline::{TimeMode, TimelineBuffer};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy)]
enum FsPickTarget {
    SampleFile(usize),
    RecordDir(usize),
}

type PendingFsPick = Arc<Mutex<Option<(FsPickTarget, Option<String>)>>>;

enum ActiveSource {
    LiveWs(WebSocketSource),
    HttpPoll(HttpPollSource),
    Tail(SampleTailSource),
    Sample(SampleFileSource),
}

impl ActiveSource {
    fn poll_snapshot(&mut self) -> Option<SnapshotEnvelope> {
        match self {
            ActiveSource::LiveWs(ws) => ws.poll_snapshot(),
            ActiveSource::HttpPoll(http) => http.poll_snapshot(),
            ActiveSource::Tail(tail) => tail.poll_snapshot(),
            ActiveSource::Sample(sample) => sample.poll_snapshot(),
        }
    }

    fn status(&self) -> SourceStatus {
        match self {
            ActiveSource::LiveWs(ws) => ws.status(),
            ActiveSource::HttpPoll(http) => http.status(),
            ActiveSource::Tail(tail) => tail.status(),
            ActiveSource::Sample(sample) => sample.status(),
        }
    }
}

struct MissionControlApp {
    registry: Arc<WorldAdapterRegistry>,
    profiles: [HostProfile; 4],
    active_host_idx: usize,
    source: ActiveSource,
    timeline: TimelineBuffer,
    selected_world: String,
    custom_world: String,
    camera: Camera2D,
    camera_initialized_for_game: Option<String>,
    is_fullscreen: bool,
    local_rest_url: String,
    save_message: Option<String>,
    http_recorder: Option<JsonlAppendWriter>,
    pending_fs_pick: PendingFsPick,
    fs_picker_busy: bool,
}

impl MissionControlApp {
    fn new(profiles: [HostProfile; 4], active_host_idx: usize, source: ActiveSource) -> Self {
        let mut timeline = TimelineBuffer::default();
        if let ActiveSource::Sample(sample) = &source {
            for snap in sample.snapshots() {
                timeline.push(snap.clone());
            }
            timeline.seek(0);
        }

        Self {
            registry: Arc::new(WorldAdapterRegistry::with_defaults()),
            profiles,
            active_host_idx,
            source,
            timeline,
            selected_world: "auto".to_string(),
            custom_world: String::new(),
            camera: Camera2D::default(),
            camera_initialized_for_game: None,
            is_fullscreen: false,
            local_rest_url: "http://127.0.0.1:8080".to_string(),
            save_message: None,
            http_recorder: None,
            pending_fs_pick: Arc::new(Mutex::new(None)),
            fs_picker_busy: false,
        }
    }

    fn reconnect_active_host(&mut self) {
        let profile = &self.profiles[self.active_host_idx];
        self.timeline.clear();
        self.timeline.set_mode(TimeMode::Live);
        self.camera_initialized_for_game = None;
        self.save_message = None;
        self.http_recorder = None;

        let world_filter = self.effective_world_filter().to_string();
        let fallback_game = if world_filter == "auto" {
            "datsescape"
        } else {
            world_filter.as_str()
        };
        let poll_spec = self.registry.http_poll_spec_for(&world_filter);

        if matches!(profile.kind, HostKind::TestHttp | HostKind::ProdHttp)
            && profile.source_mode == RemoteSourceMode::Http
            && profile.record_to_jsonl
        {
            let dir = if profile.record_dir.trim().is_empty() {
                "samples/recordings"
            } else {
                profile.record_dir.trim()
            };
            let writer = JsonlAppendWriter::prepare(
                Path::new(dir),
                &profile.record_filename,
                profile.kind.label(),
                profile.poll_ms,
            );
            self.save_message = Some("Live запись JSONL: ожидание первого тика...".to_string());
            self.http_recorder = Some(writer);
        }

        self.source = match profile.kind {
            HostKind::LocalWs => {
                ActiveSource::LiveWs(WebSocketSource::connect(profile.url.clone()))
            }
            HostKind::TestHttp | HostKind::ProdHttp => match profile.source_mode {
                RemoteSourceMode::Http => {
                    ActiveSource::HttpPoll(HttpPollSource::connect_with_spec(
                        profile.url.clone(),
                        profile.token.clone(),
                        profile.poll_ms,
                        fallback_game,
                        poll_spec,
                        Arc::clone(&self.registry),
                    ))
                }
                RemoteSourceMode::JsonlTail => ActiveSource::Tail(SampleTailSource::connect(
                    profile.sample_path.clone(),
                    fallback_game,
                    Arc::clone(&self.registry),
                )),
            },
            HostKind::SampleFile => match profile.source_mode {
                RemoteSourceMode::JsonlTail => ActiveSource::Tail(SampleTailSource::connect(
                    profile.sample_path.clone(),
                    fallback_game,
                    Arc::clone(&self.registry),
                )),
                RemoteSourceMode::Http => {
                    match SampleFileSource::from_file(PathBuf::from(&profile.sample_path).as_path())
                    {
                        Ok(s) => {
                            for snap in s.snapshots() {
                                self.timeline.push(snap.clone());
                            }
                            self.timeline.seek(0);
                            ActiveSource::Sample(s)
                        }
                        Err(err) => {
                            self.save_message = Some(format!("Ошибка файла: {err}"));
                            ActiveSource::LiveWs(WebSocketSource::connect(
                                "ws://127.0.0.1:0/invalid",
                            ))
                        }
                    }
                }
            },
        };
    }

    fn adjust_camera_for_game(&mut self, snap: &SnapshotEnvelope) {
        if self.camera_initialized_for_game.as_deref() == Some(snap.game.as_str()) {
            return;
        }
        self.camera_initialized_for_game = Some(snap.game.clone());
        if let Some((center, zoom)) = self.registry.initial_camera(snap) {
            self.camera.center = center;
            self.camera.zoom = zoom;
        }
    }

    fn apply_world_http_defaults(&mut self, world_id: &str) {
        if let Some(adapter) = self.registry.find(world_id) {
            let spec = adapter.http_poll_spec();
            for profile in &mut self.profiles {
                if matches!(profile.kind, HostKind::TestHttp | HostKind::ProdHttp) {
                    profile.url = spec.default_url.to_string();
                    profile.poll_ms = spec.default_poll_ms;
                }
            }
        }
    }

    fn effective_world_filter(&self) -> &str {
        if self.selected_world == "custom" && !self.custom_world.trim().is_empty() {
            self.custom_world.trim()
        } else {
            self.selected_world.as_str()
        }
    }
}

impl eframe::App for MissionControlApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let picked_result = self.pending_fs_pick.lock().expect("fs pick lock").take();
        if let Some((target, picked_opt)) = picked_result {
            self.fs_picker_busy = false;
            if let Some(picked) = picked_opt {
                match target {
                    FsPickTarget::SampleFile(idx) => {
                        self.profiles[idx].sample_path = picked;
                        if idx == self.active_host_idx {
                            self.reconnect_active_host();
                        }
                    }
                    FsPickTarget::RecordDir(idx) => {
                        self.profiles[idx].record_dir = picked;
                        if idx == self.active_host_idx {
                            self.reconnect_active_host();
                        }
                    }
                }
            }
        }

        if ui.input(|i| i.key_pressed(egui::Key::F11)) {
            self.is_fullscreen = !self.is_fullscreen;
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.is_fullscreen));
        }

        if let ActiveSource::Sample(_) = &self.source {
            // В режиме файла все тики уже загружены в timeline;
            // если играет авто-воспроизведение (Live), продвигаем курсор.
            if self.timeline.mode() == TimeMode::Live
                && let Some(snap) = self.source.poll_snapshot()
            {
                let target_idx = match &self.source {
                    ActiveSource::Sample(s) => s.current_index(),
                    _ => self.timeline.cursor(),
                };
                self.adjust_camera_for_game(&snap);
                if target_idx < self.timeline.len() {
                    self.timeline.seek(target_idx);
                    self.timeline.set_mode(TimeMode::Live);
                }
            }
        } else {
            let mut drained = 0;
            while drained < 512 {
                let Some(snap) = self.source.poll_snapshot() else {
                    break;
                };
                drained += 1;
                self.adjust_camera_for_game(&snap);
                if self.timeline.push(snap.clone())
                    && let Some(rec) = &mut self.http_recorder
                {
                    let was_unopened = rec.path().is_none();
                    match rec.write_tick(&snap) {
                        Ok(()) if was_unopened => {
                            if let Some(p) = rec.path() {
                                self.save_message = Some(format!("Live запись -> {}", p.display()));
                            }
                        }
                        Ok(()) => {}
                        Err(err) => {
                            self.save_message = Some(format!("Ошибка записи JSONL: {err}"));
                        }
                    }
                }
            }
        }

        // Верхняя панель Mission Control
        egui::Panel::top("mission_control_hud").show(ui, |ui| {
            // Строка 1: Выбор среды (Host), мира и Fullscreen
            ui.horizontal(|ui| {
                ui.strong("Хост:");
                for idx in 0..self.profiles.len() {
                    let label = self.profiles[idx].kind.label();
                    if ui
                        .selectable_label(self.active_host_idx == idx, label)
                        .clicked()
                    {
                        self.active_host_idx = idx;
                        self.reconnect_active_host();
                    }
                }

                ui.separator();
                ui.strong("Мир:");
                let prev_world = self.selected_world.clone();
                let adapter_ids = self.registry.ids();
                egui::ComboBox::from_id_salt("world_selector")
                    .selected_text(self.effective_world_filter())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.selected_world, "auto".to_string(), "auto");
                        for id in &adapter_ids {
                            ui.selectable_value(&mut self.selected_world, (*id).to_string(), *id);
                        }
                        ui.selectable_value(&mut self.selected_world, "echo".to_string(), "echo");
                        ui.selectable_value(
                            &mut self.selected_world,
                            "custom".to_string(),
                            "custom...",
                        );
                    });
                if self.selected_world != prev_world {
                    self.apply_world_http_defaults(&self.selected_world.clone());
                }
                if self.selected_world == "custom" {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.custom_world)
                            .hint_text("game_id")
                            .desired_width(90.0),
                    );
                }

                ui.separator();
                let fs_label = if self.is_fullscreen {
                    "Окно (F11)"
                } else {
                    "Во весь экран (F11)"
                };
                if ui.button(fs_label).clicked() {
                    self.is_fullscreen = !self.is_fullscreen;
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.is_fullscreen));
                }
            });

            // Строка 2: Контекстные настройки подключения для выбранного хоста и source
            let mut trigger_reconnect = false;
            let mut pick_request: Option<FsPickTarget> = None;
            let active_idx = self.active_host_idx;
            let fs_busy = self.fs_picker_busy;
            ui.horizontal(|ui| {
                let profile = &mut self.profiles[active_idx];
                match profile.kind {
                    HostKind::LocalWs => {
                        ui.strong("WS:");
                        ui.add(egui::TextEdit::singleline(&mut profile.url).desired_width(300.0));
                    }
                    HostKind::TestHttp | HostKind::ProdHttp => {
                        ui.strong("Source:");
                        for mode in [RemoteSourceMode::Http, RemoteSourceMode::JsonlTail] {
                            if ui
                                .selectable_label(profile.source_mode == mode, mode.label())
                                .clicked()
                                && profile.source_mode != mode
                            {
                                profile.source_mode = mode;
                                trigger_reconnect = true;
                            }
                        }

                        ui.separator();
                        match profile.source_mode {
                            RemoteSourceMode::Http => {
                                ui.label("URL:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut profile.url)
                                        .desired_width(220.0),
                                );
                                ui.label("Token:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut profile.token)
                                        .password(true)
                                        .desired_width(110.0),
                                );
                                ui.label("Poll(ms):");
                                ui.add(
                                    egui::DragValue::new(&mut profile.poll_ms).range(50..=10_000),
                                );
                                ui.separator();
                                if ui
                                    .checkbox(&mut profile.record_to_jsonl, "Запись в JSONL")
                                    .changed()
                                {
                                    trigger_reconnect = true;
                                }
                                if profile.record_to_jsonl {
                                    ui.label("Папка:");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut profile.record_dir)
                                            .desired_width(150.0),
                                    );
                                    if ui
                                        .add_enabled(!fs_busy, egui::Button::new("Обзор..."))
                                        .clicked()
                                    {
                                        pick_request = Some(FsPickTarget::RecordDir(active_idx));
                                    }
                                    ui.label("Имя:");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut profile.record_filename)
                                            .hint_text("auto из API (game_seed)")
                                            .desired_width(155.0),
                                    );
                                }
                            }
                            RemoteSourceMode::JsonlTail => {
                                ui.label("Файл (live tail):");
                                ui.add(
                                    egui::TextEdit::singleline(&mut profile.sample_path)
                                        .desired_width(280.0),
                                );
                                render_jsonl_picker(ui, &mut profile.sample_path);
                                if ui
                                    .add_enabled(!fs_busy, egui::Button::new("Обзор..."))
                                    .clicked()
                                {
                                    pick_request = Some(FsPickTarget::SampleFile(active_idx));
                                }
                            }
                        }
                    }
                    HostKind::SampleFile => {
                        ui.strong("Режим:");
                        if ui
                            .selectable_label(
                                profile.source_mode == RemoteSourceMode::JsonlTail,
                                "Live Tail",
                            )
                            .clicked()
                        {
                            profile.source_mode = RemoteSourceMode::JsonlTail;
                            trigger_reconnect = true;
                        }
                        if ui
                            .selectable_label(
                                profile.source_mode == RemoteSourceMode::Http,
                                "Playback",
                            )
                            .clicked()
                        {
                            profile.source_mode = RemoteSourceMode::Http;
                            trigger_reconnect = true;
                        }
                        ui.add(
                            egui::TextEdit::singleline(&mut profile.sample_path)
                                .desired_width(260.0),
                        );
                        if render_jsonl_picker(ui, &mut profile.sample_path) {
                            trigger_reconnect = true;
                        }
                        if ui
                            .add_enabled(!fs_busy, egui::Button::new("Обзор..."))
                            .clicked()
                        {
                            pick_request = Some(FsPickTarget::SampleFile(active_idx));
                        }
                    }
                }

                if ui.button("Подключить").clicked() {
                    trigger_reconnect = true;
                }
            });
            if let Some(target) = pick_request {
                self.fs_picker_busy = true;
                spawn_fs_picker(target, Arc::clone(&self.pending_fs_pick));
            }
            if trigger_reconnect {
                self.reconnect_active_host();
            }

            ui.separator();

            // Строка 2: Статус сигнала + Таймлайн Live/Pause/Rewind ±Δt + Save JSONL
            ui.horizontal_wrapped(|ui| {
                match self.source.status() {
                    SourceStatus::Connecting => {
                        ui.colored_label(egui::Color32::YELLOW, "● Подключение...");
                    }
                    SourceStatus::Connected => {
                        ui.colored_label(egui::Color32::GREEN, "● Сигнал OK");
                    }
                    SourceStatus::Disconnected(err) => {
                        ui.colored_label(egui::Color32::RED, format!("● Нет связи ({err})"));
                    }
                    SourceStatus::Playback { index, total } => {
                        ui.colored_label(
                            egui::Color32::LIGHT_BLUE,
                            format!("● Файл ({}/{})", index + 1, total),
                        );
                    }
                }

                ui.separator();
                let mode_badge = match self.timeline.mode() {
                    TimeMode::Live => ("LIVE", egui::Color32::GREEN),
                    TimeMode::Paused => ("PAUSED", egui::Color32::YELLOW),
                    TimeMode::Rewind => ("REWIND", egui::Color32::LIGHT_BLUE),
                };
                ui.colored_label(mode_badge.1, mode_badge.0);

                if ui.button("<< -10").clicked() {
                    self.timeline.step_delta(-10);
                }
                if ui.button("< -1").clicked() {
                    self.timeline.step_delta(-1);
                }
                let pause_label = if self.timeline.mode() == TimeMode::Paused {
                    "Продолжить"
                } else {
                    "Пауза"
                };
                if ui.button(pause_label).clicked() {
                    let next = if self.timeline.mode() == TimeMode::Paused {
                        TimeMode::Live
                    } else {
                        TimeMode::Paused
                    };
                    self.timeline.set_mode(next);
                }
                if ui.button("> +1").clicked() {
                    self.timeline.step_delta(1);
                }
                if ui.button(">> +10").clicked() {
                    self.timeline.step_delta(10);
                }
                if ui.button("Go Live").clicked() {
                    self.timeline.set_mode(TimeMode::Live);
                }

                if !self.timeline.is_empty() {
                    let mut idx = self.timeline.cursor();
                    let max_idx = self.timeline.len() - 1;
                    ui.label(format!("Кадр {}/{}", idx + 1, self.timeline.len()));
                    if ui.add(egui::Slider::new(&mut idx, 0..=max_idx)).changed() {
                        self.timeline.seek(idx);
                    }
                }

                if let Some(snap) = self.timeline.current() {
                    ui.separator();
                    ui.label(format!(
                        "Игра: {} | Фаза: {} | Тик: {} | Seed: {}",
                        snap.game, snap.phase, snap.tick, snap.seed
                    ));
                }

                ui.separator();
                if ui.button("Save JSONL").clicked() && !self.timeline.is_empty() {
                    let ts = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis())
                        .unwrap_or(0);
                    let game = self
                        .timeline
                        .current()
                        .map(|s| s.game.as_str())
                        .unwrap_or("capture");
                    let path = PathBuf::from(format!("samples/recordings/{ts}_{game}_viz.jsonl"));
                    match self.timeline.export_jsonl(&path) {
                        Ok(count) => {
                            self.save_message =
                                Some(format!("Сохранено {count} тиков -> {}", path.display()));
                        }
                        Err(err) => {
                            self.save_message = Some(format!("Ошибка сохранения: {err}"));
                        }
                    }
                }
                ui.label("Local:");
                ui.add(egui::TextEdit::singleline(&mut self.local_rest_url).desired_width(150.0));
                if ui.button("Fork to Local").clicked()
                    && let Some(snap) = self.timeline.current().cloned()
                {
                    let endpoint = format!(
                        "{}/api/v1/admin/restore",
                        self.local_rest_url.trim_end_matches('/')
                    );
                    let payload = serde_json::json!({
                        "world_state": snap.world_state,
                        "tick": snap.tick,
                        "seed": snap.seed,
                        "auto_start": true
                    });
                    match reqwest::blocking::Client::new()
                        .post(&endpoint)
                        .json(&payload)
                        .send()
                    {
                        Ok(resp) if resp.status().is_success() => {
                            self.save_message =
                                Some(format!("Fork тика {} -> {endpoint} OK", snap.tick));
                        }
                        Ok(resp) => {
                            self.save_message = Some(format!("Fork ошибка HTTP {}", resp.status()));
                        }
                        Err(err) => {
                            self.save_message = Some(format!("Fork ошибка: {err}"));
                        }
                    }
                }
                if let Some(msg) = &self.save_message {
                    ui.label(msg);
                }
            });
        });

        // Центральная сцена: мир или честный NO SIGNAL
        egui::CentralPanel::default().show(ui, |ui| {
            let (rect, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::drag());
            let host_label = self.profiles[self.active_host_idx].kind.label();
            let world_filter = self.effective_world_filter().to_string();
            let current_snap = self.timeline.current().cloned();

            let own_nav = current_snap.as_ref().is_some_and(|snap| {
                (world_filter == "auto" || snap.game == world_filter)
                    && self.registry.handles_navigation(&snap.game)
            });
            if !own_nav {
                self.camera.handle_input(ui, &response);
            }

            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 0.0, egui::Color32::from_rgb(16, 20, 28));

            match current_snap {
                Some(snap) if world_filter == "auto" || snap.game == world_filter => {
                    self.registry.observe_timeline(
                        &snap.game,
                        self.timeline.frames(),
                        self.timeline.cursor(),
                    );
                    if let Some(target_cam) = self.registry.take_camera_override(&snap.game) {
                        self.camera.center += (target_cam - self.camera.center) * 0.25;
                    }
                    self.registry
                        .render(ui, &painter, rect, &self.camera, &snap);
                }
                Some(snap) => {
                    let reason = format!(
                        "Ожидается мир '{world_filter}', но от источника поступает '{}'",
                        snap.game
                    );
                    render_no_signal(&painter, rect, host_label, &world_filter, &reason);
                }
                None => {
                    let status = self.source.status();
                    let reason = match status {
                        SourceStatus::Connecting => "Ожидание первого снимка от источника...",
                        SourceStatus::Disconnected(ref err) => err.as_str(),
                        _ => "Нет данных для отображения",
                    };
                    render_no_signal(&painter, rect, host_label, &world_filter, reason);
                }
            }
        });

        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    }
}

fn spawn_fs_picker(target: FsPickTarget, slot: PendingFsPick) {
    std::thread::spawn(move || {
        let picked = run_native_fs_dialog(target);
        *slot.lock().expect("fs pick lock") = Some((target, picked));
    });
}

fn run_native_fs_dialog(target: FsPickTarget) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let script = match target {
            FsPickTarget::SampleFile(_) => {
                r#"POSIX path of (choose file with prompt "Выберите JSONL-файл")"#
            }
            FsPickTarget::RecordDir(_) => {
                r#"POSIX path of (choose folder with prompt "Выберите папку для записи JSONL")"#
            }
        };
        let out = std::process::Command::new("osascript")
            .args(["-e", script])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = target;
        None
    }
}

fn render_jsonl_picker(ui: &mut egui::Ui, target_path: &mut String) -> bool {
    let found = scan_jsonl_files(&["logs", "samples/recordings", "tmp"]);
    let mut changed = false;
    let cur_label = Path::new(target_path.as_str())
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Выбрать лог...");
    egui::ComboBox::from_id_salt("jsonl_file_picker")
        .selected_text(cur_label)
        .width(180.0)
        .show_ui(ui, |ui| {
            if found.is_empty() {
                ui.label("Нет .jsonl в logs/, samples/ и tmp/");
            } else {
                for f in found {
                    if ui.selectable_value(target_path, f.clone(), &f).changed() {
                        changed = true;
                    }
                }
            }
        });
    changed
}

fn parse_cli() -> Result<(Option<PathBuf>, String), String> {
    let mut sample_path: Option<PathBuf> = std::env::var_os("ARENA_SAMPLE").map(PathBuf::from);
    let mut ws_url = std::env::var("ARENA_WS_URL")
        .unwrap_or_else(|_| "ws://127.0.0.1:8080/stream/visualizer".to_string());

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--sample" => {
                let val = args
                    .next()
                    .ok_or_else(|| "для --sample требуется путь к .jsonl".to_string())?;
                sample_path = Some(PathBuf::from(val));
            }
            "--ws" => {
                ws_url = args
                    .next()
                    .ok_or_else(|| "для --ws требуется URL".to_string())?;
            }
            "-h" | "--help" => {
                println!(
                    "Использование: arena-visualizer [--ws ws://127.0.0.1:8080/stream/visualizer | --sample path/to/file.jsonl]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("неизвестный аргумент {other}")),
        }
    }

    Ok((sample_path, ws_url))
}

fn main() -> eframe::Result<()> {
    let (sample_path, ws_url) = match parse_cli() {
        Ok(v) => v,
        Err(err) => {
            eprintln!("Ошибка аргументов: {err}");
            std::process::exit(2);
        }
    };

    let latest_log = scan_jsonl_files(&["logs", "samples/recordings", "tmp"])
        .into_iter()
        .next();
    let sample_str = sample_path
        .as_ref()
        .map(|p| p.display().to_string())
        .or_else(|| latest_log.clone())
        .unwrap_or_else(|| "logs/datsescape/datsescape-bot/dats-escape-test-4.jsonl".to_string());

    let profiles = [
        HostProfile {
            kind: HostKind::LocalWs,
            source_mode: RemoteSourceMode::Http,
            url: ws_url.clone(),
            token: String::new(),
            poll_ms: 200,
            sample_path: String::new(),
            record_to_jsonl: false,
            record_dir: "samples/recordings".to_string(),
            record_filename: String::new(),
        },
        HostProfile {
            kind: HostKind::TestHttp,
            source_mode: RemoteSourceMode::Http,
            url: std::env::var("ARENA_TEST_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:8080/api/v1/state".to_string()),
            token: std::env::var("DATS_TEST_TOKEN").unwrap_or_default(),
            poll_ms: 250,
            sample_path: "tmp/bot_output.jsonl".to_string(),
            record_to_jsonl: false,
            record_dir: "samples/recordings".to_string(),
            record_filename: String::new(),
        },
        HostProfile {
            kind: HostKind::ProdHttp,
            source_mode: RemoteSourceMode::Http,
            url: std::env::var("ARENA_PROD_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:8080/api/v1/state".to_string()),
            token: std::env::var("DATS_PROD_TOKEN").unwrap_or_default(),
            poll_ms: 250,
            sample_path: "tmp/bot_prod_output.jsonl".to_string(),
            record_to_jsonl: false,
            record_dir: "samples/recordings".to_string(),
            record_filename: String::new(),
        },
        HostProfile {
            kind: HostKind::SampleFile,
            source_mode: RemoteSourceMode::JsonlTail,
            url: String::new(),
            token: String::new(),
            poll_ms: 200,
            sample_path: sample_str,
            record_to_jsonl: false,
            record_dir: "samples/recordings".to_string(),
            record_filename: String::new(),
        },
    ];

    let (active_idx, source) = if let Some(path) = sample_path {
        match SampleFileSource::from_file(&path) {
            Ok(s) => (3, ActiveSource::Sample(s)),
            Err(err) => {
                eprintln!("Не удалось загрузить сэмпл: {err}");
                std::process::exit(2);
            }
        }
    } else if let Some(log_file) = latest_log {
        let reg = Arc::new(WorldAdapterRegistry::with_defaults());
        let fallback_game = if log_file.to_lowercase().contains("snake3d") {
            "snake3d"
        } else {
            "datsescape"
        };
        (
            3,
            ActiveSource::Tail(SampleTailSource::connect(log_file, fallback_game, reg)),
        )
    } else {
        (0, ActiveSource::LiveWs(WebSocketSource::connect(ws_url)))
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_maximized(true),
        ..Default::default()
    };

    eframe::run_native(
        "StadCore Mission Control",
        options,
        Box::new(move |_cc| {
            Ok(Box::new(MissionControlApp::new(
                profiles, active_idx, source,
            )))
        }),
    )
}

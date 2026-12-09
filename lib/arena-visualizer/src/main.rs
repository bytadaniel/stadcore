use arena_visualizer::renderer::{Camera2D, render_no_signal, render_world_snapshot};
use arena_visualizer::source::{
    HostKind, HostProfile, HttpPollSource, SampleFileSource, SnapshotEnvelope, SourceStatus,
    StateSource, WebSocketSource,
};
use arena_visualizer::timeline::{TimeMode, TimelineBuffer};
use eframe::egui;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

enum ActiveSource {
    LiveWs(WebSocketSource),
    HttpPoll(HttpPollSource),
    Sample(SampleFileSource),
}

impl ActiveSource {
    fn poll_snapshot(&mut self) -> Option<SnapshotEnvelope> {
        match self {
            ActiveSource::LiveWs(ws) => ws.poll_snapshot(),
            ActiveSource::HttpPoll(http) => http.poll_snapshot(),
            ActiveSource::Sample(sample) => sample.poll_snapshot(),
        }
    }

    fn status(&self) -> SourceStatus {
        match self {
            ActiveSource::LiveWs(ws) => ws.status(),
            ActiveSource::HttpPoll(http) => http.status(),
            ActiveSource::Sample(sample) => sample.status(),
        }
    }
}

struct MissionControlApp {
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
        }
    }

    fn reconnect_active_host(&mut self) {
        let profile = &self.profiles[self.active_host_idx];
        self.timeline.clear();
        self.timeline.set_mode(TimeMode::Live);
        self.camera_initialized_for_game = None;
        self.save_message = None;

        let fallback_game = if self.selected_world == "auto" {
            "datsescape"
        } else {
            self.selected_world.as_str()
        };

        self.source = match profile.kind {
            HostKind::LocalWs => {
                ActiveSource::LiveWs(WebSocketSource::connect(profile.url.clone()))
            }
            HostKind::TestHttp | HostKind::ProdHttp => {
                ActiveSource::HttpPoll(HttpPollSource::connect(
                    profile.url.clone(),
                    profile.token.clone(),
                    profile.poll_ms,
                    fallback_game,
                ))
            }
            HostKind::SampleFile => {
                match SampleFileSource::from_file(PathBuf::from(&profile.sample_path).as_path()) {
                    Ok(s) => {
                        for snap in s.snapshots() {
                            self.timeline.push(snap.clone());
                        }
                        self.timeline.seek(0);
                        ActiveSource::Sample(s)
                    }
                    Err(err) => {
                        self.save_message = Some(format!("Ошибка файла: {err}"));
                        ActiveSource::LiveWs(WebSocketSource::connect("ws://127.0.0.1:0/invalid"))
                    }
                }
            }
        };
    }

    fn adjust_camera_for_game(&mut self, snap: &SnapshotEnvelope) {
        if self.camera_initialized_for_game.as_deref() == Some(snap.game.as_str()) {
            return;
        }
        self.camera_initialized_for_game = Some(snap.game.clone());
        match snap.game.as_str() {
            "grid-demo" => {
                let w = snap.world_state["width"].as_f64().unwrap_or(16.0) as f32;
                let h = snap.world_state["height"].as_f64().unwrap_or(16.0) as f32;
                self.camera.center = egui::Vec2::new(w * 0.5, h * 0.5);
                self.camera.zoom = 28.0;
            }
            "datsmagic-lite" => {
                let w = snap.world_state["width"].as_f64().unwrap_or(1000.0) as f32;
                let h = snap.world_state["height"].as_f64().unwrap_or(1000.0) as f32;
                self.camera.center = egui::Vec2::new(w * 0.5, h * 0.5);
                self.camera.zoom = 0.65;
            }
            _ => {}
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
        } else if let Some(snap) = self.source.poll_snapshot() {
            self.adjust_camera_for_game(&snap);
            self.timeline.push(snap);
        }

        // Верхняя панель Mission Control
        egui::Panel::top("mission_control_hud").show(ui, |ui| {
            // Строка 1: Хост, URL/Токен, Мир, Fullscreen
            ui.horizontal_wrapped(|ui| {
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

                let profile = &mut self.profiles[self.active_host_idx];
                match profile.kind {
                    HostKind::LocalWs => {
                        ui.label("WS:");
                        ui.add(egui::TextEdit::singleline(&mut profile.url).desired_width(240.0));
                    }
                    HostKind::TestHttp | HostKind::ProdHttp => {
                        ui.label("URL:");
                        ui.add(egui::TextEdit::singleline(&mut profile.url).desired_width(220.0));
                        ui.label("Token:");
                        ui.add(
                            egui::TextEdit::singleline(&mut profile.token)
                                .password(true)
                                .desired_width(110.0),
                        );
                        ui.label("Poll(ms):");
                        ui.add(egui::DragValue::new(&mut profile.poll_ms).range(50..=10_000));
                    }
                    HostKind::SampleFile => {
                        ui.label("Файл:");
                        ui.add(
                            egui::TextEdit::singleline(&mut profile.sample_path)
                                .desired_width(260.0),
                        );
                    }
                }

                if ui.button("Подключить").clicked() {
                    self.reconnect_active_host();
                }

                ui.separator();
                ui.strong("Мир:");
                egui::ComboBox::from_id_salt("world_selector")
                    .selected_text(self.effective_world_filter())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.selected_world, "auto".to_string(), "auto");
                        ui.selectable_value(
                            &mut self.selected_world,
                            "datsmagic-lite".to_string(),
                            "datsmagic-lite",
                        );
                        ui.selectable_value(
                            &mut self.selected_world,
                            "grid-demo".to_string(),
                            "grid-demo",
                        );
                        ui.selectable_value(
                            &mut self.selected_world,
                            "datsescape".to_string(),
                            "datsescape",
                        );
                        ui.selectable_value(&mut self.selected_world, "echo".to_string(), "echo");
                        ui.selectable_value(
                            &mut self.selected_world,
                            "custom".to_string(),
                            "custom...",
                        );
                    });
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
            self.camera.handle_input(ui, &response);
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 0.0, egui::Color32::from_rgb(16, 20, 28));

            let host_label = self.profiles[self.active_host_idx].kind.label();
            let world_filter = self.effective_world_filter().to_string();

            match self.timeline.current().cloned() {
                Some(snap) if world_filter == "auto" || snap.game == world_filter => {
                    render_world_snapshot(ui, &painter, rect, &self.camera, &snap);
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

    let sample_str = sample_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "samples/recordings/sample.jsonl".to_string());

    let profiles = [
        HostProfile {
            kind: HostKind::LocalWs,
            url: ws_url.clone(),
            token: String::new(),
            poll_ms: 200,
            sample_path: String::new(),
        },
        HostProfile {
            kind: HostKind::TestHttp,
            url: std::env::var("ARENA_TEST_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:8080/api/v1/state".to_string()),
            token: std::env::var("DATS_TEST_TOKEN").unwrap_or_default(),
            poll_ms: 250,
            sample_path: String::new(),
        },
        HostProfile {
            kind: HostKind::ProdHttp,
            url: std::env::var("ARENA_PROD_URL")
                .unwrap_or_else(|_| "https://games.datsteam.dev/api/v1/state".to_string()),
            token: std::env::var("DATS_PROD_TOKEN").unwrap_or_default(),
            poll_ms: 250,
            sample_path: String::new(),
        },
        HostProfile {
            kind: HostKind::SampleFile,
            url: String::new(),
            token: String::new(),
            poll_ms: 200,
            sample_path: sample_str,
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

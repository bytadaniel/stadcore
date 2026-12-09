use arena_visualizer::renderer::{Camera2D, render_world_snapshot};
use arena_visualizer::source::{
    SampleFileSource, SnapshotEnvelope, SourceStatus, StateSource, WebSocketSource,
};
use eframe::egui;
use std::path::PathBuf;

enum ActiveSource {
    Live(WebSocketSource),
    Sample(SampleFileSource),
}

impl ActiveSource {
    fn poll_snapshot(&mut self) -> Option<SnapshotEnvelope> {
        match self {
            ActiveSource::Live(ws) => ws.poll_snapshot(),
            ActiveSource::Sample(sample) => sample.poll_snapshot(),
        }
    }

    fn status(&self) -> SourceStatus {
        match self {
            ActiveSource::Live(ws) => ws.status(),
            ActiveSource::Sample(sample) => sample.status(),
        }
    }
}

struct VisualizerApp {
    source: ActiveSource,
    latest: Option<SnapshotEnvelope>,
    camera: Camera2D,
    camera_initialized_for_game: Option<String>,
}

impl VisualizerApp {
    fn new(source: ActiveSource) -> Self {
        Self {
            source,
            latest: None,
            camera: Camera2D::default(),
            camera_initialized_for_game: None,
        }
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
}

impl eframe::App for VisualizerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let Some(snap) = self.source.poll_snapshot() {
            self.adjust_camera_for_game(&snap);
            self.latest = Some(snap);
        }

        egui::Panel::top("hud").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                match self.source.status() {
                    SourceStatus::Connecting => {
                        ui.label("WS: подключение...");
                    }
                    SourceStatus::Connected => {
                        ui.colored_label(egui::Color32::GREEN, "WS: подключено");
                    }
                    SourceStatus::Disconnected(err) => {
                        ui.colored_label(egui::Color32::RED, format!("WS: отключено ({err})"));
                    }
                    SourceStatus::Playback { index, total } => {
                        ui.label(format!("Сэмпл: {}/{}", index + 1, total));
                    }
                }

                if let Some(snap) = &self.latest {
                    ui.separator();
                    ui.label(format!("Игра: {}", snap.game));
                    ui.label(format!("Фаза: {}", snap.phase));
                    ui.label(format!("Тик: {}", snap.tick));
                    ui.label(format!("Seed: {}", snap.seed));
                }

                if let ActiveSource::Sample(sample) = &mut self.source {
                    ui.separator();
                    if ui.button("<<").clicked() {
                        sample.step_backward();
                    }
                    let play_label = if sample.is_playing() {
                        "Пауза"
                    } else {
                        "Пуск"
                    };
                    if ui.button(play_label).clicked() {
                        sample.set_playing(!sample.is_playing());
                    }
                    if ui.button(">>").clicked() {
                        sample.step_forward();
                    }
                    let mut idx = sample.current_index();
                    let max_idx = sample.len().saturating_sub(1);
                    if ui.add(egui::Slider::new(&mut idx, 0..=max_idx)).changed() {
                        sample.seek(idx);
                    }
                }
            });
        });

        egui::CentralPanel::default().show(ui, |ui| {
            let (rect, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::drag());
            self.camera.handle_input(ui, &response);
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 0.0, egui::Color32::from_rgb(16, 20, 28));

            if let Some(snap) = &self.latest {
                render_world_snapshot(ui, &painter, rect, &self.camera, snap);
            } else {
                ui.centered_and_justified(|ui| {
                    ui.label("Ожидание снимка состояния мира...");
                });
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

    let source = if let Some(path) = sample_path {
        match SampleFileSource::from_file(&path) {
            Ok(s) => ActiveSource::Sample(s),
            Err(err) => {
                eprintln!("Не удалось загрузить сэмпл: {err}");
                std::process::exit(2);
            }
        }
    } else {
        ActiveSource::Live(WebSocketSource::connect(ws_url))
    };

    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "StadCore Arena Visualizer",
        options,
        Box::new(|_cc| Ok(Box::new(VisualizerApp::new(source)))),
    )
}

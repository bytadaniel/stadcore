//! Источники состояния мира для визуализатора (`WebSocketSource` и `SampleFileSource`).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tungstenite::Message;

/// Снимок состояния арены, совместимый с `ArenaSnapshotEnvelope` сервера.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotEnvelope {
    pub phase: String,
    pub game: String,
    pub seed: String,
    pub tick: u64,
    pub round_elapsed_ms: u64,
    pub world_state: Value,
    #[serde(default)]
    pub summary: Option<Value>,
}

/// Статус источника данных.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceStatus {
    Connecting,
    Connected,
    Disconnected(String),
    Playback { index: usize, total: usize },
}

/// Абстрактный источник снимков состояния для UI.
pub trait StateSource: Send {
    fn poll_snapshot(&mut self) -> Option<SnapshotEnvelope>;
    fn status(&self) -> SourceStatus;
}

/// Живой источник данных по WebSocket (`/stream/visualizer`).
pub struct WebSocketSource {
    latest: Arc<Mutex<Option<SnapshotEnvelope>>>,
    status: Arc<Mutex<SourceStatus>>,
}

impl WebSocketSource {
    pub fn connect(url: impl Into<String>) -> Self {
        let url = url.into();
        let latest = Arc::new(Mutex::new(None));
        let status = Arc::new(Mutex::new(SourceStatus::Connecting));

        let latest_bg = Arc::clone(&latest);
        let status_bg = Arc::clone(&status);

        thread::spawn(move || {
            loop {
                *status_bg.lock().expect("status lock") = SourceStatus::Connecting;
                match tungstenite::connect(&url) {
                    Ok((mut socket, _)) => {
                        *status_bg.lock().expect("status lock") = SourceStatus::Connected;
                        loop {
                            match socket.read() {
                                Ok(Message::Text(text)) => {
                                    if let Ok(env) = serde_json::from_str::<SnapshotEnvelope>(&text)
                                    {
                                        *latest_bg.lock().expect("latest lock") = Some(env);
                                    }
                                }
                                Ok(Message::Close(_)) => {
                                    *status_bg.lock().expect("status lock") =
                                        SourceStatus::Disconnected(
                                            "сервер закрыл соединение".into(),
                                        );
                                    break;
                                }
                                Ok(_) => {}
                                Err(err) => {
                                    *status_bg.lock().expect("status lock") =
                                        SourceStatus::Disconnected(err.to_string());
                                    break;
                                }
                            }
                        }
                    }
                    Err(err) => {
                        *status_bg.lock().expect("status lock") =
                            SourceStatus::Disconnected(err.to_string());
                    }
                }
                thread::sleep(Duration::from_secs(1));
            }
        });

        Self { latest, status }
    }
}

impl StateSource for WebSocketSource {
    fn poll_snapshot(&mut self) -> Option<SnapshotEnvelope> {
        self.latest.lock().expect("latest lock").clone()
    }

    fn status(&self) -> SourceStatus {
        self.status.lock().expect("status lock").clone()
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum SampleLine {
    Meta { tick_ms: u64 },
    Tick { snapshot: SnapshotEnvelope },
    Summary {},
}

/// Оффлайн-источник данных из JSONL-файла сэмпла (`samples/`).
pub struct SampleFileSource {
    snapshots: Vec<SnapshotEnvelope>,
    tick_ms: u64,
    index: usize,
    playing: bool,
    last_advance: Instant,
}

impl SampleFileSource {
    /// Загружает JSONL-сэмпл с диска.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let file =
            File::open(path).map_err(|e| format!("не удалось открыть {}: {e}", path.display()))?;
        let reader = BufReader::new(file);

        let mut tick_ms = 200_u64;
        let mut snapshots = Vec::new();

        for (idx, line_res) in reader.lines().enumerate() {
            let line = line_res.map_err(|e| format!("ошибка чтения строки {}: {e}", idx + 1))?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let parsed: SampleLine = serde_json::from_str(trimmed)
                .map_err(|e| format!("ошибка JSON в строке {}: {e}", idx + 1))?;
            match parsed {
                SampleLine::Meta { tick_ms: ms } => tick_ms = ms.max(10),
                SampleLine::Tick { snapshot } => snapshots.push(snapshot),
                SampleLine::Summary {} => {}
            }
        }

        if snapshots.is_empty() {
            return Err("в сэмпле нет ни одного тика".to_string());
        }

        Ok(Self {
            snapshots,
            tick_ms,
            index: 0,
            playing: true,
            last_advance: Instant::now(),
        })
    }

    pub fn len(&self) -> usize {
        self.snapshots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.snapshots.is_empty()
    }

    pub fn current_index(&self) -> usize {
        self.index
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
        self.last_advance = Instant::now();
    }

    pub fn seek(&mut self, index: usize) {
        if !self.snapshots.is_empty() {
            self.index = index.min(self.snapshots.len() - 1);
            self.last_advance = Instant::now();
        }
    }

    pub fn step_forward(&mut self) {
        if !self.snapshots.is_empty() {
            self.index = (self.index + 1) % self.snapshots.len();
            self.last_advance = Instant::now();
        }
    }

    pub fn step_backward(&mut self) {
        if !self.snapshots.is_empty() {
            self.index = if self.index == 0 {
                self.snapshots.len() - 1
            } else {
                self.index - 1
            };
            self.last_advance = Instant::now();
        }
    }
}

impl StateSource for SampleFileSource {
    fn poll_snapshot(&mut self) -> Option<SnapshotEnvelope> {
        if self.playing
            && self.snapshots.len() > 1
            && self.last_advance.elapsed() >= Duration::from_millis(self.tick_ms)
        {
            self.index = (self.index + 1) % self.snapshots.len();
            self.last_advance = Instant::now();
        }
        self.snapshots.get(self.index).cloned()
    }

    fn status(&self) -> SourceStatus {
        SourceStatus::Playback {
            index: self.index,
            total: self.snapshots.len(),
        }
    }
}

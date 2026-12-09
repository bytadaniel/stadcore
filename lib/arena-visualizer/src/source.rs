//! Источники состояния мира для визуализатора (`WebSocketSource`, `HttpPollSource`, `SampleFileSource`).

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tungstenite::Message;

/// Снимок состояния арены, совместимый с `ArenaSnapshotEnvelope` сервера.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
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

/// Тип подключаемого хоста / источника данных.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKind {
    LocalWs,
    TestHttp,
    ProdHttp,
    SampleFile,
}

impl HostKind {
    pub fn label(self) -> &'static str {
        match self {
            HostKind::LocalWs => "Local (WS)",
            HostKind::TestHttp => "Test (HTTP)",
            HostKind::ProdHttp => "Prod (HTTP)",
            HostKind::SampleFile => "File (JSONL)",
        }
    }
}

/// Профиль подключения к хосту.
#[derive(Debug, Clone)]
pub struct HostProfile {
    pub kind: HostKind,
    pub url: String,
    pub token: String,
    pub poll_ms: u64,
    pub sample_path: String,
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

/// Нормализует ответ локального сервера (`SnapshotEnvelope`) или сырой JSON внешнего Test/Prod API.
pub fn normalize_json_to_envelope(
    raw: Value,
    fallback_game: &str,
    fallback_tick: u64,
) -> Result<SnapshotEnvelope, String> {
    if raw.get("world_state").is_some() && raw.get("game").is_some() {
        return serde_json::from_value::<SnapshotEnvelope>(raw)
            .map_err(|e| format!("некорректный ArenaSnapshotEnvelope: {e}"));
    }

    if !raw.is_object() {
        return Err("ожидался JSON-объект состояния мира".to_string());
    }

    let tick = raw
        .get("tick")
        .and_then(Value::as_u64)
        .unwrap_or(fallback_tick);
    let game = raw
        .get("game")
        .and_then(Value::as_str)
        .unwrap_or(fallback_game)
        .to_string();
    let phase = raw
        .get("phase")
        .and_then(Value::as_str)
        .unwrap_or("running")
        .to_string();
    let seed = raw
        .get("seed")
        .and_then(Value::as_str)
        .unwrap_or("remote")
        .to_string();

    Ok(SnapshotEnvelope {
        phase,
        game,
        seed,
        tick,
        round_elapsed_ms: 0,
        world_state: raw,
        summary: None,
    })
}

/// Живой источник данных по WebSocket (`/stream/visualizer`).
pub struct WebSocketSource {
    latest: Arc<Mutex<Option<SnapshotEnvelope>>>,
    status: Arc<Mutex<SourceStatus>>,
    stop_flag: Arc<AtomicBool>,
}

impl WebSocketSource {
    pub fn connect(url: impl Into<String>) -> Self {
        let url = url.into();
        let latest = Arc::new(Mutex::new(None));
        let status = Arc::new(Mutex::new(SourceStatus::Connecting));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let latest_bg = Arc::clone(&latest);
        let status_bg = Arc::clone(&status);
        let stop_bg = Arc::clone(&stop_flag);

        thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                *status_bg.lock().expect("status lock") = SourceStatus::Connecting;
                match tungstenite::connect(&url) {
                    Ok((mut socket, _)) => {
                        *status_bg.lock().expect("status lock") = SourceStatus::Connected;
                        while !stop_bg.load(Ordering::Relaxed) {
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
                if stop_bg.load(Ordering::Relaxed) {
                    break;
                }
                thread::sleep(Duration::from_secs(1));
            }
        });

        Self {
            latest,
            status,
            stop_flag,
        }
    }
}

impl Drop for WebSocketSource {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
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

/// Источник данных через HTTP polling (для `Test` и `Prod` сред без WS-стрима).
pub struct HttpPollSource {
    latest: Arc<Mutex<Option<SnapshotEnvelope>>>,
    status: Arc<Mutex<SourceStatus>>,
    stop_flag: Arc<AtomicBool>,
}

impl HttpPollSource {
    pub fn connect(
        url: impl Into<String>,
        token: impl Into<String>,
        poll_ms: u64,
        fallback_game: impl Into<String>,
    ) -> Self {
        let url = url.into();
        let token = token.into();
        let fallback_game = fallback_game.into();
        let poll_duration = Duration::from_millis(poll_ms.max(50));

        let latest = Arc::new(Mutex::new(None));
        let status = Arc::new(Mutex::new(SourceStatus::Connecting));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let latest_bg = Arc::clone(&latest);
        let status_bg = Arc::clone(&status);
        let stop_bg = Arc::clone(&stop_flag);

        thread::spawn(move || {
            let client = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(3))
                .build()
                .unwrap_or_else(|_| reqwest::blocking::Client::new());

            let mut local_tick = 0_u64;
            while !stop_bg.load(Ordering::Relaxed) {
                let mut req = client.get(&url).header("Accept-Encoding", "gzip");
                if !token.trim().is_empty() {
                    req = req.header("X-Auth-Token", token.trim());
                }

                match req.send() {
                    Ok(resp) if resp.status().is_success() => {
                        let is_gzip = resp
                            .headers()
                            .get(reqwest::header::CONTENT_ENCODING)
                            .and_then(|v| v.to_str().ok())
                            .is_some_and(|v| v.contains("gzip"));

                        let parsed = match resp.bytes() {
                            Ok(bytes) => decode_json_bytes(&bytes, is_gzip),
                            Err(err) => Err(err.to_string()),
                        };

                        match parsed.and_then(|val| {
                            local_tick += 1;
                            normalize_json_to_envelope(val, &fallback_game, local_tick)
                        }) {
                            Ok(env) => {
                                *latest_bg.lock().expect("latest lock") = Some(env);
                                *status_bg.lock().expect("status lock") = SourceStatus::Connected;
                            }
                            Err(err) => {
                                *status_bg.lock().expect("status lock") =
                                    SourceStatus::Disconnected(err);
                            }
                        }
                    }
                    Ok(resp) => {
                        *status_bg.lock().expect("status lock") =
                            SourceStatus::Disconnected(format!("HTTP {}", resp.status()));
                    }
                    Err(err) => {
                        *status_bg.lock().expect("status lock") =
                            SourceStatus::Disconnected(err.to_string());
                    }
                }

                thread::sleep(poll_duration);
            }
        });

        Self {
            latest,
            status,
            stop_flag,
        }
    }
}

impl Drop for HttpPollSource {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}

impl StateSource for HttpPollSource {
    fn poll_snapshot(&mut self) -> Option<SnapshotEnvelope> {
        self.latest.lock().expect("latest lock").clone()
    }

    fn status(&self) -> SourceStatus {
        self.status.lock().expect("status lock").clone()
    }
}

fn decode_json_bytes(bytes: &[u8], is_gzip: bool) -> Result<Value, String> {
    if !is_gzip {
        return serde_json::from_slice(bytes).map_err(|e| format!("JSON error: {e}"));
    }
    let mut decoder = GzDecoder::new(bytes);
    let mut out = Vec::new();
    decoder
        .read_to_end(&mut out)
        .map_err(|e| format!("gzip error: {e}"))?;
    serde_json::from_slice(&out).map_err(|e| format!("JSON error: {e}"))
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

    pub fn snapshots(&self) -> &[SnapshotEnvelope] {
        &self.snapshots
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

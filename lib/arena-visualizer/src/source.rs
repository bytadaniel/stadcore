//! Источники состояния мира для визуализатора (`WebSocketSource`, `HttpPollSource`, `SampleFileSource`).

use crate::adapters::{HttpPollMethod, HttpPollSpec, WorldAdapterRegistry};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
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
            HostKind::LocalWs => "Local",
            HostKind::TestHttp => "Test",
            HostKind::ProdHttp => "Prod",
            HostKind::SampleFile => "File",
        }
    }
}

/// Режим получения данных для удалённых сред (`Test` / `Prod`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteSourceMode {
    Http,
    JsonlTail,
}

impl RemoteSourceMode {
    pub fn label(self) -> &'static str {
        match self {
            RemoteSourceMode::Http => "HTTP",
            RemoteSourceMode::JsonlTail => "JSONL",
        }
    }
}

/// Профиль подключения к хосту.
#[derive(Debug, Clone)]
pub struct HostProfile {
    pub kind: HostKind,
    pub source_mode: RemoteSourceMode,
    pub url: String,
    pub token: String,
    pub poll_ms: u64,
    pub sample_path: String,
    pub record_to_jsonl: bool,
    pub record_dir: String,
    pub record_filename: String,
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

/// Нормализует ответ локального сервера (`SnapshotEnvelope`) или сырой JSON внешнего Test/Prod API
/// через реестр адаптеров миров.
pub fn normalize_json_to_envelope(
    raw: Value,
    fallback_game: &str,
    fallback_tick: u64,
) -> Result<SnapshotEnvelope, String> {
    WorldAdapterRegistry::with_defaults().normalize_json(raw, fallback_game, fallback_tick)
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
        Self::connect_with_spec(
            url,
            token,
            poll_ms,
            fallback_game,
            HttpPollSpec::default(),
            Arc::new(WorldAdapterRegistry::with_defaults()),
        )
    }

    pub fn connect_with_spec(
        url: impl Into<String>,
        token: impl Into<String>,
        poll_ms: u64,
        fallback_game: impl Into<String>,
        spec: HttpPollSpec,
        registry: Arc<WorldAdapterRegistry>,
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
                let mut req = match &spec.method {
                    HttpPollMethod::Get => client.get(&url),
                    HttpPollMethod::PostJson(body) => client
                        .post(&url)
                        .header("Content-Type", "application/json")
                        .body(body.clone()),
                };
                req = req.header("Accept-Encoding", "gzip, deflate");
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
                            registry.normalize_json(val, &fallback_game, local_tick)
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
    if !is_gzip || !bytes.starts_with(&[0x1f, 0x8b]) {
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
    /// Загружает JSONL-сэмпл или сырой лог бота из `logs/` с диска.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let file =
            File::open(path).map_err(|e| format!("не удалось открыть {}: {e}", path.display()))?;
        let reader = BufReader::new(file);
        let registry = WorldAdapterRegistry::with_defaults();
        let fallback_game = if path.to_string_lossy().to_lowercase().contains("snake3d") {
            "snake3d"
        } else {
            "datsescape"
        };

        let mut tick_ms = 200_u64;
        let mut snapshots = Vec::new();
        let mut local_tick = 0_u64;

        for (idx, line_res) in reader.lines().enumerate() {
            let line = line_res.map_err(|e| format!("ошибка чтения строки {}: {e}", idx + 1))?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(parsed) = serde_json::from_str::<SampleLine>(trimmed) {
                match parsed {
                    SampleLine::Meta { tick_ms: ms } => tick_ms = ms.max(10),
                    SampleLine::Tick { snapshot } => snapshots.push(snapshot),
                    SampleLine::Summary {} => {}
                }
                continue;
            }
            let val: Value = serde_json::from_str(trimmed)
                .map_err(|e| format!("ошибка JSON в строке {}: {e}", idx + 1))?;
            if matches!(
                val.get("type").and_then(Value::as_str),
                Some("meta" | "summary")
            ) {
                continue;
            }
            local_tick += 1;
            if let Ok(snap) = registry.normalize_json(val, fallback_game, local_tick) {
                snapshots.push(snap);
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

/// Живой источник данных, дочитывающий `.jsonl`-файл по мере записи ботом (`tail -f`).
pub struct SampleTailSource {
    queue: Arc<Mutex<VecDeque<SnapshotEnvelope>>>,
    status: Arc<Mutex<SourceStatus>>,
    stop_flag: Arc<AtomicBool>,
}

impl SampleTailSource {
    pub fn connect(
        path: impl Into<String>,
        fallback_game: impl Into<String>,
        registry: Arc<WorldAdapterRegistry>,
    ) -> Self {
        let path = path.into();
        let fallback_game = fallback_game.into();

        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let status = Arc::new(Mutex::new(SourceStatus::Connecting));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let queue_bg = Arc::clone(&queue);
        let status_bg = Arc::clone(&status);
        let stop_bg = Arc::clone(&stop_flag);

        thread::spawn(move || {
            let mut offset = 0_u64;
            let mut local_tick = 0_u64;
            while !stop_bg.load(Ordering::Relaxed) {
                match File::open(&path) {
                    Ok(mut file) => {
                        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
                        if len < offset {
                            offset = 0;
                        }
                        if len > offset && file.seek(SeekFrom::Start(offset)).is_ok() {
                            let mut reader = BufReader::new(file);
                            let mut line = String::new();
                            let mut parsed_any = false;
                            loop {
                                line.clear();
                                match reader.read_line(&mut line) {
                                    Ok(0) => break,
                                    Ok(n) => {
                                        if !line.ends_with('\n') {
                                            break;
                                        }
                                        offset += n as u64;
                                        let trimmed = line.trim();
                                        if trimmed.is_empty() {
                                            continue;
                                        }
                                        if let Some(snap) = parse_tail_line(
                                            trimmed,
                                            &fallback_game,
                                            &mut local_tick,
                                            &registry,
                                        ) {
                                            queue_bg
                                                .lock()
                                                .expect("tail queue lock")
                                                .push_back(snap);
                                            parsed_any = true;
                                        }
                                    }
                                    Err(err) => {
                                        *status_bg.lock().expect("status lock") =
                                            SourceStatus::Disconnected(err.to_string());
                                        break;
                                    }
                                }
                            }
                            if parsed_any || offset > 0 {
                                *status_bg.lock().expect("status lock") = SourceStatus::Connected;
                            }
                        } else if offset > 0 {
                            *status_bg.lock().expect("status lock") = SourceStatus::Connected;
                        } else {
                            *status_bg.lock().expect("status lock") = SourceStatus::Connecting;
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                        offset = 0;
                        *status_bg.lock().expect("status lock") = SourceStatus::Connecting;
                    }
                    Err(err) => {
                        *status_bg.lock().expect("status lock") =
                            SourceStatus::Disconnected(err.to_string());
                    }
                }
                thread::sleep(Duration::from_millis(80));
            }
        });

        Self {
            queue,
            status,
            stop_flag,
        }
    }
}

fn parse_tail_line(
    trimmed: &str,
    fallback_game: &str,
    local_tick: &mut u64,
    registry: &WorldAdapterRegistry,
) -> Option<SnapshotEnvelope> {
    if let Ok(SampleLine::Tick { snapshot }) = serde_json::from_str::<SampleLine>(trimmed) {
        return Some(snapshot);
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    if matches!(
        val.get("type").and_then(Value::as_str),
        Some("meta" | "summary")
    ) {
        return None;
    }
    *local_tick += 1;
    registry
        .normalize_json(val, fallback_game, *local_tick)
        .ok()
}

impl Drop for SampleTailSource {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}

impl StateSource for SampleTailSource {
    fn poll_snapshot(&mut self) -> Option<SnapshotEnvelope> {
        self.queue.lock().expect("tail queue lock").pop_front()
    }

    fn status(&self) -> SourceStatus {
        self.status.lock().expect("status lock").clone()
    }
}

/// Потоковый live-писатель новых снимков в JSONL-файл (для записи HTTP-поллинга).
pub struct JsonlAppendWriter {
    dir: std::path::PathBuf,
    custom_filename: String,
    host_label: String,
    tick_ms: u64,
    writer: Option<BufWriter<File>>,
    resolved_path: Option<std::path::PathBuf>,
    meta_written: bool,
}

impl JsonlAppendWriter {
    pub fn prepare(dir: &Path, custom_filename: &str, host_label: &str, tick_ms: u64) -> Self {
        Self {
            dir: dir.to_path_buf(),
            custom_filename: custom_filename.trim().to_string(),
            host_label: host_label.trim().to_lowercase(),
            tick_ms: tick_ms.max(50),
            writer: None,
            resolved_path: None,
            meta_written: false,
        }
    }

    fn sanitize_part(raw: &str, fallback: &str) -> String {
        let cleaned: String = raw
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let trimmed = cleaned.trim_matches('_');
        if trimmed.is_empty() {
            fallback.to_string()
        } else {
            trimmed.to_string()
        }
    }

    fn resolve_filename(&self, snap: &SnapshotEnvelope) -> String {
        if !self.custom_filename.is_empty() {
            if self.custom_filename.ends_with(".jsonl") {
                return self.custom_filename.clone();
            }
            return format!("{}.jsonl", self.custom_filename);
        }

        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let game = Self::sanitize_part(&snap.game, "world");
        let seed = Self::sanitize_part(&snap.seed, "arena");
        let host = Self::sanitize_part(&self.host_label, "http");
        format!("{ts}_{game}_{seed}_{host}.jsonl")
    }

    fn ensure_open(&mut self, snap: &SnapshotEnvelope) -> Result<(), String> {
        if self.writer.is_some() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("не удалось создать папку {}: {e}", self.dir.display()))?;
        let path = self.dir.join(self.resolve_filename(snap));
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| format!("не удалось открыть {}: {e}", path.display()))?;
        self.resolved_path = Some(path);
        self.writer = Some(BufWriter::new(file));
        Ok(())
    }

    pub fn write_tick(&mut self, snap: &SnapshotEnvelope) -> Result<(), String> {
        self.ensure_open(snap)?;
        let writer = self.writer.as_mut().expect("writer initialized");
        if !self.meta_written {
            let meta = serde_json::json!({
                "type": "meta",
                "game": snap.game,
                "seed": snap.seed,
                "tick_ms": self.tick_ms,
            });
            writeln!(writer, "{meta}").map_err(|e| e.to_string())?;
            self.meta_written = true;
        }
        let line = serde_json::json!({
            "type": "tick",
            "snapshot": snap,
        });
        writeln!(writer, "{line}").map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())
    }

    pub fn path(&self) -> Option<&Path> {
        self.resolved_path.as_deref()
    }
}

/// Рекурсивно сканирует указанные директории (`logs`, `samples/recordings`, `tmp`)
/// и возвращает `.jsonl`-файлы, отсортированные от самых свежих к старым.
pub fn scan_jsonl_files(roots: &[&str]) -> Vec<String> {
    fn visit(dir: &Path, out: &mut Vec<(std::time::SystemTime, String)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                visit(&p, out);
            } else if p.extension().is_some_and(|e| e == "jsonl") {
                let mtime = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                out.push((mtime, p.display().to_string()));
            }
        }
    }

    let mut found = Vec::new();
    for root in roots {
        visit(Path::new(root), &mut found);
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().map(|(_, p)| p).collect()
}

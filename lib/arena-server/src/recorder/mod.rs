//! Подсистема записи и воспроизведения сэмплов состояния мира (FE-004).
//!
//! Формат JSONL:
//! - первая строка: `{"type":"meta", ...}`
//! - тики: `{"type":"tick", "tick": N, "commands": {...}, "snapshot": {...}}`
//! - завершение: `{"type":"summary", "final_tick": N, "summary": {...}}`

use crate::engine::ArenaSnapshotEnvelope;
use crate::world::PlayerId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;
use tokio::sync::mpsc;
use tracing::{error, info, warn};

/// Одна запись в JSONL-файле сэмпла.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SampleRecord {
    Meta {
        game: String,
        seed: String,
        tick_ms: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        config: Option<Value>,
        started_at_unix_ms: u64,
    },
    Tick {
        tick: u64,
        commands: HashMap<PlayerId, Value>,
        snapshot: ArenaSnapshotEnvelope,
    },
    Summary {
        final_tick: u64,
        summary: Value,
    },
}

/// Ошибки чтения или записи сэмплов.
#[derive(Debug, Error)]
pub enum SampleError {
    #[error("ошибка ввода-вывода: {0}")]
    Io(#[from] std::io::Error),

    #[error("ошибка JSON в строке {line}: {source}")]
    InvalidLine {
        line: usize,
        source: serde_json::Error,
    },

    #[error("файл сэмпла не содержит обязательной мета-записи")]
    MissingMeta,
}

/// Асинхронный писатель сэмплов в JSONL через `tokio::sync::mpsc`.
#[derive(Clone)]
pub struct SampleRecorder {
    tx: mpsc::Sender<SampleRecord>,
    file_path: PathBuf,
}

impl SampleRecorder {
    /// Создаёт файл сэмпла в `dir`, пишет `Meta` и запускает фоновую задачу записи.
    pub fn start(
        dir: &Path,
        game: &str,
        seed: &str,
        tick_ms: u64,
        config: Option<Value>,
    ) -> Result<Self, SampleError> {
        fs::create_dir_all(dir)?;
        let ts_ms = unix_millis();
        let safe_game = sanitize_filename(game);
        let safe_seed = sanitize_filename(seed);
        let file_name = format!("{ts_ms}_{safe_game}_{safe_seed}.jsonl");
        let file_path = dir.join(file_name);

        let file = File::create(&file_path)?;
        let mut writer = BufWriter::new(file);

        let meta = SampleRecord::Meta {
            game: game.to_string(),
            seed: seed.to_string(),
            tick_ms,
            config,
            started_at_unix_ms: ts_ms,
        };
        serde_json::to_writer(&mut writer, &meta)
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
        writer.write_all(b"\n")?;
        writer.flush()?;

        let (tx, mut rx) = mpsc::channel::<SampleRecord>(1024);
        let path_for_log = file_path.clone();

        tokio::spawn(async move {
            while let Some(record) = rx.recv().await {
                if let Err(err) = write_record_line(&mut writer, &record) {
                    error!(path = %path_for_log.display(), error = %err, "Ошибка записи сэмпла");
                }
            }
            if let Err(err) = writer.flush() {
                error!(path = %path_for_log.display(), error = %err, "Ошибка flush сэмпла");
            }
        });

        info!(path = %file_path.display(), "Запись сэмплов активирована");
        Ok(Self { tx, file_path })
    }

    pub fn file_path(&self) -> &Path {
        &self.file_path
    }

    /// Неблокирующая отправка записи в очередь на диск.
    pub fn record_tick(
        &self,
        tick: u64,
        commands: HashMap<PlayerId, Value>,
        snapshot: ArenaSnapshotEnvelope,
    ) {
        let rec = SampleRecord::Tick {
            tick,
            commands,
            snapshot,
        };
        if let Err(err) = self.tx.try_send(rec) {
            warn!(tick, error = %err, "Очередь записи сэмплов переполнена или закрыта");
        }
    }

    /// Отправка финальной сводки раунда.
    pub fn record_summary(&self, final_tick: u64, summary: Value) {
        let rec = SampleRecord::Summary {
            final_tick,
            summary,
        };
        if let Err(err) = self.tx.try_send(rec) {
            warn!(final_tick, error = %err, "Не удалось записать summary сэмпла");
        }
    }
}

fn write_record_line(
    writer: &mut BufWriter<File>,
    record: &SampleRecord,
) -> Result<(), SampleError> {
    serde_json::to_writer(&mut *writer, record)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    Ok(())
}

/// Метаданные загруженного сэмпла.
#[derive(Debug, Clone)]
pub struct SampleMeta {
    pub game: String,
    pub seed: String,
    pub tick_ms: u64,
    pub config: Option<Value>,
    pub started_at_unix_ms: u64,
}

/// Загруженный тик из сэмпла.
#[derive(Debug, Clone)]
pub struct SampleTick {
    pub tick: u64,
    pub commands: HashMap<PlayerId, Value>,
    pub snapshot: ArenaSnapshotEnvelope,
}

/// Читатель и валидатор JSONL-сэмплов.
#[derive(Debug, Clone)]
pub struct SampleReader {
    meta: SampleMeta,
    ticks: Vec<SampleTick>,
    summary: Option<Value>,
}

impl SampleReader {
    /// Загружает и валидирует JSONL-файл сэмпла с диска.
    pub fn from_file(path: &Path) -> Result<Self, SampleError> {
        let file = File::open(path)?;
        let reader = BufReader::new(file);

        let mut meta: Option<SampleMeta> = None;
        let mut ticks = Vec::new();
        let mut summary = None;

        for (idx, line_res) in reader.lines().enumerate() {
            let line = line_res?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let record: SampleRecord =
                serde_json::from_str(trimmed).map_err(|source| SampleError::InvalidLine {
                    line: idx + 1,
                    source,
                })?;

            match record {
                SampleRecord::Meta {
                    game,
                    seed,
                    tick_ms,
                    config,
                    started_at_unix_ms,
                } => {
                    meta = Some(SampleMeta {
                        game,
                        seed,
                        tick_ms,
                        config,
                        started_at_unix_ms,
                    });
                }
                SampleRecord::Tick {
                    tick,
                    commands,
                    snapshot,
                } => {
                    ticks.push(SampleTick {
                        tick,
                        commands,
                        snapshot,
                    });
                }
                SampleRecord::Summary { summary: s, .. } => {
                    summary = Some(s);
                }
            }
        }

        let meta = meta.ok_or(SampleError::MissingMeta)?;
        Ok(Self {
            meta,
            ticks,
            summary,
        })
    }

    pub fn meta(&self) -> &SampleMeta {
        &self.meta
    }

    pub fn ticks(&self) -> &[SampleTick] {
        &self.ticks
    }

    pub fn get_tick(&self, index: usize) -> Option<&SampleTick> {
        self.ticks.get(index)
    }

    pub fn summary(&self) -> Option<&Value> {
        self.summary.as_ref()
    }
}

fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn sanitize_filename(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

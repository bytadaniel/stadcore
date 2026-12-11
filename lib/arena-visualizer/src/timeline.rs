//! Буфер истории тиков и режимы времени (`Live` / `Paused` / `Rewind`).

use crate::source::SnapshotEnvelope;
use serde_json::json;
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

/// Режим отображения таймлайна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeMode {
    Live,
    Paused,
    Rewind,
}

/// Кольцевой буфер истории снимков для перемотки ±Δt и экспорта в JSONL.
pub struct TimelineBuffer {
    max_capacity: usize,
    frames: VecDeque<SnapshotEnvelope>,
    cursor: usize,
    mode: TimeMode,
}

impl Default for TimelineBuffer {
    fn default() -> Self {
        Self::new(20_000)
    }
}

impl TimelineBuffer {
    pub fn new(max_capacity: usize) -> Self {
        Self {
            max_capacity: max_capacity.max(1),
            frames: VecDeque::new(),
            cursor: 0,
            mode: TimeMode::Live,
        }
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn frames(&self) -> &VecDeque<SnapshotEnvelope> {
        &self.frames
    }

    pub fn mode(&self) -> TimeMode {
        self.mode
    }

    /// Добавляет новый снимок в историю. Возвращает `true`, если кадр новый (не дубликат).
    pub fn push(&mut self, snap: SnapshotEnvelope) -> bool {
        if let Some(last) = self.frames.back()
            && last.tick == snap.tick
            && last.game == snap.game
            && last.phase == snap.phase
        {
            return false;
        }

        if self.frames.len() >= self.max_capacity {
            self.frames.pop_front();
            if self.cursor > 0 {
                self.cursor -= 1;
            }
        }
        self.frames.push_back(snap);
        if self.mode == TimeMode::Live {
            self.cursor = self.frames.len() - 1;
        }
        true
    }

    /// Возвращает снимок под текущим курсором.
    pub fn current(&self) -> Option<&SnapshotEnvelope> {
        self.frames.get(self.cursor)
    }

    /// Переключает режим времени (`Live` автоматически прыгает на последний тик).
    pub fn set_mode(&mut self, mode: TimeMode) {
        self.mode = mode;
        if mode == TimeMode::Live && !self.frames.is_empty() {
            self.cursor = self.frames.len() - 1;
        }
    }

    /// Перемещает курсор на указанный индекс и переводит таймлайн в `Rewind`.
    pub fn seek(&mut self, index: usize) {
        if self.frames.is_empty() {
            return;
        }
        self.mode = TimeMode::Rewind;
        self.cursor = index.min(self.frames.len() - 1);
    }

    /// Сдвигает курсор на `delta` тиков (`-10`, `-1`, `+1`, `+10`) и включает `Rewind`.
    pub fn step_delta(&mut self, delta: isize) {
        if self.frames.is_empty() {
            return;
        }
        self.mode = TimeMode::Rewind;
        let max_idx = (self.frames.len() - 1) as isize;
        let next = (self.cursor as isize + delta).clamp(0, max_idx);
        self.cursor = next as usize;
    }

    /// Очищает накопленную историю (например, при смене хоста).
    pub fn clear(&mut self) {
        self.frames.clear();
        self.cursor = 0;
    }

    /// Сохраняет накопленный таймлайн в JSONL-файл, совместимый с `SampleFileSource`.
    pub fn export_jsonl(&self, path: &Path) -> Result<usize, String> {
        if self.frames.is_empty() {
            return Err("буфер таймлайна пуст".to_string());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("не удалось создать каталог {}: {e}", parent.display()))?;
        }

        let file = File::create(path)
            .map_err(|e| format!("не удалось создать {}: {e}", path.display()))?;
        let mut writer = BufWriter::new(file);

        let first = &self.frames[0];
        let meta = json!({
            "type": "meta",
            "game": first.game,
            "seed": first.seed,
            "tick_ms": 200,
            "started_at_unix_ms": 0
        });
        serde_json::to_writer(&mut writer, &meta).map_err(|e| e.to_string())?;
        writer.write_all(b"\n").map_err(|e| e.to_string())?;

        for frame in &self.frames {
            let rec = json!({
                "type": "tick",
                "tick": frame.tick,
                "commands": {},
                "snapshot": frame
            });
            serde_json::to_writer(&mut writer, &rec).map_err(|e| e.to_string())?;
            writer.write_all(b"\n").map_err(|e| e.to_string())?;
        }
        writer.flush().map_err(|e| e.to_string())?;
        Ok(self.frames.len())
    }
}

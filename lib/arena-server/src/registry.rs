//! Реестр подключаемых миров (`WorldRegistry`).
//!
//! Позволяет переключать активную механику через `--game <id>`.

use crate::world::{DynWorld, EchoWorld};
use crate::worlds::{DatsEscapeWorld, DatsMagicLiteWorld, GridDemoWorld, Snake3DWorld};
use std::collections::BTreeMap;
use thiserror::Error;

/// Фабрика экземпляра мира.
pub type WorldFactory = fn() -> Box<dyn DynWorld>;

#[derive(Debug, Error)]
pub enum RegistryError {
    #[error("игра с идентификатором {id:?} уже зарегистрирована")]
    DuplicateGame { id: String },

    #[error("неизвестная игра {id:?}. Доступные игры: {available}")]
    UnknownGame { id: String, available: String },
}

/// Реестр доступных реализаций миров.
#[derive(Default)]
pub struct WorldRegistry {
    factories: BTreeMap<String, WorldFactory>,
}

impl WorldRegistry {
    /// Создаёт пустой реестр.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Создаёт стандартный реестр со всеми встроенными мирами.
    pub fn with_builtin_worlds() -> Self {
        let mut registry = Self::empty();
        registry
            .register("echo", || Box::new(EchoWorld::default()))
            .expect("встроенный мир echo не должен дублироваться");
        registry
            .register("grid-demo", || Box::new(GridDemoWorld::default()))
            .expect("встроенный мир grid-demo не должен дублироваться");
        registry
            .register("datsmagic-lite", || Box::new(DatsMagicLiteWorld::default()))
            .expect("встроенный мир datsmagic-lite не должен дублироваться");
        registry
            .register("snake3d", || Box::new(Snake3DWorld::default()))
            .expect("встроенный мир snake3d не должен дублироваться");
        registry
            .register("stadescape", || Box::new(DatsEscapeWorld::default()))
            .expect("встроенный мир stadescape не должен дублироваться");
        registry
    }

    /// Регистрирует новую игру по её строковому идентификатору.
    pub fn register(&mut self, id: &str, factory: WorldFactory) -> Result<(), RegistryError> {
        let normalized = id.trim().to_string();
        if self.factories.contains_key(&normalized) {
            return Err(RegistryError::DuplicateGame { id: normalized });
        }
        self.factories.insert(normalized, factory);
        Ok(())
    }

    /// Создаёт экземпляр мира по идентификатору игры.
    pub fn create(&self, id: &str) -> Result<Box<dyn DynWorld>, RegistryError> {
        let normalized = id.trim();
        let factory = self
            .factories
            .get(normalized)
            .ok_or_else(|| RegistryError::UnknownGame {
                id: normalized.to_string(),
                available: self.list_ids().join(", "),
            })?;
        Ok(factory())
    }

    /// Возвращает отсортированный список доступных идентификаторов игр.
    pub fn list_ids(&self) -> Vec<String> {
        self.factories.keys().cloned().collect()
    }
}

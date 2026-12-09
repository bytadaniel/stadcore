//! Ядро жизненного цикла арены, тактового цикла и буфера команд (FE-002).

pub mod command_buffer;
pub mod loop_runner;
pub mod state;

pub use command_buffer::{CommandError, CommandPolicy, InputCommandBuffer};
pub use loop_runner::{EngineConfig, EngineError, GameEngine};
pub use state::{ArenaPhase, ArenaSnapshotEnvelope};

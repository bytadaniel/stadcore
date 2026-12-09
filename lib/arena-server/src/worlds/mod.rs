//! Реализации подключаемых миров (`grid-demo`, `datsmagic-lite` и будущий `datsescape`).

pub mod datsmagic_lite;
pub mod grid_demo;

pub use datsmagic_lite::DatsMagicLiteWorld;
pub use grid_demo::GridDemoWorld;

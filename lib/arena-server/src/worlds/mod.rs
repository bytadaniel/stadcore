//! Реализации подключаемых миров (`grid-demo`, `datsmagic-lite` и будущий `datsescape`).

pub mod datsescape;
pub mod datsmagic_lite;
pub mod grid_demo;
pub mod snake3d;

pub use datsescape::DatsEscapeWorld;
pub use datsmagic_lite::DatsMagicLiteWorld;
pub use grid_demo::GridDemoWorld;
pub use snake3d::Snake3DWorld;

//! Переиспользуемые математические и детерминированные примитивы.

pub mod rng;
pub mod vector2d;

pub use rng::SeededRng;
pub use vector2d::{Vec2, Vector2D};
pub mod time;

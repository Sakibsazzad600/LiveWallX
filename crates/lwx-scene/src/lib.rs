//! Wallpaper Engine scene support for LiveWallX: reads `scene.pkg`, decodes
//! textures, runs the wallpaper's shaders and simulates particles, text and
//! scripts with OpenGL 3.3.

pub mod assets;
pub mod gpu;
mod js;
pub mod particles;
pub mod render;
pub mod script;
pub mod shader;
pub mod tex;
pub mod text;
pub mod util;

pub use gpu::Quality;
pub use render::{Inputs, Options, SceneRenderer};
pub use script::Media;
pub mod analyze;

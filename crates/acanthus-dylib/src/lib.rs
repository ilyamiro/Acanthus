//! Shared dynamic library bundling the Acanthus engine crates so a host and native `dylib` plugins share one copy of the runtime, registries and thread-locals.
#![deny(missing_docs)]

pub use acanthus_anim as anim;
pub use acanthus_app as app;
pub use acanthus_color as color;
pub use acanthus_core as core;
pub use acanthus_image as image;
pub use acanthus_io as io;
pub use acanthus_markup as markup;
pub use acanthus_render as render;
pub use acanthus_runtime as runtime;
pub use acanthus_scene as scene;
pub use acanthus_services as services;
pub use acanthus_wayland as wayland;
pub use acanthus_widgets as widgets;

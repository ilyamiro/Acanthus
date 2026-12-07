use acanthus::app::PluginRegistrar;
use acanthus::core::{Color, PluginId, Signal, current_plugin};
use acanthus::scene::{Anchors, Node, NodeId, Scene};

fn register(registrar: &mut PluginRegistrar) -> Result<(), String> {
    registrar.register("Badge").map_err(|e| e.to_string())?;
    registrar.register("Ticker").map_err(|e| e.to_string())?;
    registrar.register("ping").map_err(|e| e.to_string())?;
    Ok(())
}

acanthus::plugin!(register);

#[unsafe(no_mangle)]
pub extern "Rust" fn example_drive_signal(signal: &Signal<i32>, delta: i32) -> Option<PluginId> {
    signal.set(signal.get() + delta);
    current_plugin()
}

#[unsafe(no_mangle)]
pub extern "Rust" fn example_build_badge(scene: &mut Scene, parent: NodeId, label: &str) -> NodeId {
    let badge = scene.add(parent, Node::rect().size(96.0, 28.0).radius(8.0).color(Color::hex(0x89b4fa)));
    scene.add(badge, Node::text(label).color(Color::hex(0x11111b)).font_size(13.0).anchors(Anchors::center()));
    badge
}

use acanthus::app::PluginRegistrar;

fn register(registrar: &mut PluginRegistrar) -> Result<(), String> {
    registrar.register("boom").map_err(|e| e.to_string())?;
    registrar.register("abort").map_err(|e| e.to_string())?;
    Ok(())
}

acanthus::plugin!(register);

#[unsafe(no_mangle)]
pub extern "Rust" fn panic_plugin_boom() {
    panic!("intentional plugin panic across dylib boundary");
}

#[unsafe(no_mangle)]
pub extern "Rust" fn panic_plugin_abort() {
    std::process::abort();
}

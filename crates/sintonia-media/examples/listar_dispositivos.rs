//! Lista os dispositivos de captura encontrados (câmeras, Blackmagic, NDI, áudio).
fn main() -> anyhow::Result<()> {
    sintonia_media::init()?;
    let watcher = sintonia_media::DeviceWatcher::start();
    // NDI e alguns drivers anunciam os dispositivos depois de alguns instantes.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    for (d, _) in watcher.devices() {
        println!(
            "{:<11} {:<45} {:<16} {}",
            d.category.label(),
            d.name,
            d.api,
            d.key
        );
    }
    Ok(())
}

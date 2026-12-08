//! Monitores de dispositivos ligando e desligando ao mesmo tempo em várias
//! threads. Os provedores de dispositivos do GStreamer (WASAPI, Media
//! Foundation, V4L2, PulseAudio…) são únicos no processo: vários monitores
//! usam os mesmos objetos. Exige GStreamer.

use std::thread;

use sintonia_media::DeviceWatcher;

#[test]
fn device_watchers_start_and_stop_in_parallel() {
    gst::init().expect("GStreamer");
    let threads: Vec<_> = (0..6)
        .map(|_| {
            thread::spawn(|| {
                for _ in 0..8 {
                    let watcher = DeviceWatcher::start();
                    let _ = watcher.devices();
                    drop(watcher);
                }
            })
        })
        .collect();
    for t in threads {
        t.join()
            .expect("a thread do monitor não pode entrar em pânico");
    }
}

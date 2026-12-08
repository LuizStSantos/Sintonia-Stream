//! Monitores de dispositivos ligando e desligando ao mesmo tempo em várias
//! threads, desligados logo depois de ligar. Os provedores de dispositivos do
//! GStreamer (WASAPI, Media Foundation, V4L2, PulseAudio…) são únicos no
//! processo, e no 1.28 desligar um monitor que ainda está ligando corrompia a
//! memória (ver `DeviceWatcher::start`). Exige GStreamer.

use std::thread;
use std::time::Duration;

use sintonia_media::DeviceWatcher;

#[test]
fn device_watchers_start_and_stop_in_parallel() {
    gst::init().expect("GStreamer");
    // Tempos variados entre ligar e desligar: o perigo era desligar no meio
    // da partida (o GStreamer 1.28 liga os provedores numa thread própria, e
    // alguns levam segundos no Windows).
    const ESPERAS_MS: [u64; 7] = [0, 30, 80, 150, 300, 600, 1000];
    let threads: Vec<_> = (0..8)
        .map(|n| {
            thread::spawn(move || {
                for round in 0..ESPERAS_MS.len() {
                    let watcher = DeviceWatcher::start();
                    thread::sleep(Duration::from_millis(
                        ESPERAS_MS[(n + round) % ESPERAS_MS.len()],
                    ));
                    if (n + round) % 5 == 0 {
                        let _ = watcher.devices();
                    }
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

//! Saídas das placas Blackmagic DeckLink presentes no computador (para escolher
//! o conector de cada saída SDI/HDMI pelo nome, ex.: "DeckLink Duo (2)").

use gst::prelude::*;
use parking_lot::Mutex;
use sintonia_core::sdi::SdiDevice;

/// Saídas achadas na última busca (`None`: ainda não buscou).
static FOUND: Mutex<Option<Vec<SdiDevice>>> = Mutex::new(None);

/// Procura as saídas das placas agora e guarda a lista. Pode levar segundos
/// (liga um monitor de dispositivos): nunca na thread da interface.
pub fn probe_decklink_outputs() -> Vec<SdiDevice> {
    let found = if gst::ElementFactory::find("decklinkvideosink").is_none() {
        Vec::new()
    } else {
        let monitor = gst::DeviceMonitor::new();
        monitor.add_filter(Some("Video/Sink"), None);
        // `devices()` espera o monitor terminar de ligar (no GStreamer 1.28 o
        // `start` é assíncrono); só então ele pode ser desligado com segurança.
        if monitor.start().is_err() {
            Vec::new()
        } else {
            let list: Vec<gst::Device> = monitor.devices().into_iter().collect();
            monitor.stop();
            from_devices(&list)
        }
    };
    *FOUND.lock() = Some(found.clone());
    found
}

/// Saídas da última busca (não espera; `None` enquanto não buscou).
pub fn decklink_outputs() -> Option<Vec<SdiDevice>> {
    FOUND.lock().clone()
}

/// Só as saídas de vídeo das DeckLink, na ordem do sistema. O `device-number`
/// do elemento criado pela lista fica em 0 e a porta vem no `persistent-id`
/// (como nas entradas); sem ele, vale a posição na lista.
fn from_devices(devices: &[gst::Device]) -> Vec<SdiDevice> {
    let mut out = Vec::new();
    for device in devices {
        let Ok(element) = device.create_element(None) else {
            continue;
        };
        let is_decklink = element
            .factory()
            .is_some_and(|f| f.name() == "decklinkvideosink");
        if !is_decklink {
            continue;
        }
        let persistent_id = element
            .has_property("persistent-id")
            .then(|| element.property::<i64>("persistent-id"))
            .filter(|id| *id >= 0);
        let number = u32::try_from(out.len()).unwrap_or(0);
        out.push(SdiDevice {
            name: device.display_name().to_string(),
            persistent_id,
            number,
        });
    }
    out
}

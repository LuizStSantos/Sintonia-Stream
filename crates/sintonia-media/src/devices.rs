//! Descoberta de dispositivos de captura (câmeras, placas, NDI, áudio).
//!
//! Um `gst::DeviceMonitor` fica ligado durante toda a sessão: câmeras
//! plugadas depois e fontes NDI que aparecem na rede entram na lista sozinhas.
//! Cada dispositivo vira um [`CaptureDevice`] neutro (sem GStreamer) para a
//! interface, e o [`DeviceHandle`] guarda o `gst::Device` para abrir a fonte.

use std::collections::HashMap;

use gst::prelude::*;
use sintonia_core::capture::{CaptureDevice, DeviceCategory};

/// Referência opaca a um dispositivo do GStreamer (cria o elemento de origem).
#[derive(Debug, Clone)]
pub struct DeviceHandle(pub(crate) gst::Device);

impl DeviceHandle {
    /// Nome do dispositivo como o sistema o apresenta.
    pub fn name(&self) -> String {
        self.0.display_name().to_string()
    }
}

/// Monitor de dispositivos ligado durante a sessão.
#[derive(Debug)]
pub struct DeviceWatcher {
    monitor: gst::DeviceMonitor,
}

impl DeviceWatcher {
    /// Liga o monitor (pode levar alguns segundos: chame fora da thread da UI).
    pub fn start() -> Self {
        let monitor = gst::DeviceMonitor::new();
        for class in ["Video/Source", "Audio/Source"] {
            if monitor.add_filter(Some(class), None).is_none() {
                tracing::warn!(class, "filtro do monitor de dispositivos recusado");
            }
        }
        if let Err(e) = monitor.start() {
            // Sem provedores (ex.: nenhum plugin de captura): a lista fica vazia.
            tracing::warn!("monitor de dispositivos não iniciou: {e}");
        }
        // No GStreamer 1.28 o `start` só dispara uma thread que liga os
        // provedores; `devices()` espera ela terminar. Sem essa espera, desligar
        // o monitor enquanto ele ainda liga (fechar logo depois de abrir) com um
        // provedor que falha ao ligar libera a mesma lista duas vezes dentro do
        // GStreamer: STATUS_HEAP_CORRUPTION no Windows.
        let found = monitor.devices().len();
        let providers: Vec<String> = monitor
            .providers()
            .iter()
            .map(ToString::to_string)
            .collect();
        tracing::info!(?providers, found, "monitor de dispositivos ligado");
        Self { monitor }
    }

    /// Dispositivos atuais, sem duplicatas, na ordem: câmeras, Blackmagic, NDI, áudio.
    pub fn devices(&self) -> Vec<(CaptureDevice, DeviceHandle)> {
        classify_all(self.monitor.devices().into_iter().collect())
    }
}

impl Drop for DeviceWatcher {
    fn drop(&mut self) {
        self.monitor.stop();
    }
}

/// Classificação de um dispositivo: categoria, nome da API e prioridade da API
/// (menor = preferida quando o mesmo aparelho aparece por mais de uma API).
fn classify(device: &gst::Device) -> Option<(DeviceCategory, &'static str, u8)> {
    let ty = device.type_().name().to_ascii_lowercase();
    let class = device.device_class().to_ascii_lowercase();
    let video = class.contains("video");
    let audio = class.contains("audio");
    if ty.contains("decklink") {
        // O áudio da DeckLink entra como "embutido" na própria entrada de vídeo.
        return video.then_some((DeviceCategory::Blackmagic, "DeckLink", 0));
    }
    if ty.contains("ndi") {
        return Some((DeviceCategory::Ndi, "NDI", 0));
    }
    if ty.contains("uvch264") {
        // Duplica a mesma câmera que o V4L2 já lista.
        return None;
    }
    if video {
        let api = [
            ("mf", "Media Foundation", 0),
            ("avf", "AVFoundation", 0),
            ("v4l2", "V4L2", 0),
            ("pipewire", "PipeWire", 1),
            // Câmeras virtuais antigas (OBS VirtualCam) só existem no DirectShow.
            ("dshow", "DirectShow", 1),
            ("ks", "KS", 2),
        ]
        .into_iter()
        .find(|(k, _, _)| ty.contains(k))
        .map_or(("", 3), |(_, api, prio)| (api, prio));
        return Some((DeviceCategory::Camera, api.0, api.1));
    }
    if audio {
        let api = [
            ("asio", "ASIO", 0),
            ("wasapi", "WASAPI", 1),
            ("osx", "Core Audio", 1),
            ("pulse", "PulseAudio", 1),
            ("pipewire", "PipeWire", 2),
            ("alsa", "ALSA", 3),
            ("directsound", "DirectSound", 4),
            ("dshow", "DirectShow", 4),
            ("oss", "OSS", 5),
        ]
        .into_iter()
        .find(|(k, _, _)| ty.contains(k))
        .map_or(("", 6), |(_, api, prio)| (api, prio));
        return Some((DeviceCategory::Audio, api.0, api.1));
    }
    None
}

fn category_order(c: DeviceCategory) -> u8 {
    match c {
        DeviceCategory::Camera => 0,
        DeviceCategory::Blackmagic => 1,
        DeviceCategory::Ndi => 2,
        DeviceCategory::Audio => 3,
    }
}

struct Candidate {
    device: CaptureDevice,
    handle: DeviceHandle,
    priority: u8,
    /// Mesmo nome na mesma API (duas câmeras iguais): 0, 1, 2...
    occurrence: usize,
}

fn classify_all(devices: Vec<gst::Device>) -> Vec<(CaptureDevice, DeviceHandle)> {
    let mut seen_per_api: HashMap<(String, String), usize> = HashMap::new();
    let mut candidates: Vec<Candidate> = Vec::new();
    for device in devices {
        let Some((category, api, priority)) = classify(&device) else {
            continue;
        };
        let name = device.display_name().to_string();
        let ty = device.type_().name().to_string();
        let occurrence = {
            let n = seen_per_api.entry((ty.clone(), name.clone())).or_insert(0);
            *n += 1;
            *n - 1
        };
        let key = format!("{ty}|{name}|{occurrence}");
        // NDI casa com os dois filtros (vídeo e áudio): não repete.
        if candidates.iter().any(|c| c.device.key == key) {
            continue;
        }
        let display = if occurrence > 0 {
            format!("{name} #{}", occurrence + 1)
        } else {
            name
        };
        let modes = if category == DeviceCategory::Camera {
            device
                .caps()
                .map(|c| crate::camera::modes_from_caps(&c))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        candidates.push(Candidate {
            device: CaptureDevice {
                key,
                name: display,
                category,
                api: api.to_owned(),
                modes,
            },
            handle: DeviceHandle(device),
            priority,
            occurrence,
        });
    }

    // O mesmo aparelho por várias APIs: fica só a preferida.
    let base_name = |c: &Candidate| c.handle.0.display_name().to_string().to_lowercase();
    let mut kept: Vec<&Candidate> = Vec::new();
    for c in &candidates {
        let better = candidates.iter().any(|o| {
            o.device.category == c.device.category
                && o.occurrence == c.occurrence
                && base_name(o) == base_name(c)
                && o.priority < c.priority
        });
        if !better {
            kept.push(c);
        }
    }
    let mut out: Vec<(CaptureDevice, DeviceHandle)> = kept
        .into_iter()
        .map(|c| (c.device.clone(), c.handle.clone()))
        .collect();
    out.sort_by(|(a, _), (b, _)| {
        category_order(a.category)
            .cmp(&category_order(b.category))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

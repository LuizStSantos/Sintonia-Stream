//! Câmeras: os modos que cada uma anuncia (tamanho, fps, codificação), as
//! caps para pedir um modo e a descrição do sinal que está chegando.
//!
//! A escolha do modo (automático ou do operador) é de
//! `sintonia_core::camera::resolve`; aqui só se traduz de/para o GStreamer.

use gst::prelude::*;
use sintonia_core::camera::{CameraCodec, CameraMode, fps_label, size_label};

/// Tamanhos tentados quando a câmera anuncia uma faixa (câmeras virtuais).
const TAMANHOS_COMUNS: [(i32, i32); 8] = [
    (3840, 2160),
    (2560, 1440),
    (1920, 1080),
    (1280, 720),
    (1024, 576),
    (960, 540),
    (854, 480),
    (640, 360),
];
/// Taxas tentadas quando a câmera anuncia uma faixa.
const FPS_COMUNS: [(i32, i32); 7] = [
    (60, 1),
    (60000, 1001),
    (50, 1),
    (30, 1),
    (30000, 1001),
    (25, 1),
    (24, 1),
];

fn codec_of(name: &str) -> Option<CameraCodec> {
    match name {
        "video/x-raw" => Some(CameraCodec::Raw),
        "image/jpeg" => Some(CameraCodec::Mjpeg),
        "video/x-h264" => Some(CameraCodec::H264),
        _ => None,
    }
}

/// Valores inteiros de um campo: fixo, lista ou faixa (com `comuns` dentro dela).
fn ints(s: &gst::StructureRef, field: &str, comuns: &[i32]) -> Vec<i32> {
    let Ok(v) = s.value(field) else {
        return Vec::new();
    };
    if let Ok(n) = v.get::<i32>() {
        return vec![n];
    }
    if let Ok(r) = v.get::<gst::IntRange<i32>>() {
        return comuns
            .iter()
            .copied()
            .filter(|n| (r.min()..=r.max()).contains(n))
            .collect();
    }
    if let Ok(l) = v.get::<gst::List>() {
        return l
            .as_slice()
            .iter()
            .filter_map(|x| x.get::<i32>().ok())
            .collect();
    }
    Vec::new()
}

/// Taxas de quadros de um campo `framerate`: fixa, lista ou faixa.
fn rates(s: &gst::StructureRef) -> Vec<(i32, i32)> {
    let Ok(v) = s.value("framerate") else {
        return Vec::new();
    };
    let frac = |f: gst::Fraction| (f.numer(), f.denom());
    if let Ok(f) = v.get::<gst::Fraction>() {
        return vec![frac(f)];
    }
    if let Ok(l) = v.get::<gst::List>() {
        return l
            .as_slice()
            .iter()
            .filter_map(|x| x.get::<gst::Fraction>().ok())
            .map(frac)
            .collect();
    }
    if let Ok(r) = v.get::<gst::FractionRange>() {
        let (min, max) = (frac(r.min()), frac(r.max()));
        let as_f = |(n, d): (i32, i32)| f64::from(n) / f64::from(d.max(1));
        return FPS_COMUNS
            .iter()
            .copied()
            .filter(|&f| as_f(f) >= as_f(min) - 0.001 && as_f(f) <= as_f(max) + 0.001)
            .collect();
    }
    Vec::new()
}

/// Modos anunciados nas caps de uma câmera, sem repetição, do maior para o menor.
pub(crate) fn modes_from_caps(caps: &gst::Caps) -> Vec<CameraMode> {
    let larguras: Vec<i32> = TAMANHOS_COMUNS.iter().map(|t| t.0).collect();
    let alturas: Vec<i32> = TAMANHOS_COMUNS.iter().map(|t| t.1).collect();
    let mut modes = Vec::new();
    for s in caps.iter() {
        let Some(codec) = codec_of(s.name().as_str()) else {
            continue;
        };
        let (ws, hs) = (ints(s, "width", &larguras), ints(s, "height", &alturas));
        // Faixas: só os pares comuns (1920 com 1080, não 1920 com 360).
        let faixa = s.value("width").is_ok_and(|v| v.get::<i32>().is_err());
        let mut tamanhos: Vec<(i32, i32)> = Vec::new();
        for &w in &ws {
            for &h in &hs {
                if !faixa || TAMANHOS_COMUNS.contains(&(w, h)) {
                    tamanhos.push((w, h));
                }
            }
        }
        for (w, h) in tamanhos {
            for (n, d) in rates(s) {
                let (Ok(width), Ok(height), Ok(fps_num), Ok(fps_den)) = (
                    u32::try_from(w),
                    u32::try_from(h),
                    u32::try_from(n),
                    u32::try_from(d),
                ) else {
                    continue;
                };
                if width == 0 || height == 0 || fps_num == 0 || fps_den == 0 {
                    continue;
                }
                let mode = CameraMode {
                    width,
                    height,
                    fps_num,
                    fps_den,
                    codec,
                };
                if !modes.contains(&mode) {
                    modes.push(mode);
                }
            }
        }
    }
    modes.sort_by(|a, b| {
        let area = |m: &CameraMode| u64::from(m.width) * u64::from(m.height);
        area(b)
            .cmp(&area(a))
            .then(b.fps().total_cmp(&a.fps()))
            .then(a.codec.cmp(&b.codec))
    });
    modes
}

/// Caps que pedem exatamente este modo à câmera. Cru sem fixar o formato de
/// pixel (YUY2, NV12…): a câmera escolhe e o `decodebin` só repassa.
pub(crate) fn caps_for(mode: &CameraMode) -> gst::Caps {
    let name = match mode.codec {
        CameraCodec::Raw => "video/x-raw",
        CameraCodec::Mjpeg => "image/jpeg",
        CameraCodec::H264 => "video/x-h264",
    };
    let (w, h) = (
        i32::try_from(mode.width).unwrap_or(i32::MAX),
        i32::try_from(mode.height).unwrap_or(i32::MAX),
    );
    let (n, d) = (
        i32::try_from(mode.fps_num).unwrap_or(30),
        i32::try_from(mode.fps_den).unwrap_or(1).max(1),
    );
    gst::Caps::builder(name)
        .field("width", w)
        .field("height", h)
        .field("framerate", gst::Fraction::new(n, d))
        .build()
}

/// Nomes de formato que algumas placas anunciam no Windows (KS/DirectShow) e
/// que o GStreamer não conhece, com o nome dele para os mesmos bytes e se as
/// cores são BT.709. A Blackmagic (WDM) manda HD em HDYC: UYVY com BT.709.
fn pixel_alias(format: &str) -> Option<(&'static str, bool)> {
    match format {
        "HDYC" => Some(("UYVY", true)),
        "UYNV" | "Y422" | "2vuy" => Some(("UYVY", false)),
        "YUYV" | "YUNV" | "V422" => Some(("YUY2", false)),
        _ => None,
    }
}

/// As caps com o formato trocado pelo nome do GStreamer (`None` se não precisa).
fn renamed_caps(caps: &gst::CapsRef) -> Option<gst::Caps> {
    let s = caps.structure(0)?;
    if s.name() != "video/x-raw" {
        return None;
    }
    let (format, bt709) = pixel_alias(s.get::<&str>("format").ok()?)?;
    let mut out = caps.to_owned();
    let s = out.make_mut().structure_mut(0)?;
    s.set("format", format);
    if bt709 && !s.has_field("colorimetry") {
        s.set("colorimetry", "bt709");
    }
    Some(out)
}

/// Troca, nas caps que saem de `pad`, os formatos de [`pixel_alias`] pelo nome
/// que o GStreamer conhece. Sem isso nada liga depois da câmera ("Noformat",
/// "not-linked"): a Blackmagic pela aba Câmera não abria.
pub(crate) fn rename_pixel_aliases(pad: &gst::Pad) {
    pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, |_, info| {
        if let Some(gst::PadProbeData::Event(event)) = &mut info.data
            && let gst::EventView::Caps(c) = event.view()
            && let Some(caps) = renamed_caps(c.caps())
        {
            tracing::info!(
                "câmera manda {}; tratado como {caps}",
                c.caps()
                    .structure(0)
                    .and_then(|s| s.get::<&str>("format").ok())
                    .unwrap_or("?")
            );
            *event = gst::event::Caps::new(&caps);
        }
        gst::PadProbeReturn::Ok
    });
}

/// "1920×1080 · 30 fps · MJPEG" a partir das caps negociadas (de qualquer
/// fonte: câmera, placa, NDI, stream, tela). `None` antes de negociar.
pub(crate) fn describe_caps(caps: &gst::Caps) -> Option<String> {
    let s = caps.structure(0)?;
    let w = s.get::<i32>("width").ok()?;
    let h = s.get::<i32>("height").ok()?;
    let mut parts = vec![size_label(u32::try_from(w).ok()?, u32::try_from(h).ok()?)];
    if let Ok(f) = s.get::<gst::Fraction>("framerate")
        && f.numer() > 0
        && let (Ok(n), Ok(d)) = (u32::try_from(f.numer()), u32::try_from(f.denom()))
    {
        parts.push(fps_label(n, d));
    }
    let name = s.name().as_str();
    let codec = match codec_of(name) {
        Some(CameraCodec::Raw) => s
            .get::<&str>("format")
            .map(str::to_owned)
            .unwrap_or_else(|_| "cru".into()),
        Some(c) => c.short().to_owned(),
        None => name.trim_start_matches("video/x-").to_owned(),
    };
    if s.get::<&str>("interlace-mode")
        .is_ok_and(|m| m != "progressive")
    {
        parts.push("entrelaçado".into());
    }
    parts.push(codec);
    Some(parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(text: &str) -> gst::Caps {
        text.parse().expect("caps")
    }

    #[test]
    fn modes_come_from_fixed_values_lists_and_ranges() {
        if crate::init().is_err() {
            return;
        }
        let c = caps(
            "video/x-raw, format=YUY2, width=1920, height=1080, framerate=5/1; \
             video/x-raw, format=YUY2, width=640, height=480, framerate={ 30/1, 15/1 }; \
             image/jpeg, width=1920, height=1080, framerate={ 30/1, 24/1 }; \
             video/x-h264, width=1280, height=720, framerate=30/1; \
             audio/x-raw, rate=48000",
        );
        let modes = modes_from_caps(&c);
        let has = |w, h, f, codec| {
            modes
                .iter()
                .any(|m| m.width == w && m.height == h && m.fps_num == f && m.codec == codec)
        };
        assert!(has(1920, 1080, 30, CameraCodec::Mjpeg));
        assert!(has(1920, 1080, 5, CameraCodec::Raw));
        assert!(has(640, 480, 15, CameraCodec::Raw));
        assert!(has(1280, 720, 30, CameraCodec::H264));
        assert_eq!(modes.len(), 6);
        assert_eq!(
            (modes[0].width, modes[0].fps_num),
            (1920, 30),
            "maior e mais rápido primeiro"
        );

        // Câmera virtual com faixas: os tamanhos e fps comuns dentro delas.
        let c = caps(
            "video/x-raw, format=NV12, width=[ 320, 1920 ], height=[ 240, 1080 ], \
             framerate=[ 1/1, 30/1 ]",
        );
        let modes = modes_from_caps(&c);
        assert!(
            modes
                .iter()
                .any(|m| m.width == 1920 && m.height == 1080 && m.fps_num == 30)
        );
        assert!(modes.iter().all(|m| m.width <= 1920 && m.fps() <= 30.0));
        assert!(!modes.iter().any(|m| m.width == 1920 && m.height == 360));
    }

    #[test]
    fn caps_for_a_mode_and_signal_description() {
        if crate::init().is_err() {
            return;
        }
        let mode = CameraMode {
            width: 1280,
            height: 720,
            fps_num: 30000,
            fps_den: 1001,
            codec: CameraCodec::Mjpeg,
        };
        let c = caps_for(&mode);
        assert_eq!(
            c.to_string(),
            "image/jpeg, width=(int)1280, height=(int)720, framerate=(fraction)30000/1001"
        );
        assert_eq!(
            describe_caps(&c).as_deref(),
            Some("1280×720 · 29,97 fps · MJPEG")
        );
        let raw = caps("video/x-raw, format=YUY2, width=640, height=480, framerate=30/1");
        assert_eq!(
            describe_caps(&raw).as_deref(),
            Some("640×480 · 30 fps · YUY2")
        );
        let interlaced = caps(
            "video/x-raw, format=UYVY, width=1920, height=1080, framerate=30000/1001, \
             interlace-mode=interleaved",
        );
        assert_eq!(
            describe_caps(&interlaced).as_deref(),
            Some("1920×1080 · 29,97 fps · entrelaçado · UYVY")
        );
        assert_eq!(describe_caps(&caps("video/x-raw")), None);
    }

    #[test]
    fn unknown_pixel_names_become_gstreamer_formats() {
        if crate::init().is_err() {
            return;
        }
        let hdyc = caps("video/x-raw, format=HDYC, width=1920, height=1080, framerate=30/1");
        let fixed = renamed_caps(&hdyc).expect("HDYC");
        let s = fixed.structure(0).expect("estrutura");
        assert_eq!(s.get::<&str>("format").ok(), Some("UYVY"));
        assert_eq!(s.get::<&str>("colorimetry").ok(), Some("bt709"));
        assert_eq!(s.get::<i32>("width").ok(), Some(1920));
        let yuyv = caps("video/x-raw, format=YUYV, width=640, height=480");
        let fixed = renamed_caps(&yuyv).expect("YUYV");
        assert_eq!(
            fixed
                .structure(0)
                .and_then(|s| s.get::<&str>("format").ok()),
            Some("YUY2")
        );
        assert!(renamed_caps(&caps("video/x-raw, format=UYVY, width=8, height=8")).is_none());
        assert!(renamed_caps(&caps("image/jpeg, width=8, height=8")).is_none());
    }

    /// Simula a Blackmagic pela aba Câmera no Windows (formato HDYC): sem a
    /// troca do nome nada liga depois do `decodebin`; com ela o vídeo passa.
    #[test]
    fn hdyc_from_a_capture_card_reaches_the_converter() {
        if crate::init().is_err() || gst::ElementFactory::find("capssetter").is_none() {
            return;
        }
        let run = |rename: bool| -> bool {
            let Ok(pipeline) = gst::parse::launch(
                "videotestsrc num-buffers=3 \
                 ! video/x-raw,format=UYVY,width=64,height=36,framerate=30/1 \
                 ! capssetter name=placa caps=\"video/x-raw,format=(string)HDYC\" \
                 ! decodebin name=dec dec. ! queue ! videoconvert \
                 ! video/x-raw,format=RGBA ! fakesink",
            ) else {
                return false;
            };
            let Ok(bin) = pipeline.clone().downcast::<gst::Bin>() else {
                return false;
            };
            if rename && let Some(pad) = bin.by_name("placa").and_then(|e| e.static_pad("src")) {
                rename_pixel_aliases(&pad);
            }
            let bus = pipeline.bus().expect("bus");
            let _ = pipeline.set_state(gst::State::Playing);
            let done = bus.timed_pop_filtered(
                gst::ClockTime::from_seconds(10),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            );
            let _ = pipeline.set_state(gst::State::Null);
            done.is_some_and(|m| m.type_() == gst::MessageType::Eos)
        };
        assert!(
            !run(false),
            "sem a troca, o HDYC não liga (o erro da placa)"
        );
        assert!(run(true), "com a troca, o vídeo chega ao videoconvert");
    }
}

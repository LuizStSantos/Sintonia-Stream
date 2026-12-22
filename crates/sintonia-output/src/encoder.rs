//! Seleção e configuração de encoders H.264/AAC por plataforma.
//!
//! A lista está em ordem de preferência. Encoders de hardware só são usados
//! quando o usuário pede (`EncoderSettings::hardware`); caso contrário o
//! padrão é o x264 (software), que tem o comportamento mais previsível.

use gst::prelude::*;
use sintonia_core::VideoFormat;
use sintonia_core::settings::EncoderSettings;

use crate::error::{OutputError, OutputResult};

/// Descrição de um encoder de vídeo H.264.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoEncoderSpec {
    /// Nome da fábrica GStreamer.
    pub factory: &'static str,
    /// Nome amigável.
    pub label: &'static str,
    pub hardware: bool,
    /// Formato de pixel que o encoder aceita melhor.
    pub input_format: &'static str,
}

const fn hw(factory: &'static str, label: &'static str) -> VideoEncoderSpec {
    VideoEncoderSpec {
        factory,
        label,
        hardware: true,
        input_format: "NV12",
    }
}

/// Encoders conhecidos, em ordem de preferência.
pub const VIDEO_ENCODERS: &[VideoEncoderSpec] = &[
    hw("nvh264enc", "NVIDIA NVENC"),
    hw("nvcudah264enc", "NVIDIA NVENC (CUDA)"),
    hw("nvd3d11h264enc", "NVIDIA NVENC (D3D11)"),
    hw("qsvh264enc", "Intel Quick Sync"),
    hw("amfh264enc", "AMD AMF"),
    hw("vtenc_h264_hw", "Apple VideoToolbox"),
    hw("vtenc_h264", "Apple VideoToolbox"),
    hw("mfh264enc", "Windows Media Foundation"),
    hw("vah264enc", "VA-API"),
    hw("vaapih264enc", "VA-API (legado)"),
    VideoEncoderSpec {
        factory: "x264enc",
        label: "x264 (software)",
        hardware: false,
        // O x264 trabalha em NV12 por dentro: recebe o da placa sem conversão.
        input_format: "NV12",
    },
    VideoEncoderSpec {
        factory: "openh264enc",
        label: "OpenH264 (software)",
        hardware: false,
        input_format: "I420",
    },
];

/// Descrição de um encoder AAC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioEncoderSpec {
    pub factory: &'static str,
    pub label: &'static str,
}

/// Encoders AAC conhecidos, em ordem de preferência.
pub const AUDIO_ENCODERS: &[AudioEncoderSpec] = &[
    AudioEncoderSpec {
        factory: "fdkaacenc",
        label: "FDK AAC",
    },
    AudioEncoderSpec {
        factory: "avenc_aac",
        label: "FFmpeg AAC",
    },
    AudioEncoderSpec {
        factory: "voaacenc",
        label: "VisualOn AAC",
    },
    AudioEncoderSpec {
        factory: "mfaacenc",
        label: "Media Foundation AAC",
    },
    AudioEncoderSpec {
        factory: "atenc",
        label: "Apple AudioToolbox",
    },
    AudioEncoderSpec {
        factory: "faac",
        label: "FAAC",
    },
];

fn installed(factory: &str) -> bool {
    gst::ElementFactory::find(factory).is_some()
}

/// Encoders de vídeo instalados nesta máquina.
pub fn available_video_encoders() -> Vec<VideoEncoderSpec> {
    VIDEO_ENCODERS
        .iter()
        .filter(|e| installed(e.factory))
        .copied()
        .collect()
}

/// Encoders AAC instalados nesta máquina.
pub fn available_audio_encoders() -> Vec<AudioEncoderSpec> {
    AUDIO_ENCODERS
        .iter()
        .filter(|e| installed(e.factory))
        .copied()
        .collect()
}

/// Escolhe o encoder de vídeo. `preferred` (fábrica GStreamer) vence se estiver
/// instalado; senão, com `prefer_hardware`, o primeiro de hardware; senão o
/// primeiro de software (caindo para hardware se não houver).
pub fn select_video_encoder(
    prefer_hardware: bool,
    preferred: Option<&str>,
) -> OutputResult<VideoEncoderSpec> {
    let available = available_video_encoders();
    if let Some(name) = preferred
        && let Some(spec) = available.iter().find(|e| e.factory == name)
    {
        return Ok(*spec);
    }
    let pick = |hardware: bool| available.iter().find(|e| e.hardware == hardware).copied();
    let choice = if prefer_hardware {
        pick(true).or_else(|| pick(false))
    } else {
        pick(false).or_else(|| pick(true))
    };
    choice.ok_or(OutputError::NoVideoEncoder)
}

/// Escolhe o encoder AAC.
pub fn select_audio_encoder() -> OutputResult<AudioEncoderSpec> {
    available_audio_encoders()
        .first()
        .copied()
        .ok_or(OutputError::NoAudioEncoder)
}

/// Define uma propriedade a partir de texto, **se ela existir** no elemento.
/// Diferenças de tipo entre encoders (int/uint/enum) são resolvidas pelo GStreamer.
pub(crate) fn set_prop(element: &gst::Element, name: &str, value: &str) {
    let Some(pspec) = element.find_property(name) else {
        tracing::debug!(element = %element.name(), name, "propriedade inexistente, ignorada");
        return;
    };
    if !pspec.flags().contains(gst::glib::ParamFlags::WRITABLE) {
        return;
    }
    match <gst::glib::Value as gst::prelude::GstValueExt>::deserialize_with_pspec(value, &pspec) {
        Ok(v) => element.set_property_from_value(name, &v),
        Err(e) => tracing::warn!(element = %element.name(), name, value, "valor inválido: {e}"),
    }
}

/// Cria e configura o encoder de vídeo.
pub(crate) fn build_video_encoder(
    spec: VideoEncoderSpec,
    settings: &EncoderSettings,
    format: &VideoFormat,
) -> OutputResult<gst::Element> {
    let enc = gst::ElementFactory::make(spec.factory)
        .build()
        .map_err(|_| OutputError::MissingElement(spec.factory.to_owned()))?;
    let kbps = settings.video_bitrate_kbps.max(100).to_string();
    let bps = (u64::from(settings.video_bitrate_kbps.max(100)) * 1000).to_string();
    let gop = ((format.fps() * f64::from(settings.keyframe_interval_s.max(1))).round() as u32)
        .max(1)
        .to_string();

    match spec.factory {
        "x264enc" => {
            set_prop(&enc, "bitrate", &kbps);
            set_prop(&enc, "speed-preset", settings.preset.x264_name());
            set_prop(&enc, "tune", "zerolatency");
            set_prop(&enc, "key-int-max", &gop);
            set_prop(&enc, "bframes", "0");
        }
        "openh264enc" => {
            set_prop(&enc, "bitrate", &bps);
            set_prop(&enc, "gop-size", &gop);
            set_prop(&enc, "rate-control", "bitrate");
        }
        "vtenc_h264" | "vtenc_h264_hw" => {
            set_prop(&enc, "bitrate", &kbps);
            set_prop(&enc, "max-keyframe-interval", &gop);
            set_prop(&enc, "realtime", "true");
            set_prop(&enc, "allow-frame-reordering", "false");
        }
        "mfh264enc" => {
            set_prop(&enc, "bitrate", &kbps);
            set_prop(&enc, "gop-size", &gop);
            set_prop(&enc, "low-latency", "true");
            set_prop(&enc, "bframes", "0");
        }
        "nvh264enc" | "nvcudah264enc" | "nvd3d11h264enc" => {
            set_prop(&enc, "bitrate", &kbps);
            set_prop(&enc, "gop-size", &gop);
            set_prop(&enc, "bframes", "0");
            set_prop(&enc, "rc-mode", "cbr");
            set_prop(&enc, "zerolatency", "true");
        }
        "qsvh264enc" => {
            set_prop(&enc, "bitrate", &kbps);
            set_prop(&enc, "gop-size", &gop);
            set_prop(&enc, "b-frames", "0");
        }
        "amfh264enc" => {
            set_prop(&enc, "bitrate", &kbps);
            set_prop(&enc, "gop-size", &gop);
            set_prop(&enc, "rate-control", "cbr");
            set_prop(&enc, "usage", "low-latency");
        }
        "vah264enc" => {
            set_prop(&enc, "bitrate", &kbps);
            set_prop(&enc, "key-int-max", &gop);
            set_prop(&enc, "b-frames", "0");
            set_prop(&enc, "rate-control", "cbr");
        }
        "vaapih264enc" => {
            set_prop(&enc, "bitrate", &kbps);
            set_prop(&enc, "keyframe-period", &gop);
            set_prop(&enc, "max-bframes", "0");
            set_prop(&enc, "rate-control", "cbr");
        }
        _ => set_prop(&enc, "bitrate", &kbps),
    }
    Ok(enc)
}

/// Cria e configura o encoder AAC.
pub(crate) fn build_audio_encoder(
    spec: AudioEncoderSpec,
    settings: &EncoderSettings,
) -> OutputResult<gst::Element> {
    let enc = gst::ElementFactory::make(spec.factory)
        .build()
        .map_err(|_| OutputError::MissingElement(spec.factory.to_owned()))?;
    let bps = (u64::from(settings.audio_bitrate_kbps.clamp(32, 512)) * 1000).to_string();
    set_prop(&enc, "bitrate", &bps);
    Ok(enc)
}

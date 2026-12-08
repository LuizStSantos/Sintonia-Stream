//! Testes de integração das saídas (exigem GStreamer + x264/openh264 + AAC).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::settings::{EncoderSettings, RecordingContainer};
use sintonia_core::state::OutputState;
use sintonia_core::{InputId, VideoFormat, VideoFrame};
use sintonia_media::FileInput;
use sintonia_mixer::{Mixer, SourceHandle};
use sintonia_output::{OutputConfig, OutputPipeline, OutputTarget, select_video_encoder};

const FORMAT: VideoFormat = VideoFormat::new(320, 180, 30, 1);

fn encoders_available() -> bool {
    if sintonia_media::init().is_err() {
        return false;
    }
    match (
        select_video_encoder(false, None),
        sintonia_output::select_audio_encoder(),
    ) {
        (Ok(video), Ok(audio)) => {
            eprintln!("encoders: {} + {}", video.factory, audio.factory);
            true
        }
        _ => false,
    }
}

/// Um teste com encoder por vez. No macOS do CI (máquina virtual) o processo
/// às vezes cai com uma asserção do Metal enquanto estes testes rodam juntos;
/// um por vez evita sessões de encoder simultâneas e deixa claro qual falhou.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sintonia-output-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("diretório temporário");
    dir
}

fn wait_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Mixer com uma fonte vermelha e áudio em tom constante no Program.
fn mixer_on_air() -> (Mixer, SourceHandle) {
    let mixer = Mixer::start(FORMAT).expect("mixer");
    let src = SourceHandle::new();
    src.video.publish(Arc::new(VideoFrame::solid(
        FORMAT.width,
        FORMAT.height,
        [200, 30, 30, 255],
    )));
    let id = InputId::next();
    mixer.add_source(id, src.clone());
    mixer.set_preview(Some(id));
    mixer.cut();
    (mixer, src)
}

fn record(container: RecordingContainer) -> anyhow::Result<()> {
    let _vez = one_at_a_time();
    if !encoders_available() {
        eprintln!("encoders indisponíveis: teste ignorado");
        return Ok(());
    }
    let dir = temp_dir(container.extension());
    let path = dir.join(format!("gravacao.{}", container.extension()));
    let (mixer, src) = mixer_on_air();

    // Alimenta áudio continuamente (simula uma entrada tocando).
    let feeding = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let feeder_thread = {
        let feeding = Arc::clone(&feeding);
        let ring = src.audio.clone();
        thread::spawn(move || {
            let block: Vec<f32> = (0..960)
                .flat_map(|i| {
                    let s = (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.3;
                    [s, s]
                })
                .collect();
            while feeding.load(std::sync::atomic::Ordering::Relaxed) {
                ring.lock().push(&block);
                thread::sleep(Duration::from_millis(20));
            }
        })
    };

    let mut output = OutputPipeline::start(&OutputConfig {
        target: OutputTarget::File {
            path: path.clone(),
            container,
            split: None,
        },
        encoder: EncoderSettings {
            video_bitrate_kbps: 1000,
            preset: sintonia_core::settings::EncoderPreset::Ultrafast,
            ..EncoderSettings::default()
        },
        format: FORMAT,
        detail: path.display().to_string(),
    })?;
    let sink_id = mixer.add_sink(output.feeder());
    assert!(wait_until(Duration::from_secs(5), || matches!(
        output.state(),
        OutputState::Running { .. }
    )));
    thread::sleep(Duration::from_millis(1500));
    // Estatísticas: taxa real medida e nenhuma perda.
    let info = output.info();
    assert!(info.bitrate_kbps.is_some_and(|k| k > 0), "{info:?}");
    assert_eq!(info.dropped_frames, 0);
    mixer.remove_sink(sink_id);
    output.stop(Duration::from_secs(5));
    feeding.store(false, std::sync::atomic::Ordering::Relaxed);
    let _ = feeder_thread.join();
    assert_eq!(output.state(), OutputState::Idle);

    let size = std::fs::metadata(&path)?.len();
    assert!(size > 10_000, "arquivo pequeno demais: {size} bytes");

    // Reabre a gravação com a própria entrada de arquivo do Sintonia.
    let input = FileInput::open(&path, FORMAT)?;
    assert!(wait_until(Duration::from_secs(5), || input
        .duration()
        .is_some()
        && input.has_video()
        && input.has_audio()));
    let duration = input.duration().expect("duração");
    assert!(
        duration >= Duration::from_millis(1200) && duration <= Duration::from_millis(2500),
        "duração inesperada: {duration:?}"
    );
    let handle = input.source_handle();
    assert!(wait_until(Duration::from_secs(5), || handle
        .video
        .latest()
        .is_some()));
    let px = handle
        .video
        .latest()
        .and_then(|f| f.pixel(160, 90))
        .expect("pixel");
    assert!(
        px[0] > 150 && px[1] < 80 && px[2] < 80,
        "cor inesperada: {px:?}"
    );

    drop(input);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn split_recording_creates_parts_and_scales() -> anyhow::Result<()> {
    let _vez = one_at_a_time();
    if !encoders_available() || gst::ElementFactory::find("splitmuxsink").is_none() {
        return Ok(());
    }
    let dir = temp_dir("split");
    let path = dir.join("dividida.mkv");
    let (mixer, _src) = mixer_on_air();
    let mut output = OutputPipeline::start(&OutputConfig {
        target: OutputTarget::File {
            path: path.clone(),
            container: RecordingContainer::Mkv,
            split: Some(Duration::from_secs(1)),
        },
        encoder: EncoderSettings {
            video_bitrate_kbps: 800,
            keyframe_interval_s: 1,
            preset: sintonia_core::settings::EncoderPreset::Ultrafast,
            // Projeto 320x180 → saída 160x90.
            output_height: Some(90),
            ..EncoderSettings::default()
        },
        format: FORMAT,
        detail: String::new(),
    })?;
    let sink_id = mixer.add_sink(output.feeder());
    thread::sleep(Duration::from_millis(3500));
    mixer.remove_sink(sink_id);
    output.stop(Duration::from_secs(5));

    let mut parts: Vec<_> = std::fs::read_dir(&dir)?
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("dividida parte "))
        .collect();
    parts.sort();
    assert!(parts.len() >= 2, "partes: {parts:?}");
    assert_eq!(parts[0], "dividida parte 01.mkv");

    let input = FileInput::open(&dir.join(&parts[0]), FORMAT)?;
    assert!(wait_until(Duration::from_secs(5), || input.has_video()));
    drop(input);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn records_mp4() -> anyhow::Result<()> {
    record(RecordingContainer::Mp4)
}

#[test]
fn records_mkv() -> anyhow::Result<()> {
    record(RecordingContainer::Mkv)
}

#[test]
fn rtmp_to_unreachable_server_reports_error() -> anyhow::Result<()> {
    let _vez = one_at_a_time();
    if !encoders_available() || gst::ElementFactory::find("flvmux").is_none() {
        return Ok(());
    }
    let (mixer, _src) = mixer_on_air();
    let mut output = OutputPipeline::start(&OutputConfig {
        target: OutputTarget::Rtmp {
            url: "rtmp://127.0.0.1:1/live/chave-secreta".into(),
        },
        encoder: EncoderSettings::default(),
        format: FORMAT,
        detail: "rtmp://127.0.0.1:1/live".into(),
    })?;
    let sink_id = mixer.add_sink(output.feeder());
    assert!(
        wait_until(Duration::from_secs(10), || matches!(
            output.state(),
            OutputState::Error(_)
        )),
        "esperava erro de conexão, estado: {:?}",
        output.state()
    );
    mixer.remove_sink(sink_id);
    output.stop(Duration::from_secs(2));
    assert!(matches!(output.state(), OutputState::Error(_)));
    Ok(())
}

#[test]
fn empty_rtmp_url_is_rejected() {
    let _vez = one_at_a_time();
    if !encoders_available() {
        return;
    }
    let err = OutputPipeline::start(&OutputConfig {
        target: OutputTarget::Rtmp { url: " ".into() },
        encoder: EncoderSettings::default(),
        format: FORMAT,
        detail: String::new(),
    })
    .unwrap_err();
    assert!(err.to_string().contains("RTMP"));
}

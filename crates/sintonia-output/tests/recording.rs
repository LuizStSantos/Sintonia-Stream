//! Testes de integração das saídas (exigem GStreamer + x264/openh264 + AAC).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use gst::prelude::*;
use sintonia_core::settings::{EncoderSettings, RecordingContainer};
use sintonia_core::state::OutputState;
use sintonia_core::{InputId, VideoFormat, VideoFrame, YuvFormat, YuvFrame, YuvLayout, YuvMatrix};
use sintonia_media::FileInput;
use sintonia_mixer::{Mixer, ProgramSink, ProgramTick, SourceHandle};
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
/// às vezes caía com uma asserção do Metal enquanto estes testes rodavam
/// juntos (origem não identificada: o encoder usado é o x264).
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

/// Cor no centro de cada quadro de um arquivo gravado, com o instante.
fn decoded_colors(path: &std::path::Path) -> anyhow::Result<Vec<(Duration, [u8; 3])>> {
    // O caminho vai como propriedade: no Windows a `\\` viraria escape no texto.
    let pipeline = gst::parse::launch(
        "filesrc name=src ! decodebin ! videoconvert ! video/x-raw,format=RGBA ! appsink name=sink sync=false",
    )?
    .downcast::<gst::Pipeline>()
    .map_err(|_| anyhow::anyhow!("pipeline"))?;
    pipeline
        .by_name("src")
        .ok_or_else(|| anyhow::anyhow!("filesrc"))?
        .set_property("location", path.to_string_lossy().as_ref());
    let sink = pipeline
        .by_name("sink")
        .and_then(|e| e.downcast::<gst_app::AppSink>().ok())
        .ok_or_else(|| anyhow::anyhow!("appsink"))?;
    pipeline.set_state(gst::State::Playing)?;
    let mut colors = Vec::new();
    while let Ok(sample) = sink.pull_sample() {
        let (Some(buffer), Some(caps)) = (sample.buffer(), sample.caps()) else {
            continue;
        };
        let info = gst_video::VideoInfo::from_caps(caps)?;
        let map = buffer.map_readable()?;
        let stride = info.stride()[0] as usize;
        let at = (info.height() as usize / 2) * stride + (info.width() as usize / 2) * 4;
        if let (Some(px), Some(pts)) = (map.get(at..at + 3), buffer.pts()) {
            colors.push((Duration::from_nanos(pts.nseconds()), [px[0], px[1], px[2]]));
        }
    }
    pipeline.set_state(gst::State::Null)?;
    Ok(colors)
}

/// Com o mixer na placa, a gravação recebe NV12 já convertido (sem
/// `videoconvert` de verdade). Começa em RGBA (mixer no processador), passa
/// para NV12 e volta: os caps trocam no meio e o arquivo sai inteiro.
#[test]
fn records_nv12_from_the_gpu_and_switches_back() -> anyhow::Result<()> {
    let _vez = one_at_a_time();
    if !encoders_available() {
        eprintln!("encoders indisponíveis: teste ignorado");
        return Ok(());
    }
    let dir = temp_dir("nv12");
    let path = dir.join("gravacao.mp4");
    let mut output = OutputPipeline::start(&OutputConfig {
        target: OutputTarget::File {
            path: path.clone(),
            container: RecordingContainer::Mp4,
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
    let feeder = output.feeder();
    let nv12 = YuvFormat::new(YuvLayout::Nv12, YuvMatrix::for_height(FORMAT.height));
    assert_eq!(
        feeder.wants_yuv(),
        Some(nv12),
        "saída com encoder pede NV12"
    );
    let solid = |rgb: [u8; 3]| {
        Arc::new(VideoFrame::solid(
            FORMAT.width,
            FORMAT.height,
            [rgb[0], rgb[1], rgb[2], 255],
        ))
    };
    let (red, green, blue) = (
        solid([200, 30, 30]),
        solid([30, 200, 30]),
        solid([30, 30, 200]),
    );
    // Para provar que o NV12 é o que vai para o arquivo, o RGBA do mesmo
    // tique é outra cor (no ar, os dois são a mesma imagem).
    let green_nv12 = Arc::new(YuvFrame::from_rgba(&green, nv12));
    let audio: Arc<[f32]> = Arc::from(vec![0.0f32; 1600 * 2]);
    let start = Instant::now();
    for index in 0..90u64 {
        let (video, yuv) = match index {
            0..30 => (Arc::clone(&red), None),
            30..60 => (Arc::clone(&red), Some(Arc::clone(&green_nv12))),
            _ => (Arc::clone(&blue), None),
        };
        feeder.push(&ProgramTick {
            index,
            pts: FORMAT.pts_of(index),
            duration: FORMAT.frame_duration(),
            video,
            yuv,
            vertical: None,
            audio: Arc::clone(&audio),
        });
        // No ritmo do mixer (a fila descarta o excesso).
        let due = start + FORMAT.pts_of(index + 1);
        thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    assert!(
        matches!(output.state(), OutputState::Running { .. }),
        "{:?}",
        output.state()
    );
    assert_eq!(output.info().dropped_frames, 0);
    output.stop(Duration::from_secs(5));
    assert_eq!(output.state(), OutputState::Idle);

    let colors = decoded_colors(&path)?;
    assert!(colors.len() >= 80, "{} quadros no arquivo", colors.len());
    let near = |px: [u8; 3], want: [u8; 3]| px.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 40);
    for (pts, px) in &colors {
        let ms = pts.as_millis();
        let want = match ms {
            0..900 => [200, 30, 30],
            1100..1900 => [30, 200, 30],
            2100.. => [30, 30, 200],
            _ => continue,
        };
        assert!(near(*px, want), "{ms} ms: {px:?} (esperado {want:?})");
    }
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
    let OutputState::Error(text) = output.state() else {
        panic!("esperava erro, estado: {:?}", output.state());
    };
    // A mensagem vai para a tela e o log: nunca com a chave.
    assert!(!text.contains("chave-secreta"), "chave na mensagem: {text}");
    Ok(())
}

/// Transmissão RTMP de verdade (MediaMTX: `scripts/soak/mediamtx.sh` e
/// `SINTONIA_SOAK_MEDIAMTX=127.0.0.1`): o `flvmux` intercala áudio e vídeo
/// pela ordem do tempo, sem "Got backwards dts!" (o vídeo saía antes do AAC
/// do mesmo instante e cada pacote de áudio chegava "atrasado").
#[test]
fn rtmp_interleaves_audio_and_video_in_order() -> anyhow::Result<()> {
    let _vez = one_at_a_time();
    let Ok(host) = std::env::var("SINTONIA_SOAK_MEDIAMTX") else {
        return Ok(()); // sem servidor de teste
    };
    if !encoders_available() || gst::ElementFactory::find("flvmux").is_none() {
        return Ok(());
    }
    let backwards = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    {
        let backwards = Arc::clone(&backwards);
        gst::log::add_log_function(move |category, _level, _file, _f, _line, _obj, msg| {
            let Some(text) = msg.get() else { return };
            if category.name() == "flvmux" && text.contains("backwards dts") {
                eprintln!("flvmux: {text}");
                backwards.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        });
    }
    let (mixer, _src) = mixer_on_air();
    let mut output = OutputPipeline::start(&OutputConfig {
        target: OutputTarget::Rtmp {
            url: format!("rtmp://{host}:1935/live/ordem-flv"),
        },
        encoder: EncoderSettings::default(),
        format: FORMAT,
        detail: String::new(),
    })?;
    let sink_id = mixer.add_sink(output.feeder());
    assert!(
        wait_until(Duration::from_secs(10), || matches!(
            output.state(),
            OutputState::Running { .. }
        )),
        "a transmissão não entrou no ar: {:?}",
        output.state()
    );
    thread::sleep(Duration::from_secs(6));
    let running = matches!(output.state(), OutputState::Running { .. });
    // No ar (o fim, quando o muxer esvazia tudo de uma vez, não conta).
    let n = backwards.load(std::sync::atomic::Ordering::Relaxed);
    mixer.remove_sink(sink_id);
    output.stop(Duration::from_secs(3));
    assert!(running, "caiu: {:?}", output.state());
    assert_eq!(n, 0, "flvmux recebeu {n} pacotes fora de ordem");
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

//! Testes de integração das entradas ao vivo (exigem GStreamer instalado).

use std::thread;

use gst::prelude::*;
use std::time::{Duration, Instant};

use sintonia_core::VideoFormat;
use sintonia_core::capture::DeviceCategory;
use sintonia_core::state::{InputKind, PlaybackState};
use sintonia_media::{CaptureInput, DeviceWatcher, LiveAudio, LiveSpec, LiveVideo};

const FORMAT: VideoFormat = VideoFormat::new(320, 180, 30, 1);

fn wait_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    false
}

/// Puxa o áudio acumulado em blocos de 10 ms (como o mixer) e devolve o pico.
fn drain_peak(input: &CaptureInput) -> f32 {
    let ring = input.source_handle().audio;
    let mut ring = ring.lock();
    let mut block = vec![0.0f32; 480 * 2];
    let mut peak = 0.0f32;
    // Deixa o colchão anti-jitter (60 ms) no buffer.
    while ring.available_frames() > 480 + 2880 {
        ring.pull(&mut block);
        peak = block.iter().fold(peak, |m, s| m.max(s.abs()));
    }
    peak
}

#[test]
fn generator_delivers_live_video_and_tone() -> anyhow::Result<()> {
    sintonia_media::init()?;
    let input = CaptureInput::open(
        LiveSpec {
            kind: InputKind::Generator,
            title: "Barras".into(),
            device: None,
            video: Some(LiveVideo::ColorBars),
            audio: Some(LiveAudio::Tone),
        },
        FORMAT,
    )?;
    assert!(wait_until(Duration::from_secs(5), || input.state()
        == PlaybackState::Playing));
    assert!(input.has_video() && input.has_audio());
    let handle = input.source_handle();
    assert!(wait_until(Duration::from_secs(3), || handle
        .video
        .latest()
        .is_some()));
    let frame = handle.video.latest().expect("quadro");
    assert_eq!((frame.width(), frame.height()), (320, 180));
    assert!(wait_until(Duration::from_secs(3), || input
        .thumbnail()
        .is_some()));

    // O tom continua chegando (fonte ao vivo não "acaba" nem trava).
    thread::sleep(Duration::from_millis(300));
    let first = drain_peak(&input);
    thread::sleep(Duration::from_millis(500));
    let second = drain_peak(&input);
    // −20 dBFS = 0.1 de pico.
    assert!((0.05..0.2).contains(&first), "pico {first}");
    assert!((0.05..0.2).contains(&second), "pico {second}");
    Ok(())
}

#[test]
fn audio_only_and_video_only_inputs() -> anyhow::Result<()> {
    sintonia_media::init()?;
    let tone = CaptureInput::open(
        LiveSpec {
            kind: InputKind::AudioDevice,
            title: "Tom".into(),
            device: None,
            video: None,
            audio: Some(LiveAudio::Tone),
        },
        FORMAT,
    )?;
    let bars = CaptureInput::open(
        LiveSpec {
            kind: InputKind::Generator,
            title: "Só vídeo".into(),
            device: None,
            video: Some(LiveVideo::ColorBars),
            audio: None,
        },
        FORMAT,
    )?;
    assert!(wait_until(Duration::from_secs(5), || tone.state()
        == PlaybackState::Playing
        && bars.state() == PlaybackState::Playing));
    assert!(tone.has_audio() && !tone.has_video());
    assert!(bars.has_video() && !bars.has_audio());
    Ok(())
}

#[test]
fn rejects_embedded_audio_without_video() {
    sintonia_media::init().expect("gstreamer");
    let r = CaptureInput::open(
        LiveSpec {
            kind: InputKind::AudioDevice,
            title: "x".into(),
            device: None,
            video: None,
            audio: Some(LiveAudio::Embedded),
        },
        FORMAT,
    );
    assert!(r.is_err());
}

/// Com um servidor de áudio (PulseAudio/PipeWire) disponível, os dispositivos de
/// áudio aparecem e um deles abre como entrada. Sem servidor, só confere que a
/// listagem não quebra.
#[test]
fn device_watcher_lists_and_opens_audio_device() -> anyhow::Result<()> {
    sintonia_media::init()?;
    let watcher = DeviceWatcher::start();
    let devices = watcher.devices();
    for (d, _) in &devices {
        assert!(!d.key.is_empty() && !d.name.is_empty());
    }
    let keys: std::collections::HashSet<_> = devices.iter().map(|(d, _)| d.key.clone()).collect();
    assert_eq!(keys.len(), devices.len(), "chaves únicas");
    let Some((dev, handle)) = devices
        .into_iter()
        .find(|(d, _)| d.category == DeviceCategory::Audio)
    else {
        eprintln!("sem dispositivos de áudio neste ambiente: teste parcial");
        return Ok(());
    };
    let input = CaptureInput::open(
        LiveSpec {
            kind: InputKind::AudioDevice,
            title: dev.name.clone(),
            device: Some(dev.describe()),
            video: None,
            audio: Some(LiveAudio::Device(handle)),
        },
        FORMAT,
    )?;
    assert!(wait_until(Duration::from_secs(5), || input.state()
        == PlaybackState::Playing));
    let ring = input.source_handle().audio;
    assert!(wait_until(Duration::from_secs(3), || ring
        .lock()
        .available_frames()
        > 0));
    Ok(())
}

/// Primeiro elemento instalado dentre `names`.
fn first_available(names: &[&'static str]) -> Option<&'static str> {
    names
        .iter()
        .copied()
        .find(|n| gst::ElementFactory::find(n).is_some())
}

/// Recebe um stream SRT em modo ouvinte (como receber do OBS), com vídeo e áudio.
#[test]
fn srt_listener_receives_video_and_audio() -> anyhow::Result<()> {
    sintonia_media::init()?;
    let (Some(venc), Some(aenc)) = (
        first_available(&["x264enc", "openh264enc"]),
        first_available(&["avenc_aac", "voaacenc", "fdkaacenc"]),
    ) else {
        eprintln!("sem encoders H.264/AAC: teste ignorado");
        return Ok(());
    };
    if gst::ElementFactory::find("srtsrc").is_none() {
        eprintln!("sem plugin SRT: teste ignorado");
        return Ok(());
    }
    let port = 20_000 + (std::process::id() % 10_000) as u16;
    let input = CaptureInput::open(
        LiveSpec {
            kind: InputKind::Stream,
            title: "SRT".into(),
            device: None,
            video: Some(LiveVideo::Url(format!(
                "srt://127.0.0.1:{port}?mode=listener"
            ))),
            audio: Some(LiveAudio::Embedded),
        },
        FORMAT,
    )?;
    let venc_opts = if venc == "x264enc" {
        "x264enc tune=zerolatency speed-preset=ultrafast key-int-max=30"
    } else {
        "openh264enc"
    };
    let sender = gst::parse::launch(&format!(
        "videotestsrc is-live=true ! video/x-raw,width=320,height=180,framerate=30/1 ! videoconvert ! {venc_opts} ! h264parse config-interval=-1 ! mpegtsmux name=m alignment=7 ! srtsink uri=srt://127.0.0.1:{port} mode=caller \
         audiotestsrc is-live=true ! audioconvert ! audioresample ! {aenc} ! aacparse ! m."
    ))?;
    sender.set_state(gst::State::Playing)?;
    let handle = input.source_handle();
    let ok = wait_until(Duration::from_secs(15), || {
        handle.video.latest().is_some() && handle.audio.lock().available_frames() > 0
    });
    let _ = sender.set_state(gst::State::Null);
    assert!(
        ok,
        "não chegou vídeo e áudio pelo SRT (estado: {:?})",
        input.state()
    );
    assert!(input.has_video() && input.has_audio());
    Ok(())
}

/// Endereço `file://` passa pelo mesmo caminho dos streams HTTP/HLS (uridecodebin).
#[test]
fn url_input_plays_file_uri() -> anyhow::Result<()> {
    sintonia_media::init()?;
    let dir = std::env::temp_dir().join(format!("sintonia-url-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let clip = dir.join("clipe.mkv");
    sintonia_media::testing::write_test_clip(&clip, Duration::from_secs(2), 320, 240)?;
    let uri = gst::glib::filename_to_uri(&clip, None)?;
    let input = CaptureInput::open(
        LiveSpec {
            kind: InputKind::Stream,
            title: "URL".into(),
            device: None,
            video: Some(LiveVideo::Url(uri.to_string())),
            audio: Some(LiveAudio::Embedded),
        },
        FORMAT,
    )?;
    let handle = input.source_handle();
    assert!(wait_until(Duration::from_secs(5), || handle
        .video
        .latest()
        .is_some()));
    assert!(wait_until(Duration::from_secs(5), || input.has_audio()));
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// Entrada Navegador com o auxiliar de verdade (`SINTONIA_NAVEGADOR` aponta
/// para ele; o CI do navegador compila e define). A página de teste começa
/// azul e muda (a imagem precisa seguir chegando sem som nenhum); o clique a
/// deixa vermelha, muda o título e liga um tom de 440 Hz pelo WebAudio.
/// Sem o auxiliar, confere a mensagem de "não instalado".
#[test]
fn browser_page_brings_picture_sound_and_takes_clicks() -> anyhow::Result<()> {
    use sintonia_core::navegador::{AcaoMouse, Botao, Comando, Inicio, Mouse};
    use sintonia_media::BrowserSpec;

    sintonia_media::init().expect("gstreamer");
    if !sintonia_media::browser::available() {
        eprintln!("(sem o auxiliar do navegador: defina SINTONIA_NAVEGADOR para testar)");
        return Ok(());
    }
    let dir = std::env::temp_dir().join(format!("sintonia-nav-teste-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let pagina = dir.join("teste.html");
    std::fs::write(
        &pagina,
        "<!doctype html><title>pronto</title><body style='margin:0;background:#0000ff'>\
         <script>addEventListener('mousedown',()=>{document.body.style.background='#ff0000';\
         document.title='clicou';const c=new AudioContext();const o=c.createOscillator();\
         const g=c.createGain();g.gain.value=0.5;o.connect(g).connect(c.destination);\
         o.start()});</script></body>",
    )?;
    let input = CaptureInput::open(
        LiveSpec {
            kind: InputKind::Browser,
            title: "Navegador".into(),
            device: None,
            video: Some(LiveVideo::Browser(BrowserSpec {
                inicio: Inicio {
                    url: format!("file://{}", pagina.display()),
                    largura: 320,
                    altura: 180,
                    fps: 30,
                    transparente: false,
                },
                gpu: false,
            })),
            audio: Some(LiveAudio::Embedded),
        },
        FORMAT,
    )?;
    let handle = input.source_handle();
    let cor_central = |handle: &sintonia_mixer::SourceHandle| {
        handle.video.latest().map(|f| {
            let (w, h) = (f.width() as usize, f.height() as usize);
            let i = (h / 2 * w + w / 2) * 4;
            let px = &f.data()[i..i + 3];
            (px[0], px[1], px[2])
        })
    };
    assert!(
        wait_until(Duration::from_secs(30), || cor_central(&handle)
            .is_some_and(|(r, _, b)| b > 200 && r < 50)),
        "a página azul não chegou (estado: {:?})",
        input.state()
    );
    assert_eq!(input.state(), PlaybackState::Playing);
    assert!(input.has_video() && input.has_audio());
    let estado = input.browser_state().expect("estado do navegador");
    assert_eq!(estado.titulo, "pronto");
    assert!(estado.url.ends_with("teste.html"), "{}", estado.url);

    for acao in [AcaoMouse::Mover, AcaoMouse::Apertar, AcaoMouse::Soltar] {
        assert!(input.browser_send(Comando::Mouse(Mouse {
            acao,
            x: 160,
            y: 90,
            botao: Botao::Esquerdo,
            cliques: 1,
            dx: 0,
            dy: 0,
            mods: 0,
        })));
    }
    assert!(
        wait_until(Duration::from_secs(5), || cor_central(&handle)
            .is_some_and(|(r, _, b)| r > 200 && b < 50)),
        "o clique não chegou à página"
    );
    assert!(wait_until(Duration::from_secs(2), || input
        .browser_state()
        .is_some_and(|e| e.titulo == "clicou")));

    // O clique ligou o tom de 440 Hz (ganho 0,5).
    thread::sleep(Duration::from_millis(800));
    drain_peak(&input);
    thread::sleep(Duration::from_millis(500));
    let pico = drain_peak(&input);
    assert!(
        (0.3..0.7).contains(&pico),
        "o som da página não chegou: pico {pico}"
    );
    drop(input);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

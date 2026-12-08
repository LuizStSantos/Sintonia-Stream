//! Entradas ao vivo pela engine: gerador, áudio de outra entrada e dispositivos.

use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::VideoFormat;
use sintonia_core::capture::{AudioChoice, CaptureRequest, VideoChoice};
use sintonia_core::settings::Settings;
use sintonia_core::state::{InputKind, PlaybackState};
use sintonia_engine::{Engine, EngineError};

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

fn settings() -> Settings {
    let mut s = Settings {
        video: VideoFormat::new(320, 180, 30, 1),
        ..Settings::default()
    };
    s.audio.monitor.enabled = false;
    s
}

fn master_peak(engine: &Engine) -> f32 {
    let l = engine.snapshot().mixer.master_levels;
    l[0].max(l[1])
}

#[test]
fn camera_uses_microphone_audio_only_when_on_air() -> anyhow::Result<()> {
    let engine = Engine::new(settings(), None)?;
    // "Câmera" (barras de cor, sem áudio próprio) e "microfone" (tom de 1 kHz).
    let cam = engine.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::None,
        title: Some("Câmera 1".into()),
    })?;
    let mic = engine.add_capture_input(&CaptureRequest {
        video: None,
        audio: AudioChoice::Tone,
        title: Some("Microfone".into()),
    })?;
    let info = |id| {
        engine
            .inputs()
            .into_iter()
            .find(|i| i.id == id)
            .expect("entrada")
    };
    assert_eq!(info(cam).kind, InputKind::Generator);
    assert!(info(cam).kind.is_live());
    assert!(wait_until(Duration::from_secs(5), || info(cam).state
        == PlaybackState::Playing
        && info(mic).state == PlaybackState::Playing));

    // Microfone sozinho: sempre no master.
    assert!(wait_until(Duration::from_secs(3), || master_peak(&engine) > 0.05));

    // Liga o microfone à câmera: o áudio passa a seguir o vídeo da câmera.
    engine.set_audio_source(cam, Some(mic))?;
    assert_eq!(info(cam).audio_from, Some(mic));
    assert_eq!(info(mic).audio_users, vec![cam]);
    assert!(info(cam).has_audio);
    // Câmera fora do ar → silêncio.
    assert!(wait_until(Duration::from_secs(3), || master_peak(&engine) < 0.001));
    // Câmera no ar → o tom volta (uma vez só, não em dobro).
    engine.set_preview(Some(cam));
    engine.cut();
    assert!(wait_until(Duration::from_secs(3), || master_peak(&engine) > 0.05));
    assert!(
        master_peak(&engine) < 0.15,
        "áudio dobrado: {}",
        master_peak(&engine)
    );

    // Vínculos inválidos.
    assert!(matches!(
        engine.set_audio_source(cam, Some(cam)),
        Err(EngineError::InvalidCapture(_))
    ));
    // O microfone já é usado: não pode usar o áudio de outra entrada.
    assert!(matches!(
        engine.set_audio_source(mic, Some(cam)),
        Err(EngineError::InvalidCapture(_))
    ));

    // Duas câmeras com o mesmo microfone: trocar entre elas não corta o som.
    let other = engine.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::None,
        title: Some("Câmera 2".into()),
    })?;
    engine.set_audio_source(other, Some(mic))?;
    assert_eq!(info(mic).audio_users, vec![cam, other]);
    engine.set_preview(Some(other));
    engine.cut();
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(30));
        assert!(master_peak(&engine) > 0.05, "o som caiu na troca de câmera");
    }
    assert!(master_peak(&engine) < 0.15, "áudio dobrado");

    // Remover o microfone desfaz o vínculo.
    engine.remove_input(mic)?;
    assert_eq!(info(cam).audio_from, None);
    assert!(!info(cam).has_audio);
    Ok(())
}

/// NDI com o som da placa de captura: o som pode vir de uma entrada que
/// também tem vídeo. Ele sai uma vez só quando qualquer uma das duas está no
/// ar, e fica mudo quando nenhuma está.
#[test]
fn video_input_uses_sound_of_another_video_input() -> anyhow::Result<()> {
    let engine = Engine::new(settings(), None)?;
    let placa = engine.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::Tone,
        title: Some("Placa de captura".into()),
    })?;
    let ndi = engine.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::None,
        title: Some("NDI".into()),
    })?;
    let info = |id| {
        engine
            .inputs()
            .into_iter()
            .find(|i| i.id == id)
            .expect("entrada")
    };
    assert!(wait_until(Duration::from_secs(5), || info(placa).has_audio
        && info(ndi).state == PlaybackState::Playing));

    engine.set_audio_source(ndi, Some(placa))?;
    assert_eq!(info(ndi).audio_from, Some(placa));
    assert_eq!(info(placa).audio_users, vec![ndi]);
    assert!(info(ndi).has_audio);
    // Nenhuma das duas no ar: silêncio.
    assert!(wait_until(Duration::from_secs(3), || master_peak(&engine) < 0.001));
    // O NDI no ar leva o som da placa (uma vez só).
    engine.set_preview(Some(ndi));
    engine.cut();
    assert!(wait_until(Duration::from_secs(3), || master_peak(&engine) > 0.05));
    assert!(master_peak(&engine) < 0.15, "áudio dobrado");
    // A própria placa no ar também.
    engine.set_preview(Some(placa));
    engine.cut();
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(30));
        assert!(master_peak(&engine) > 0.05, "o som caiu na troca");
    }
    // A placa dá o som: ela não pode usar o de outra.
    assert!(matches!(
        engine.set_audio_source(placa, Some(ndi)),
        Err(EngineError::InvalidCapture(_))
    ));
    engine.set_audio_source(ndi, None)?;
    assert_eq!(info(ndi).audio_from, None);
    assert!(info(placa).audio_users.is_empty());
    Ok(())
}

#[test]
fn camera_request_can_link_existing_input_directly() -> anyhow::Result<()> {
    let engine = Engine::new(settings(), None)?;
    let mic = engine.add_capture_input(&CaptureRequest {
        video: None,
        audio: AudioChoice::Tone,
        title: None,
    })?;
    let cam = engine.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::Input(mic),
        title: None,
    })?;
    let inputs = engine.inputs();
    let cam_info = inputs.iter().find(|i| i.id == cam).expect("câmera");
    assert_eq!(cam_info.audio_from, Some(mic));
    assert_eq!(cam_info.title, "Barras de cor");
    Ok(())
}

#[test]
fn invalid_requests_are_rejected() -> anyhow::Result<()> {
    let engine = Engine::new(settings(), None)?;
    assert!(matches!(
        engine.add_capture_input(&CaptureRequest::default()),
        Err(EngineError::InvalidCapture(_))
    ));
    assert!(matches!(
        engine.add_capture_input(&CaptureRequest {
            video: Some(VideoChoice::Device("não-existe".into())),
            audio: AudioChoice::None,
            title: None,
        }),
        Err(EngineError::DeviceNotFound(_))
    ));
    // A listagem de dispositivos fica pronta sem travar (mesmo sem nenhum aparelho).
    assert!(wait_until(Duration::from_secs(10), || engine.devices_ready()));
    let _ = engine.capture_devices();
    assert!(engine.inputs().is_empty());
    Ok(())
}

#[test]
fn background_open_reports_result_without_blocking() -> anyhow::Result<()> {
    let engine = Engine::new(settings(), None)?;
    let started = Instant::now();
    engine.request_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::Tone,
        title: Some("Gerador".into()),
    })?;
    assert!(
        started.elapsed() < Duration::from_millis(50),
        "o pedido não pode esperar o pipeline"
    );
    let mut results = Vec::new();
    assert!(wait_until(Duration::from_secs(5), || {
        results.extend(engine.take_capture_results());
        !results.is_empty()
    }));
    assert_eq!(engine.capture_pending(), 0);
    let (title, result) = &results[0];
    assert_eq!(title, "Gerador");
    let id = result.clone().map_err(anyhow::Error::msg)?;
    assert_eq!(engine.input_by_number(1), Some(id));
    Ok(())
}

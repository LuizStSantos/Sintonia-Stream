//! Teste ponta a ponta: arquivos reais → mixer → gravação (exige GStreamer).

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::VideoFormat;
use sintonia_core::settings::{
    RecordingContainer, RecordingSettings, STREAM_DESTINATIONS, Settings,
};
use sintonia_core::state::PlaybackState;
use sintonia_engine::{Engine, EngineError};
use sintonia_media::testing;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sintonia-engine-{name}-{}", std::process::id()));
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

fn settings(dir: &std::path::Path) -> Settings {
    let mut recording = RecordingSettings {
        directory: dir.join("gravacoes"),
        container: RecordingContainer::Mkv,
        ..RecordingSettings::default()
    };
    recording.encoder.video_bitrate_kbps = 800;
    let mut s = Settings {
        video: VideoFormat::new(320, 180, 30, 1),
        recording,
        ..Settings::default()
    };
    // Testes não tocam o áudio do computador.
    s.audio.monitor.enabled = false;
    s
}

#[test]
fn produce_record_and_automate() -> anyhow::Result<()> {
    let dir = temp_dir("e2e");
    let clip = dir.join("clipe.mkv");
    let image = dir.join("logo.png");
    // Longo o bastante para não acabar antes do corte: no Windows do CI a
    // gravação demora a começar e um clipe de 3 s chegava ao fim (Ended, não
    // Paused).
    testing::write_test_clip(&clip, Duration::from_secs(10), 320, 240)?;
    testing::write_test_image(&image, 160, 160, "ball")?;

    let engine = Engine::new(settings(&dir), None)?;
    let a = engine.add_file_input(&clip)?;
    let b = engine.add_file_input(&image)?;
    assert_eq!(engine.input_by_number(1), Some(a));
    assert_eq!(engine.input_by_number(2), Some(b));
    assert_eq!(engine.inputs().len(), 2);

    // Preview → Quick Play: o clipe entra no ar e começa a tocar sozinho.
    engine.set_preview(Some(a));
    engine.quick_play();
    assert!(wait_until(Duration::from_secs(3), || engine
        .mixer_status()
        .program
        == Some(a)));
    assert!(wait_until(Duration::from_secs(3), || engine.inputs()[0]
        .state
        == PlaybackState::Playing));

    let path = engine.start_recording()?;
    assert!(wait_until(Duration::from_secs(5), || engine.is_recording()));
    thread::sleep(Duration::from_millis(1200));

    // Corta para a imagem: o clipe sai do ar e é pausado automaticamente.
    engine.set_preview(Some(b));
    engine.cut();
    assert_eq!(engine.mixer_status().program, Some(b));
    assert_eq!(engine.mixer_status().preview, Some(a));
    // Folga para runners lentos (macOS do CI): pausar troca o estado do pipeline.
    assert!(
        wait_until(Duration::from_secs(10), || engine.inputs()[0].state
            == PlaybackState::Paused),
        "o clipe não pausou ao sair do ar: {:?}",
        engine.inputs()[0].state
    );
    thread::sleep(Duration::from_millis(500));

    engine.stop_recording();
    engine.shutdown();
    drop(engine);

    let size = std::fs::metadata(&path)?.len();
    assert!(size > 5_000, "gravação muito pequena: {size}");
    assert_eq!(
        path.extension().and_then(|e| e.to_str()),
        Some("mkv"),
        "{}",
        path.display()
    );
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn streaming_without_destination_is_an_error() -> anyhow::Result<()> {
    let dir = temp_dir("nostream");
    let engine = Engine::new(settings(&dir), None)?;
    assert!(matches!(
        engine.start_streaming(),
        Err(EngineError::NoStreamDestination)
    ));
    assert!(!engine.is_streaming());
    let infos = engine.stream_infos();
    assert_eq!(infos.len(), STREAM_DESTINATIONS);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn removing_input_on_air_goes_black() -> anyhow::Result<()> {
    let dir = temp_dir("remove");
    let image = dir.join("img.png");
    testing::write_test_image(&image, 64, 64, "smpte")?;
    let engine = Engine::new(settings(&dir), None)?;
    let id = engine.add_file_input(&image)?;
    engine.cut_input(id);
    assert_eq!(engine.mixer_status().program, Some(id));
    engine.remove_input(id)?;
    assert_eq!(engine.mixer_status().program, None);
    assert!(engine.inputs().is_empty());
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// Clique na caixa da entrada: Preview (padrão) ou direto ao Output com Cut,
/// Quick Play ou um efeito próprio (configurações da entrada).
#[test]
fn input_click_does_what_the_input_settings_say() -> anyhow::Result<()> {
    use sintonia_core::transition::ClickAction;
    use sintonia_core::{TransitionConfig, TransitionKind};
    let dir = temp_dir("clique");
    let engine = Engine::new(settings(&dir), None)?;
    let mut ids = Vec::new();
    for (i, pattern) in ["smpte", "ball", "snow", "red"].iter().enumerate() {
        let image = dir.join(format!("img{i}.png"));
        testing::write_test_image(&image, 64, 64, pattern)?;
        ids.push(engine.add_file_input(&image)?);
    }
    let (a, b, c, d) = (ids[0], ids[1], ids[2], ids[3]);
    // Padrão: só Preview, nada vai ao ar.
    engine.click_input(a)?;
    let m = engine.mixer_status();
    assert_eq!((m.preview, m.program), (Some(a), None));
    // Cut: no ar na hora.
    engine.set_input_click(b, ClickAction::Cut);
    engine.click_input(b)?;
    assert_eq!(engine.mixer_status().program, Some(b));
    // Quick Play e efeito próprio: entram com transição.
    engine.set_input_click(c, ClickAction::QuickPlay);
    engine.click_input(c)?;
    assert!(wait_until(Duration::from_secs(3), || {
        let m = engine.mixer_status();
        m.program == Some(c) && m.transition.is_none()
    }));
    let wipe = ClickAction::Efeito(TransitionConfig::new(TransitionKind::Wipe, 300));
    engine.set_input_click(d, wipe);
    engine.click_input(d)?;
    assert!(
        engine.mixer_status().transition.is_some(),
        "o efeito começou"
    );
    assert!(wait_until(Duration::from_secs(3), || {
        let m = engine.mixer_status();
        m.program == Some(d) && m.transition.is_none()
    }));
    let clicks: Vec<ClickAction> = engine.inputs().iter().map(|i| i.click).collect();
    assert_eq!(
        clicks,
        vec![
            ClickAction::Preview,
            ClickAction::Cut,
            ClickAction::QuickPlay,
            wipe
        ]
    );
    // Overlay: cada clique liga ou tira a entrada na camada escolhida.
    engine.set_input_click(a, ClickAction::Overlay(2));
    engine.click_input(a)?;
    assert!(wait_until(Duration::from_secs(3), || engine
        .mixer_status()
        .overlays[1]
        .input
        == Some(a)));
    engine.click_input(a)?;
    assert!(wait_until(Duration::from_secs(3), || engine
        .mixer_status()
        .overlays[1]
        .input
        .is_none()));
    // Camada que não existe vira a mais próxima.
    engine.set_input_click(a, ClickAction::Overlay(9));
    assert_eq!(engine.inputs()[0].click, ClickAction::Overlay(4));
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn recording_uses_file_name_template() -> anyhow::Result<()> {
    let dir = temp_dir("template");
    let mut s = settings(&dir);
    s.recording.file_name_template = "Culto {contador}".into();
    let engine = Engine::new(s, None)?;
    let first = engine.start_recording()?;
    assert_eq!(
        first.file_name().and_then(|n| n.to_str()),
        Some("Culto 001.mkv")
    );
    thread::sleep(Duration::from_millis(500));
    engine.stop_recording();
    engine.shutdown();
    assert!(engine.recording_free_space().is_some());
    drop(engine);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn stream_reconnects_automatically_after_failure() -> anyhow::Result<()> {
    let dir = temp_dir("reconnect");
    let mut s = settings(&dir);
    let d = &mut s.stream.destinations[0];
    d.enabled = true;
    d.url = "rtmp://127.0.0.1:1/live".into();
    d.stream_key = "chave".into();
    d.auto_reconnect = true;
    let engine = Engine::new(s, None)?;
    engine.start_streaming()?;
    // O servidor não existe: a saída cai e a engine agenda a reconexão.
    assert!(wait_until(Duration::from_secs(15), || engine
        .stream_infos()[0]
        .note
        .as_deref()
        .is_some_and(|n| n.contains("reconectando"))));
    assert!(engine.is_streaming());
    engine.stop_streaming();
    let info = &engine.stream_infos()[0];
    assert!(info.note.is_none(), "{info:?}");
    assert!(!engine.is_streaming());
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn audio_monitor_without_device_does_not_break_engine() -> anyhow::Result<()> {
    let dir = temp_dir("monitor");
    let mut s = settings(&dir);
    s.audio.monitor.enabled = true;
    let engine = Engine::new(s, None)?;
    let info = engine.monitor_info();
    assert!(info.enabled);
    engine.set_monitor_enabled(false)?;
    assert!(!engine.monitor_info().enabled);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

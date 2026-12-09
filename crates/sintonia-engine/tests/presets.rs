//! Presets: salvar a produção num arquivo e abrir de novo (exige GStreamer).

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::capture::{AudioChoice, CaptureRequest, VideoChoice};
use sintonia_core::preset::{Preset, PresetSource};
use sintonia_core::settings::Settings;
use sintonia_core::transition::ClickAction;
use sintonia_core::{TransitionConfig, TransitionKind, VideoFormat};
use sintonia_engine::{Engine, PlaylistItem, PlaylistOptions, PresetEvent};
use sintonia_media::testing;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sintonia-preset-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("diretório temporário");
    dir
}

fn settings() -> Settings {
    let mut s = Settings {
        video: VideoFormat::new(320, 180, 30, 1),
        ..Settings::default()
    };
    s.audio.monitor.enabled = false;
    s
}

/// Espera o próximo resultado de abrir/salvar.
fn next_event(engine: &Engine) -> PresetEvent {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if let Some(e) = engine.take_preset_events().into_iter().next() {
            return e;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("o preset não terminou");
}

fn save(engine: &Engine, path: &Path) {
    engine.request_save_preset(path);
    assert_eq!(
        next_event(engine),
        PresetEvent::Saved {
            name: "Culto de domingo".into()
        }
    );
}

#[test]
fn save_and_open_the_daily_production() -> anyhow::Result<()> {
    let dir = temp_dir("dia");
    let vt = dir.join("vinheta.mkv");
    testing::write_test_clip(&vt, Duration::from_secs(2), 320, 180)?;
    let path = dir.join("Culto de domingo.sintonia");

    let engine = Engine::new(settings(), None)?;
    let cam = engine.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::None,
        title: Some("Câmera 1".into()),
    })?;
    let cam2 = engine.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::None,
        title: Some("Câmera 2".into()),
    })?;
    let mic = engine.add_capture_input(&CaptureRequest {
        video: None,
        audio: AudioChoice::Tone,
        title: Some("Microfone".into()),
    })?;
    let file = engine.add_file_input(&vt)?;
    let model = engine.overlay_settings().models[0].id;
    let title = engine.add_title_input(model)?;
    let mut texts = engine.title_fields(title).expect("campos").typed;
    if let Some(v) = texts.values_mut().next() {
        *v = "Maria Silva".into();
    }
    engine.set_title_text(title, texts.clone())?;

    engine.rename_input(file, "VT Abertura")?;
    engine.set_looping(file, true)?;
    let marks = (
        Some(Duration::from_millis(500)),
        Some(Duration::from_millis(1500)),
    );
    engine.set_marks(file, marks.0, marks.1)?;
    engine.set_input_category(cam, Some(0));
    engine.set_input_category(file, Some(1));
    engine.set_input_category(mic, Some(9)); // não existe: fica sem
    engine.set_input_click(cam, ClickAction::Cut);
    engine.set_input_click(
        file,
        ClickAction::Efeito(TransitionConfig::new(TransitionKind::Wipe, 700)),
    );
    engine.update_settings(|s| s.categories.names[0] = "Câmeras".into())?;
    engine.set_volume(mic, 0.5)?;
    engine.set_audio_source(cam, Some(mic))?;
    engine.set_audio_source(cam2, Some(mic))?;
    engine.set_preview(Some(cam));
    engine.cut();
    engine.set_preview(Some(file));
    engine.set_playlist_items(vec![
        PlaylistItem::new(file),
        PlaylistItem {
            input: cam2,
            duration_secs: 5.0,
            transition: TransitionConfig::new(TransitionKind::Wipe, 400),
            from_start: false,
        },
    ]);
    engine.set_playlist_options(PlaylistOptions {
        looping: true,
        ..PlaylistOptions::default()
    });
    // Segunda lista, com o nome que o operador deu; a primeira fica escolhida.
    engine.playlist_add("Intervalo comercial");
    engine.set_playlist_items(vec![PlaylistItem::new(title)]);
    engine.playlist_select(0);

    // Projeto e automação também vão no preset.
    engine.update_settings(|s| s.ftb_duration_ms = 2500)?;
    engine.set_automation(sintonia_core::automation::AutomationSettings {
        enabled: true,
        rules: vec![sintonia_core::automation::AutomationRule {
            id: 1,
            name: "Abrir o culto".into(),
            ..Default::default()
        }],
    })?;

    save(&engine, &path);
    assert_eq!(engine.current_preset().as_deref(), Some(path.as_path()));
    // O arquivo é legível e não carrega ids.
    let text = std::fs::read_to_string(&path)?;
    assert!(
        text.contains("VT Abertura") && text.contains("Maria Silva"),
        "{text}"
    );

    // Dia seguinte: outras configurações, produção vazia e abre o preset.
    engine.update_settings(|s| {
        s.ftb_duration_ms = 700;
        s.categories.names[0].clear();
    })?;
    engine.set_automation(Default::default())?;
    engine.new_production();
    assert!(engine.inputs().is_empty());
    assert_eq!(engine.current_preset(), None);
    engine.request_open_preset(&path);
    // A abertura roda numa thread e pode já ter terminado aqui (aconteceu no
    // macOS do CI): não dá para exigir o progresso neste instante.
    match next_event(&engine) {
        PresetEvent::Opened { name, problems } => {
            assert_eq!(name, "Culto de domingo");
            assert!(problems.is_empty(), "{problems:?}");
        }
        other => panic!("{other:?}"),
    }
    assert!(engine.preset_progress().is_none());
    assert_eq!(engine.settings().ftb_duration_ms, 2500);
    let automation = engine.automation();
    assert!(automation.enabled);
    assert_eq!(automation.rules[0].name, "Abrir o culto");

    let inputs = engine.inputs();
    let titles: Vec<&str> = inputs.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(
        titles,
        vec![
            "Câmera 1",
            "Câmera 2",
            "Microfone",
            "VT Abertura",
            &*engine.overlay_settings().models[0].name
        ]
    );
    let (cam, cam2, mic, file, title) = (
        inputs[0].id,
        inputs[1].id,
        inputs[2].id,
        inputs[3].id,
        inputs[4].id,
    );
    assert_eq!(inputs[0].audio_from, Some(mic));
    assert_eq!(inputs[1].audio_from, Some(mic));
    assert_eq!(inputs[2].audio_users, vec![cam, cam2]);
    assert!((inputs[2].volume - 0.5).abs() < 1e-6);
    assert!(inputs[3].looping);
    assert_eq!((inputs[3].mark_in, inputs[3].mark_out), marks);
    let categories: Vec<Option<u8>> = inputs.iter().map(|i| i.category).collect();
    assert_eq!(categories, vec![Some(0), None, None, Some(1), None]);
    let clicks: Vec<ClickAction> = inputs.iter().map(|i| i.click).collect();
    assert_eq!(
        clicks,
        vec![
            ClickAction::Cut,
            ClickAction::Preview,
            ClickAction::Preview,
            ClickAction::Efeito(TransitionConfig::new(TransitionKind::Wipe, 700)),
            ClickAction::Preview,
        ]
    );
    assert_eq!(engine.settings().categories.label(0), "Câmeras");
    assert_eq!(engine.title_fields(title).expect("campos").typed, texts);
    let mixer = engine.mixer_status();
    assert_eq!(mixer.program, Some(cam));
    assert_eq!(mixer.preview, Some(file));
    let pl = engine.playlist();
    assert_eq!(pl.lists, vec!["PlayList 1", "Intervalo comercial"]);
    assert_eq!(pl.selected, 0);
    assert_eq!(engine.playlists()[1].items.len(), 1);
    assert_eq!(engine.playlists()[1].items[0].input, title);
    assert_eq!(pl.items.len(), 2);
    assert_eq!(pl.items[1].input, cam2);
    assert_eq!(pl.items[1].transition.kind, TransitionKind::Wipe);
    assert!(pl.options.looping);

    // Salvar de novo dá o mesmo arquivo (abrir/salvar não perde nada).
    let again = Preset::load(&path)?;
    assert_eq!(engine.preset(), again);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn missing_vt_is_reported_and_the_rest_opens() -> anyhow::Result<()> {
    let dir = temp_dir("faltando");
    let path = dir.join("Culto de domingo.sintonia");
    let engine = Engine::new(settings(), None)?;
    engine.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::None,
        title: Some("Câmera 1".into()),
    })?;
    let mut preset = engine.preset();
    preset.inputs.push(sintonia_core::preset::PresetInput {
        title: "VT sumido".into(),
        source: PresetSource::Arquivo {
            path: dir.join("nao-existe.mp4"),
        },
        ..Default::default()
    });
    preset.save(&path)?;

    engine.request_open_preset(&path);
    match next_event(&engine) {
        PresetEvent::Opened { problems, .. } => {
            assert_eq!(problems.len(), 1, "{problems:?}");
            assert!(problems[0].starts_with("VT sumido: arquivo não encontrado"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(engine.inputs().len(), 1);

    // Arquivo que não é preset: erro claro, produção atual fica como está.
    let bad = dir.join("ruim.sintonia");
    std::fs::write(&bad, "isto não é toml = [")?;
    engine.request_open_preset(&bad);
    assert!(matches!(
        next_event(&engine),
        PresetEvent::OpenFailed { .. }
    ));
    assert_eq!(engine.inputs().len(), 1);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn dragging_an_input_over_another_takes_its_number() -> anyhow::Result<()> {
    let engine = Engine::new(settings(), None)?;
    let bars = |t: &str| {
        engine.add_capture_input(&CaptureRequest {
            video: Some(VideoChoice::ColorBars),
            audio: AudioChoice::None,
            title: Some(t.into()),
        })
    };
    let (cam, vt, logo) = (bars("Câmera")?, bars("VT")?, bars("Logo")?);
    let order = || -> Vec<String> { engine.inputs().into_iter().map(|i| i.title).collect() };
    // VT (2) arrastado para cima da Câmera (1): o VT vira o 1.
    engine.move_input(vt, 0);
    assert_eq!(order(), vec!["VT", "Câmera", "Logo"]);
    assert_eq!(engine.input_by_number(1), Some(vt));
    // Para o fim.
    engine.move_input(vt, 2);
    assert_eq!(order(), vec!["Câmera", "Logo", "VT"]);
    engine.move_input(cam, 99);
    assert_eq!(order(), vec!["Logo", "VT", "Câmera"]);
    assert_eq!(engine.input_by_number(3), Some(cam));
    let _ = logo;
    Ok(())
}

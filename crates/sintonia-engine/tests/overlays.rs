//! Overlays no modelo do vMix: qualquer entrada nas camadas 1–4 e títulos
//! (modelos do Composer) como entradas, com texto e fontes de dados.

use std::collections::BTreeMap;
use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::capture::{AudioChoice, CaptureRequest, VideoChoice};
use sintonia_core::overlay::{DataSourceConfig, DataSourceKind, FieldBinding};
use sintonia_core::settings::Settings;
use sintonia_core::state::InputKind;
use sintonia_core::{TransitionKind, VideoFormat};
use sintonia_engine::Engine;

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

/// Pixels claros no quadro (o terço inferior tem fundo claro; o Output vazio é preto).
fn lit(frame: Option<(u64, std::sync::Arc<sintonia_core::VideoFrame>)>) -> usize {
    frame
        .map(|(_, f)| f.data().chunks_exact(4).filter(|p| p[0] > 200).count())
        .unwrap_or(0)
}

#[test]
fn title_is_an_input_that_goes_on_overlay_channels() -> anyhow::Result<()> {
    let engine = Engine::new(settings(), None)?;
    let model = engine.overlay_settings().models[0].clone();
    let title = engine.add_title_input(model.id)?;
    let info = engine
        .inputs()
        .into_iter()
        .find(|i| i.id == title)
        .expect("entrada");
    assert_eq!(info.kind, InputKind::Title);
    assert_eq!(info.title, model.name);
    assert!(wait_until(Duration::from_secs(3), || engine
        .input_thumbnail(title)
        .is_some()));

    // Texto inicial = nome do campo; depois o operador digita.
    let fields = engine.title_fields(title).expect("campos");
    assert_eq!(fields.fields, vec!["nome", "cargo"]);
    assert_eq!(fields.values.get("nome").map(String::as_str), Some("Nome"));
    let mut typed = BTreeMap::new();
    typed.insert("nome".to_owned(), "Ana Ribeiro".to_owned());
    typed.insert("cargo".to_owned(), "Secretária".to_owned());
    engine.set_title_text(title, typed)?;
    let fields = engine.title_fields(title).expect("campos");
    assert_eq!(
        fields.values.get("nome").map(String::as_str),
        Some("Ana Ribeiro")
    );

    // Botão 2 (clique esquerdo): no Output, por cima do preto.
    assert!(wait_until(Duration::from_secs(2), || engine
        .program_frame()
        .is_some()));
    assert_eq!(lit(engine.program_frame()), 0);
    engine.overlay_toggle_input(1, title)?;
    assert!(wait_until(Duration::from_secs(3), || lit(
        engine.program_frame()
    ) > 200));
    assert_eq!(engine.snapshot().mixer.overlays[1].input, Some(title));
    // O Preview não recebe o overlay do Output.
    assert_eq!(lit(engine.preview_frame()), 0);

    // De novo: animação de saída do título e depois a camada esvazia.
    engine.overlay_toggle_input(1, title)?;
    assert!(wait_until(Duration::from_secs(4), || engine
        .snapshot()
        .mixer
        .overlays[1]
        .input
        .is_none()));
    assert!(wait_until(Duration::from_secs(2), || lit(
        engine.program_frame()
    ) == 0));
    // O título volta a aparecer parado (miniatura e Preview).
    assert!(wait_until(Duration::from_secs(3), || {
        let _ = engine.snapshot();
        engine
            .input_thumbnail(title)
            .is_some_and(|(_, f)| f.data().chunks_exact(4).any(|p| p[3] > 0))
    }));
    Ok(())
}

#[test]
fn title_fields_follow_selected_row_of_data_source() -> anyhow::Result<()> {
    let engine = Engine::new(settings(), None)?;
    let mut ov = engine.overlay_settings();
    ov.sources.push(DataSourceConfig {
        id: 1,
        name: "Entrevistados".into(),
        kind: DataSourceKind::Csv {
            url: String::new(),
            text: "nome,cargo\nAna Ribeiro,Secretária\nCarlos Mendes,Economista\n".into(),
            header: Default::default(),
        },
        refresh_secs: 0,
        auto_next_secs: 0,
    });
    engine.save_overlay_settings(ov)?;
    let model = engine.overlay_settings().models[0].clone();
    let title = engine.add_title_input(model.id)?;
    engine.set_title_binding(
        title,
        "nome",
        Some(FieldBinding {
            source: 1,
            column: "nome".into(),
            row: None,
        }),
    )?;
    let nome = || {
        let _ = engine.snapshot();
        engine
            .title_fields(title)
            .and_then(|f| f.values.get("nome").cloned())
    };
    assert!(wait_until(Duration::from_secs(5), || nome().as_deref()
        == Some("Ana Ribeiro")));
    engine.data_next_row(1);
    assert_eq!(nome().as_deref(), Some("Carlos Mendes"));
    engine.data_prev_row(1);
    assert_eq!(nome().as_deref(), Some("Ana Ribeiro"));
    // Linha fixa (2ª): não muda com a linha atual da fonte; o cargo, ligado
    // depois à mesma fonte, entra na mesma linha.
    engine.set_title_source_row(title, 1, Some(1))?;
    assert_eq!(nome().as_deref(), Some("Carlos Mendes"));
    engine.set_title_binding(
        title,
        "cargo",
        Some(FieldBinding {
            source: 1,
            column: "cargo".into(),
            row: None,
        }),
    )?;
    let cargo = || {
        engine
            .title_fields(title)
            .and_then(|f| f.values.get("cargo").cloned())
    };
    assert_eq!(cargo().as_deref(), Some("Economista"));
    engine.data_next_row(1);
    engine.data_next_row(1);
    assert_eq!(nome().as_deref(), Some("Carlos Mendes"));
    // Volta a acompanhar a fonte (que está na 1ª linha).
    engine.set_title_source_row(title, 1, None)?;
    assert_eq!(nome().as_deref(), Some("Ana Ribeiro"));
    assert_eq!(cargo().as_deref(), Some("Secretária"));
    engine.set_title_binding(title, "cargo", None)?;
    // Desligado da fonte: volta ao texto digitado.
    engine.set_title_binding(title, "nome", None)?;
    assert_eq!(nome().as_deref(), Some("Nome"));
    Ok(())
}

/// Campos ligados no Composer: títulos novos do modelo já começam ligados, a
/// tela do Composer toca a animação e para.
#[test]
fn model_bindings_prebind_new_titles_and_composer_plays() -> anyhow::Result<()> {
    let engine = Engine::new(settings(), None)?;
    let mut ov = engine.overlay_settings();
    ov.sources.push(DataSourceConfig {
        id: 1,
        name: "Entrevistados".into(),
        kind: DataSourceKind::Csv {
            url: String::new(),
            text: "nome,cargo\nAna Ribeiro,Secretária\nCarlos Mendes,Economista\n".into(),
            header: Default::default(),
        },
        refresh_secs: 0,
        auto_next_secs: 0,
    });
    let model = &mut ov.models[0];
    model.bindings.insert(
        "nome".into(),
        FieldBinding {
            source: 1,
            column: "nome".into(),
            row: None,
        },
    );
    // Campo que o modelo não usa: ignorado.
    model.bindings.insert(
        "sobra".into(),
        FieldBinding {
            source: 1,
            column: "cargo".into(),
            row: None,
        },
    );
    let model = model.clone();
    engine.save_overlay_settings(ov)?;
    let title = engine.add_title_input(model.id)?;
    let fields = engine.title_fields(title).expect("campos");
    assert_eq!(fields.bindings.len(), 1);
    assert_eq!(fields.bindings["nome"].column, "nome");
    assert!(wait_until(Duration::from_secs(5), || {
        engine
            .title_fields(title)
            .and_then(|f| f.values.get("nome").cloned())
            .as_deref()
            == Some("Ana Ribeiro")
    }));

    // Tela do Composer: toca (entrada, no ar, saída) e para sozinha.
    engine.composer_render(model, std::collections::HashMap::new());
    assert!(wait_until(Duration::from_secs(3), || engine
        .composer_frame()
        .is_some()));
    engine.composer_play(false);
    assert!(engine.composer_playing());
    assert!(wait_until(Duration::from_secs(10), || !engine.composer_playing()));
    engine.composer_play(true);
    engine.composer_stop();
    assert!(!engine.composer_playing());
    engine.composer_idle();
    Ok(())
}

#[test]
fn any_input_on_overlay_preview_then_output_with_channel_effect() -> anyhow::Result<()> {
    let mut s = settings();
    s.overlays.channels[0].effect = TransitionKind::Cut;
    s.overlays.channels[0].duration_secs = 1;
    let engine = Engine::new(s, None)?;
    let bars = engine.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::None,
        title: Some("Barras".into()),
    })?;
    // Clique direito no 1: só no Preview.
    engine.overlay_preview_toggle(0, bars)?;
    assert!(wait_until(Duration::from_secs(5), || lit(
        engine.preview_frame()
    ) > 1000));
    assert_eq!(engine.snapshot().mixer.overlays[0].preview, Some(bars));
    assert!(lit(engine.program_frame()) < 50);
    // Na próxima transição vai para o Output.
    engine.cut();
    assert!(wait_until(Duration::from_secs(3), || lit(
        engine.program_frame()
    ) > 1000));
    // Tempo no ar de 1 s: sai sozinha.
    assert!(wait_until(Duration::from_secs(4), || engine
        .snapshot()
        .mixer
        .overlays[0]
        .input
        .is_none()));
    Ok(())
}

/// Bug relatado: título na camada 4 e outra entrada na 2; desliga a 4 e põe na
/// 1, algumas vezes. O mesmo título em duas camadas: tirar de uma não pode
/// apagá-lo da outra (o desenho do título é um só).
#[test]
fn taking_title_off_one_channel_keeps_it_visible_on_another() -> anyhow::Result<()> {
    let engine = Engine::new(settings(), None)?;
    let model = engine.overlay_settings().models[0].id;
    let title = engine.add_title_input(model)?;
    let logo = engine.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::None,
        title: Some("Outra".into()),
    })?;
    assert!(wait_until(Duration::from_secs(3), || engine
        .program_frame()
        .is_some()));
    let on = |ch: usize| {
        let o = engine.snapshot().mixer.overlays[ch];
        o.input == Some(title) && !o.leaving
    };
    // Camada 2 com outra entrada, que não atrapalha.
    engine.overlay_toggle_input(1, logo)?;
    for round in 0..3 {
        // Título na 4 e, antes de tirar de lá, também na 1.
        engine.overlay_toggle_input(3, title)?;
        engine.overlay_toggle_input(0, title)?;
        thread::sleep(Duration::from_millis(300));
        // Desliga a 4.
        engine.overlay_toggle_input(3, title)?;
        assert!(
            wait_until(Duration::from_secs(4), || engine.snapshot().mixer.overlays
                [3]
            .input
            .is_none()),
            "rodada {round}: a camada 4 não saiu"
        );
        assert!(on(0), "rodada {round}: a camada 1 saiu junto");
        // A 1 continua mostrando o título.
        thread::sleep(Duration::from_millis(400));
        let _ = engine.snapshot();
        assert!(
            wait_until(Duration::from_secs(2), || {
                let _ = engine.snapshot();
                engine
                    .input_thumbnail(title)
                    .is_some_and(|(_, f)| f.data().chunks_exact(4).any(|p| p[3] > 0))
            }),
            "rodada {round}: camada 1 ligada mas o título sumiu"
        );
        // Tira da 1 (agora com animação) e recomeça.
        engine.overlay_toggle_input(0, title)?;
        assert!(wait_until(Duration::from_secs(4), || engine
            .snapshot()
            .mixer
            .overlays[0]
            .input
            .is_none()));
    }
    Ok(())
}

/// Vídeo numa camada de overlay toca sozinho (como ao entrar no Output) e
/// pausa ao sair dela.
#[test]
fn video_on_overlay_channel_plays_and_pauses_by_itself() -> anyhow::Result<()> {
    use sintonia_core::state::PlaybackState;
    let dir = std::env::temp_dir().join(format!("sintonia-ov-video-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let clip = dir.join("logo-animado.mkv");
    sintonia_media::testing::write_test_clip(&clip, Duration::from_secs(4), 320, 180)?;
    let engine = Engine::new(settings(), None)?;
    let video = engine.add_file_input(&clip)?;
    let state = || {
        engine
            .inputs()
            .into_iter()
            .find(|i| i.id == video)
            .map(|i| i.state)
    };
    assert!(wait_until(Duration::from_secs(5), || state()
        == Some(PlaybackState::Paused)));

    engine.overlay_toggle_input(2, video)?;
    assert!(
        wait_until(Duration::from_secs(3), || state()
            == Some(PlaybackState::Playing)),
        "o vídeo não tocou ao entrar na camada 3: {:?}",
        state()
    );
    engine.overlay_toggle_input(2, video)?;
    // Folga para runners lentos (macOS do CI): pausar troca o estado do pipeline.
    assert!(
        wait_until(Duration::from_secs(10), || state()
            == Some(PlaybackState::Paused)),
        "o vídeo não pausou ao sair da camada: {:?}",
        state()
    );
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn locked_channel_only_moves_by_automation() -> anyhow::Result<()> {
    use sintonia_core::automation::{Action, AutomationRule, AutomationSettings, Step, Trigger};
    let mut s = settings();
    s.overlays.channels[3].locked = true;
    let engine = Engine::new(s, None)?;
    let model = engine.overlay_settings().models[0].id;
    let title = engine.add_title_input(model)?;
    engine.rename_input(title, "Patrocínio")?;
    let layer = || engine.mixer_status().overlays[3];
    assert!(layer().locked);

    // O operador (tela/API) não põe.
    assert!(engine.overlay_toggle_input(3, title).is_err());
    assert!(engine.overlay_preview_toggle(3, title).is_err());
    assert!(engine.overlay_in(3, title).is_err());
    assert!(layer().input.is_none() && layer().preview.is_none());

    // A automação põe.
    let rule = |id, action| AutomationRule {
        id,
        name: format!("Regra {id}"),
        enabled: true,
        trigger: Trigger::TransmissaoComecou,
        steps: vec![Step {
            delay_secs: 0.0,
            action,
        }],
    };
    engine.set_automation(AutomationSettings {
        enabled: false,
        rules: vec![
            rule(
                1,
                Action::OverlayLigar {
                    channel: 4,
                    input: "Patrocínio".into(),
                },
            ),
            rule(2, Action::OverlayDesligarTodas),
        ],
    })?;
    engine.run_rule_now(1)?;
    assert!(wait_until(Duration::from_secs(3), || layer().input == Some(title)));

    // Operador não tira; "Tirar todas" passa por cima; título e entrada travados.
    assert!(engine.overlay_out(3).is_err());
    engine.overlay_out_all();
    thread::sleep(Duration::from_millis(100));
    assert_eq!(layer().input, Some(title));
    assert!(!layer().leaving);
    assert_eq!(engine.input_locked_layer(title), Some(3));
    assert!(engine.set_title_text(title, BTreeMap::new()).is_err());
    assert!(engine.remove_input(title).is_err());

    // "Tirar todas" da automação tira também a travada.
    engine.run_rule_now(2)?;
    assert!(wait_until(Duration::from_secs(5), || layer()
        .input
        .is_none()));

    // Destravada: volta ao normal.
    engine.update_settings(|c| c.overlays.channels[3].locked = false)?;
    assert!(!layer().locked);
    engine.overlay_toggle_input(3, title)?;
    assert!(wait_until(Duration::from_secs(3), || layer().input == Some(title)));
    engine.overlay_out(3)?;
    engine.remove_input(title)?;
    Ok(())
}

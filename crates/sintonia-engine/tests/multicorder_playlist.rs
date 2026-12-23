//! MultiCorder (uma gravação por entrada) e PlayList (entradas em sequência).

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::capture::{AudioChoice, CaptureRequest, VideoChoice};
use sintonia_core::ndi::NdiOutput;
use sintonia_core::sdi::{ExternalSource, SdiOutput};
use sintonia_core::settings::{RecordingContainer, Settings};
use sintonia_core::{TransitionConfig, TransitionKind, VideoFormat};
use sintonia_engine::{Engine, PlaylistItem, PlaylistOptions};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sintonia-mc-{name}-{}", std::process::id()));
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
    let mut s = Settings {
        video: VideoFormat::new(320, 180, 30, 1),
        ..Settings::default()
    };
    s.audio.monitor.enabled = false;
    s.multicorder.directory = dir.join("multicorder");
    s.multicorder.container = RecordingContainer::Mkv;
    s.multicorder.encoder.video_bitrate_kbps = 600;
    s
}

fn generator(engine: &Engine, title: &str, tone: bool) -> anyhow::Result<sintonia_core::InputId> {
    Ok(engine.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: if tone {
            AudioChoice::Tone
        } else {
            AudioChoice::None
        },
        title: Some(title.into()),
    })?)
}

#[test]
fn multicorder_records_each_marked_input_and_output() -> anyhow::Result<()> {
    let dir = temp_dir("rec");
    let mut s = settings(&dir);
    s.multicorder.inputs = vec!["Câmera A".into(), "Câmera B: palco".into()];
    s.multicorder.include_output = true;
    let engine = Engine::new(s, None)?;
    let cam = generator(&engine, "Câmera A", true)?;
    generator(&engine, "Câmera B: palco", false)?;
    generator(&engine, "Fora", false)?;
    // Câmera no ar: o Output preto comprime a quase nada (no Mac, com o
    // VideoToolbox, 1,5 s cabem em menos de 5 KB).
    engine.set_preview(Some(cam));
    engine.cut();

    assert_eq!(engine.start_multicorder()?, 3);
    assert!(engine.is_multicorder());
    let titles: Vec<String> = engine
        .snapshot()
        .multicorder
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert_eq!(titles, vec!["Câmera A", "Câmera B: palco", "Output"]);
    thread::sleep(Duration::from_millis(1500));
    engine.stop_multicorder();
    assert!(!engine.is_multicorder());
    engine.shutdown();
    drop(engine);

    let mut files: Vec<(String, u64)> = std::fs::read_dir(dir.join("multicorder"))?
        .filter_map(Result::ok)
        .map(|e| {
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            (e.file_name().to_string_lossy().into_owned(), size)
        })
        .collect();
    files.sort();
    assert_eq!(files.len(), 3, "{files:?}");
    assert!(
        files.iter().any(|(n, _)| n.ends_with(" - 1 Câmera A.mkv")),
        "{files:?}"
    );
    // ":" não pode em nome de arquivo no Windows.
    assert!(
        files
            .iter()
            .any(|(n, _)| n.ends_with(" - 2 Câmera B_ palco.mkv")),
        "{files:?}"
    );
    assert!(
        files.iter().any(|(n, _)| n.ends_with(" - Output.mkv")),
        "{files:?}"
    );
    for (name, size) in &files {
        assert!(*size > 5_000, "{name} muito pequeno: {size}");
    }
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn multicorder_without_marked_inputs_is_an_error() -> anyhow::Result<()> {
    let dir = temp_dir("vazio");
    let engine = Engine::new(settings(&dir), None)?;
    generator(&engine, "Câmera", false)?;
    assert!(engine.start_multicorder().is_err());
    assert!(!engine.is_multicorder());
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn playlist_plays_items_in_order_and_stops_or_loops() -> anyhow::Result<()> {
    let dir = temp_dir("lista");
    let engine = Engine::new(settings(&dir), None)?;
    let a = generator(&engine, "A", false)?;
    let b = generator(&engine, "B", false)?;
    let cut = TransitionConfig::new(TransitionKind::Cut, 0);
    let item = |input| PlaylistItem {
        input,
        duration_secs: 0.8,
        transition: cut,
        from_start: true,
    };
    engine.set_playlist_items(vec![item(a), item(b)]);
    engine.playlist_start(0);
    assert_eq!(engine.mixer_status().program, Some(a));
    assert_eq!(engine.snapshot().playlist_current, Some(0));
    assert!(wait_until(Duration::from_secs(3), || engine
        .mixer_status()
        .program
        == Some(b)));
    // Sem repetir: acaba depois do último.
    assert!(wait_until(Duration::from_secs(3), || engine
        .playlist()
        .current
        .is_none()));

    // Repetindo: volta ao primeiro.
    engine.set_playlist_options(PlaylistOptions {
        looping: true,
        ..PlaylistOptions::default()
    });
    engine.playlist_start(1);
    assert_eq!(engine.mixer_status().program, Some(b));
    assert!(wait_until(Duration::from_secs(3), || engine
        .mixer_status()
        .program
        == Some(a)));
    assert!(engine.playlist().current.is_some());

    // Manual: só anda no Próximo.
    engine.set_playlist_options(PlaylistOptions {
        manual: true,
        ..PlaylistOptions::default()
    });
    let now = engine.mixer_status().program;
    thread::sleep(Duration::from_millis(1200));
    assert_eq!(engine.mixer_status().program, now);
    engine.playlist_next();
    assert_ne!(engine.mixer_status().program, now);
    engine.playlist_stop();
    assert!(engine.playlist().current.is_none());

    // Fechar uma entrada tira os itens dela.
    engine.remove_input(a)?;
    assert_eq!(engine.playlist().items.len(), 1);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn external_reports_missing_outputs_clearly() -> anyhow::Result<()> {
    let dir = temp_dir("externa");
    let mut s = settings(&dir);
    s.external.ndi[0].enabled = false;
    s.external.sdi[0].enabled = false;
    let engine = Engine::new(s, None)?;
    // Nada ligado na engrenagem.
    let err = engine.start_external().expect_err("sem saídas").to_string();
    assert!(err.contains("saída NDI ou SDI"), "{err}");
    assert!(!engine.is_external());

    // Duas saídas no mesmo conector e uma entrada que não existe: explica
    // cada uma pelo nome, sem tentar abrir a placa.
    engine.update_settings(|s| {
        s.external.sdi = vec![
            SdiOutput {
                enabled: true,
                name: "Telão".into(),
                ..Default::default()
            },
            SdiOutput {
                enabled: true,
                name: "Palco".into(),
                ..Default::default()
            },
            SdiOutput {
                enabled: true,
                name: "Retorno".into(),
                device: 2,
                source: ExternalSource::Entrada,
                input: "Câmera que não existe".into(),
                ..Default::default()
            },
        ];
        // Dois NDI com o mesmo nome na rede e um com uma entrada que não existe.
        s.external.ndi = vec![
            NdiOutput::main(),
            NdiOutput {
                enabled: true,
                name: "sintonia stream ".into(),
                height: 720,
                ..Default::default()
            },
            NdiOutput {
                enabled: true,
                name: "Câmera crua".into(),
                source: ExternalSource::Entrada,
                input: "Outra que não existe".into(),
                ..Default::default()
            },
        ];
    })?;
    // Sem placa, nada liga e o erro diz tudo; com placa, o Telão liga e as
    // outras duas aparecem como erro no botão.
    let text = match engine.start_external() {
        Err(e) => e.to_string(),
        Ok(_) => engine
            .external_infos()
            .iter()
            .filter_map(|(_, i)| i.note.clone())
            .collect::<Vec<_>>()
            .join(" · "),
    };
    assert!(
        text.contains("Palco: é o mesmo conector de \"Telão\""),
        "{text}"
    );
    assert!(
        text.contains("\"Câmera que não existe\" não está aberta"),
        "{text}"
    );
    assert!(
        text.contains("NDI · sintonia stream: o nome já é usado por outra saída"),
        "{text}"
    );
    assert!(
        text.contains("NDI · Câmera crua: a entrada \"Outra que não existe\" não está aberta"),
        "{text}"
    );
    engine.stop_external();
    assert!(!engine.is_external());
    assert!(engine.external_infos().is_empty());

    // SDI sem placa (ou sem o plugin) e NDI sem o runtime: erro que o operador entende,
    // sem travar e sem deixar nada meio ligado.
    engine.update_settings(|s| {
        s.external.sdi = vec![SdiOutput {
            enabled: true,
            ..Default::default()
        }];
        s.external.ndi = vec![NdiOutput::main()];
    })?;
    match engine.start_external() {
        Err(e) => {
            let text = e.to_string();
            assert!(text.contains("SDI") || text.contains("NDI"), "{text}");
            assert!(!engine.is_external());
        }
        Ok(_) => {
            // Ambiente com placa/NDI de verdade: só confere que desliga.
            engine.stop_external();
            assert!(!engine.is_external());
        }
    }
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn several_named_playlists_pick_and_run() -> anyhow::Result<()> {
    let dir = temp_dir("varias");
    let engine = Engine::new(settings(&dir), None)?;
    let a = generator(&engine, "A", false)?;
    let b = generator(&engine, "B", false)?;
    let c = generator(&engine, "C", false)?;
    let cut = TransitionConfig::new(TransitionKind::Cut, 0);
    let item = |input| PlaylistItem {
        input,
        duration_secs: 30.0,
        transition: cut,
        from_start: true,
    };
    // A primeira já existe; o operador dá os nomes.
    assert_eq!(engine.playlist().lists, vec!["PlayList 1"]);
    engine.playlist_rename(0, "Começo do culto")?;
    engine.set_playlist_items(vec![item(a)]);
    let second = engine.playlist_add("Intervalo");
    assert_eq!(second, 1);
    engine.set_playlist_items(vec![item(b), item(c)]);
    assert_eq!(
        engine.playlist().lists,
        vec!["Começo do culto", "Intervalo"]
    );
    // Nome repetido ou vazio: recusado.
    assert!(engine.playlist_rename(1, "começo do culto").is_err());
    assert!(engine.playlist_rename(1, "  ").is_err());

    // Executa pelo nome (como a automação faz).
    engine.playlist_start_named("intervalo")?;
    assert_eq!(engine.mixer_status().program, Some(b));
    let st = engine.playlist();
    assert_eq!((st.selected, st.playing, st.current), (1, Some(1), Some(0)));

    // Escolher outra para editar não para a que toca.
    engine.playlist_select(0);
    let st = engine.playlist();
    assert_eq!(st.items.len(), 1);
    assert_eq!(st.current, None, "a escolhida não é a que toca");
    assert_eq!(st.playing, Some(1));
    engine.playlist_next();
    assert_eq!(engine.mixer_status().program, Some(c));

    // Iniciar a escolhida troca de lista.
    engine.playlist_start(0);
    assert_eq!(engine.mixer_status().program, Some(a));
    assert_eq!(engine.playlist().playing, Some(0));

    // Lista vazia ou que não existe: erro claro.
    engine.playlist_add("");
    assert!(engine.playlist_start_named("PlayList").is_err());
    assert!(engine.playlist_start_named("Não existe").is_err());

    // Duplicar e excluir (sempre fica pelo menos uma).
    engine.playlist_duplicate(1);
    assert_eq!(engine.playlist().lists[2], "Intervalo (cópia)");
    for _ in 0..5 {
        engine.playlist_remove(0);
    }
    assert_eq!(engine.playlist().lists.len(), 1);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// Material com Mark In/Out na PlayList: toca só o trecho (do In ao Out) e
/// o tempo "Auto" do item é o do trecho, não o do arquivo inteiro.
#[test]
fn playlist_plays_only_the_marked_part_of_a_video() -> anyhow::Result<()> {
    let dir = temp_dir("lista-marcas");
    std::fs::create_dir_all(&dir)?;
    let clip = dir.join("materia.mkv");
    sintonia_media::testing::write_test_clip(&clip, Duration::from_secs(8), 320, 180)?;
    let engine = Engine::new(settings(&dir), None)?;
    let vt = engine.add_file_input(&clip)?;
    let b = generator(&engine, "B", false)?;
    let info = |id| engine.inputs().into_iter().find(|i| i.id == id);
    assert!(wait_until(Duration::from_secs(5), || info(vt)
        .is_some_and(|i| i.duration.is_some())));
    let (mark_in, mark_out) = (Duration::from_secs(3), Duration::from_millis(5500));
    engine.set_marks(vt, Some(mark_in), Some(mark_out))?;
    let cut = TransitionConfig::new(TransitionKind::Cut, 0);
    let auto = |input| PlaylistItem {
        input,
        duration_secs: 0.0,
        transition: cut,
        from_start: true,
    };
    engine.set_playlist_items(vec![auto(vt), auto(b)]);
    let start = Instant::now();
    engine.playlist_start(0);
    assert_eq!(engine.mixer_status().program, Some(vt));
    // Começa no Mark In.
    assert!(wait_until(Duration::from_secs(3), || info(vt)
        .and_then(|i| i.position)
        .is_some_and(
            |p| p >= mark_in && p < mark_in + Duration::from_secs(1)
        )));
    // Enquanto o vídeo está no ar, nunca passa do Mark Out.
    while engine.mixer_status().program == Some(vt) && start.elapsed() < Duration::from_secs(8) {
        if let Some(p) = info(vt).and_then(|i| i.position) {
            assert!(
                p <= mark_out + Duration::from_millis(300),
                "passou do Mark Out: {p:?}"
            );
        }
        thread::sleep(Duration::from_millis(50));
    }
    // Passa para o próximo depois do trecho (2,5 s), não do arquivo (8 s).
    let took = start.elapsed();
    assert_eq!(engine.mixer_status().program, Some(b));
    assert!(
        took >= Duration::from_secs(2) && took < Duration::from_millis(4500),
        "o item durou {took:?}; o trecho marcado tem 2,5 s"
    );
    engine.playlist_stop();
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

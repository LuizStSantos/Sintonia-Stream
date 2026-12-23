//! Automação: regras "quando X, faça Y" de verdade (exige GStreamer).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::automation::{
    Action, AutomationRule, AutomationSettings, HttpMethod, Step, TakeMode, TelaCheiaMostra,
    TimeTrigger, Trigger,
};
use sintonia_core::capture::{AudioChoice, CaptureRequest, VideoChoice};
use sintonia_core::settings::Settings;
use sintonia_core::{InputId, VideoFormat};
use sintonia_engine::{Engine, ScreenRequest};
use sintonia_media::testing;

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

fn engine() -> anyhow::Result<Engine> {
    let mut s = Settings {
        video: VideoFormat::new(320, 180, 30, 1),
        ..Settings::default()
    };
    s.audio.monitor.enabled = false;
    Ok(Engine::new(s, None)?)
}

fn bars(engine: &Engine, title: &str) -> anyhow::Result<InputId> {
    Ok(engine.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::None,
        title: Some(title.into()),
    })?)
}

/// Servidor HTTP de mentira em 127.0.0.1: responde `status` aos `count`
/// primeiros pedidos (ou desiste em 20 s) e guarda cada pedido cru.
fn fake_api(status: u16, count: usize) -> std::io::Result<(String, Arc<Mutex<Vec<String>>>)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let base = format!("http://{}", listener.local_addr()?);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let store = Arc::clone(&seen);
    thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut served = 0;
        while served < count && Instant::now() < deadline {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(20));
                continue;
            };
            served += 1;
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut raw = Vec::new();
            let mut chunk = [0u8; 4096];
            while let Ok(n) = stream.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&raw);
                if let Some(end) = text.find("\r\n\r\n") {
                    let body = text[..end]
                        .lines()
                        .filter_map(|l| l.split_once(':'))
                        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if raw.len() >= end + 4 + body {
                        break;
                    }
                }
            }
            store
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(String::from_utf8_lossy(&raw).into_owned());
            let reason = if status == 200 { "OK" } else { "Conflict" };
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
                )
                .as_bytes(),
            );
        }
    });
    Ok((base, seen))
}

fn rule(id: u32, trigger: Trigger, steps: Vec<(f32, Action)>) -> AutomationRule {
    AutomationRule {
        id,
        name: format!("Regra {id}"),
        enabled: true,
        trigger,
        steps: steps
            .into_iter()
            .map(|(delay_secs, action)| Step { delay_secs, action })
            .collect(),
    }
}

#[test]
fn input_on_air_turns_overlay_on_and_off() -> anyhow::Result<()> {
    let engine = engine()?;
    let _cam1 = bars(&engine, "Câmera 1")?;
    let cam2 = bars(&engine, "Câmera 2")?;
    let logo = bars(&engine, "Logo")?;
    engine.set_automation(AutomationSettings {
        enabled: true,
        rules: vec![rule(
            1,
            Trigger::EntrouNoAr {
                input: "câmera 2".into(),
            },
            vec![
                (
                    0.0,
                    Action::OverlayLigar {
                        channel: 1,
                        input: "Logo".into(),
                    },
                ),
                (0.4, Action::OverlayDesligar { channel: 1 }),
            ],
        )],
    })?;
    engine.cut_input(cam2);
    assert!(
        wait_until(Duration::from_secs(3), || engine.snapshot().mixer.overlays
            [0]
        .input
            == Some(logo)),
        "a regra não ligou o overlay"
    );
    assert!(
        wait_until(Duration::from_secs(3), || engine.snapshot().mixer.overlays
            [0]
        .input
        .is_none()),
        "a regra não tirou o overlay depois da espera"
    );
    let log = engine.automation_status().log;
    assert!(
        log.iter().any(|l| l.text.contains("Logo na camada 1")),
        "{log:?}"
    );
    assert!(log.iter().all(|l| l.ok), "{log:?}");
    Ok(())
}

#[test]
fn time_rule_fires_once_at_the_time_in_the_timezone() -> anyhow::Result<()> {
    let engine = engine()?;
    let cam1 = bars(&engine, "Câmera 1")?;
    bars(&engine, "Câmera 2")?;
    // Daqui a 2 s, em Lisboa (o teste não depende do fuso do computador).
    let at = (chrono::Utc::now() + chrono::Duration::seconds(2))
        .with_timezone(&chrono_tz::Europe::Lisbon)
        .format("%H:%M:%S")
        .to_string();
    engine.set_automation(AutomationSettings {
        enabled: true,
        rules: vec![rule(
            7,
            Trigger::Horario(TimeTrigger {
                time: at,
                timezone: "Europe/Lisbon".into(),
                ..TimeTrigger::default()
            }),
            vec![(
                0.0,
                Action::Output {
                    input: "Câmera 1".into(),
                    mode: TakeMode::Corte,
                },
            )],
        )],
    })?;
    let status = engine.automation_status();
    assert!(status.next.is_some(), "{status:?}");
    assert_eq!(status.next_by_rule.len(), 1);
    assert!(wait_until(Duration::from_secs(6), || engine
        .mixer_status()
        .program
        == Some(cam1)));
    // Uma vez só.
    thread::sleep(Duration::from_millis(1500));
    let fired = engine
        .automation_status()
        .log
        .iter()
        .filter(|l| l.text.starts_with("disparou"))
        .count();
    assert_eq!(fired, 1);
    Ok(())
}

#[test]
fn video_ended_cuts_to_camera_and_switch_off_stops_rules() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("sintonia-auto-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let vt = dir.join("vt.mkv");
    testing::write_test_clip(&vt, Duration::from_millis(1200), 320, 180)?;
    let engine = engine()?;
    let cam = bars(&engine, "Câmera 1")?;
    let clip = engine.add_file_input(&vt)?;
    engine.rename_input(clip, "VT Abertura")?;
    let cut_to_cam = rule(
        2,
        Trigger::VideoTerminou {
            input: "VT Abertura".into(),
        },
        vec![(
            0.0,
            Action::Output {
                input: "Câmera 1".into(),
                mode: TakeMode::Corte,
            },
        )],
    );
    // Desligada: nada acontece.
    engine.set_automation(AutomationSettings {
        enabled: false,
        rules: vec![cut_to_cam.clone()],
    })?;
    engine.cut_input(clip);
    thread::sleep(Duration::from_millis(2500));
    assert_eq!(engine.mixer_status().program, Some(clip));

    // Ligada: o VT termina e corta para a câmera.
    engine.set_automation_enabled(true)?;
    engine.restart(clip)?;
    engine.play(clip)?;
    assert!(
        wait_until(Duration::from_secs(6), || engine.mixer_status().program
            == Some(cam)),
        "{:?}",
        engine.automation_status().log
    );

    // "Testar agora" funciona mesmo com a automação desligada.
    engine.set_automation_enabled(false)?;
    engine.cut_input(clip);
    engine.run_rule_now(2)?;
    assert!(wait_until(Duration::from_secs(3), || engine
        .mixer_status()
        .program
        == Some(cam)));

    // Ação com entrada que não existe: registrada como erro, sem travar.
    engine.set_automation(AutomationSettings {
        enabled: true,
        rules: vec![rule(
            3,
            Trigger::TransmissaoComecou,
            vec![(
                0.0,
                Action::Play {
                    input: "Não existe".into(),
                },
            )],
        )],
    })?;
    engine.run_rule_now(3)?;
    assert!(wait_until(Duration::from_secs(3), || engine
        .automation_status()
        .log
        .iter()
        .any(|l| !l.ok && l.text.contains("não existe"))));
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn rule_leaves_a_playlist_ready_without_playing_it() -> anyhow::Result<()> {
    let engine = engine()?;
    let cam = bars(&engine, "Câmera 1")?;
    engine.playlist_add("Encerramento");
    engine.set_playlist_items(vec![sintonia_engine::PlaylistItem::new(cam)]);
    engine.playlist_select(0);
    engine.set_automation(AutomationSettings {
        enabled: false,
        rules: vec![rule(
            4,
            Trigger::GravacaoTerminou {
                origem: sintonia_core::automation::RecordingOrigin::Gravacao,
            },
            vec![(
                0.0,
                Action::PlayListEscolher {
                    name: "encerramento".into(),
                },
            )],
        )],
    })?;
    engine.run_rule_now(4)?;
    assert!(wait_until(Duration::from_secs(3), || engine
        .playlist()
        .selected
        == 1));
    // Pronta, mas parada: o botão PlayList é que toca.
    assert_eq!(engine.playlist().playing, None);
    engine.toggle_playlist();
    assert_eq!(engine.playlist().playing, Some(1));
    // O item entra com a transição dele (Fade).
    assert!(wait_until(Duration::from_secs(3), || engine
        .mixer_status()
        .program
        == Some(cam)));
    Ok(())
}

#[test]
fn stream_destinations_are_found_by_the_name_the_operator_gave() -> anyhow::Result<()> {
    let engine = engine()?;
    engine.update_settings(|s| s.stream.destinations[1].name = "YouTube da igreja".into())?;
    assert_eq!(
        engine.stream_destination_by_name(" youtube da IGREJA "),
        Some(1)
    );
    assert_eq!(engine.stream_destination_by_name("Destino 3"), Some(2));
    assert_eq!(engine.stream_destination_by_name("Twitch"), None);
    assert_eq!(engine.stream_destination_labels()[1], "YouTube da igreja");
    assert_eq!(engine.stream_destination_labels()[0], "Destino 1");

    engine.set_automation(AutomationSettings {
        enabled: false,
        rules: vec![rule(
            5,
            Trigger::TransmissaoComecou,
            vec![(
                0.0,
                Action::IniciarTransmissao {
                    destination: "Twitch".into(),
                },
            )],
        )],
    })?;
    engine.run_rule_now(5)?;
    assert!(wait_until(Duration::from_secs(3), || engine
        .automation_status()
        .log
        .iter()
        .any(
            |l| !l.ok && l.text.contains("destino \"Twitch\" não existe")
        )));
    Ok(())
}

/// Arquivos de uma pasta (nome, tamanho), em ordem.
fn files_in(dir: &std::path::Path) -> Vec<(String, u64)> {
    let mut files: Vec<(String, u64)> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| {
                    let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                    (e.file_name().to_string_lossy().into_owned(), size)
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

#[test]
fn finished_recordings_are_copied_to_another_folder() -> anyhow::Result<()> {
    use sintonia_core::automation::RecordingOrigin;
    use sintonia_core::settings::RecordingContainer;

    let dir = std::env::temp_dir().join(format!("sintonia-auto-copia-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = Settings {
        video: VideoFormat::new(320, 180, 30, 1),
        ..Settings::default()
    };
    s.audio.monitor.enabled = false;
    s.recording.directory = dir.join("gravacoes");
    s.recording.container = RecordingContainer::Mkv;
    s.recording.encoder.video_bitrate_kbps = 600;
    s.multicorder.directory = dir.join("multicorder");
    s.multicorder.container = RecordingContainer::Mkv;
    s.multicorder.encoder.video_bitrate_kbps = 600;
    s.multicorder.inputs = vec!["Câmera 1".into(), "Câmera 2".into()];
    s.multicorder.include_output = false;
    let engine = Engine::new(s, None)?;
    let cam = bars(&engine, "Câmera 1")?;
    bars(&engine, "Câmera 2")?;
    // Câmera no ar: o Output preto comprime a quase nada (no Mac, com o
    // VideoToolbox, 1,5 s cabem em menos de 5 KB).
    engine.set_preview(Some(cam));
    engine.cut();
    let copy = |origem, pasta: &std::path::Path, id| {
        rule(
            id,
            Trigger::GravacaoTerminou { origem },
            vec![(
                0.0,
                Action::CopiarArquivos {
                    pasta: pasta.display().to_string(),
                },
            )],
        )
    };
    // A pasta de rede é uma pasta comum aqui; ela ainda não existe.
    let nas = dir.join("nas").join("culto");
    let backup = dir.join("backup");
    engine.set_automation(AutomationSettings {
        enabled: true,
        rules: vec![
            copy(RecordingOrigin::Gravacao, &nas, 8),
            copy(RecordingOrigin::MultiCorder, &backup, 9),
        ],
    })?;

    // As duas câmeras abrindo (o MultiCorder só grava entradas com sinal).
    assert!(wait_until(Duration::from_secs(5), || engine
        .inputs()
        .iter()
        .all(|i| i.has_video)));
    engine.start_recording()?;
    assert_eq!(engine.start_multicorder()?, 2);
    thread::sleep(Duration::from_millis(1500));
    engine.stop_recording();
    engine.stop_multicorder();

    let done = |d: &std::path::Path, n: usize| {
        let f = files_in(d);
        f.len() == n && f.iter().all(|(name, _)| !name.ends_with(".copiando"))
    };
    assert!(
        wait_until(Duration::from_secs(20), || done(&nas, 1)
            && done(&backup, 2)),
        "{:?} / {:?} / {:?}",
        files_in(&nas),
        files_in(&backup),
        engine.automation_status().log
    );
    // Cópias idênticas às originais (que continuam no lugar).
    assert_eq!(files_in(&nas), files_in(&dir.join("gravacoes")));
    assert_eq!(files_in(&backup), files_in(&dir.join("multicorder")));
    assert!(files_in(&nas)[0].1 > 5_000);
    let log = engine.automation_status().log;
    assert!(
        log.iter()
            .any(|l| l.rule == "Regra 9" && l.text.starts_with("2 arquivos copiados")),
        "{log:?}"
    );
    assert!(log.iter().all(|l| l.ok), "{log:?}");

    // "Testar agora" usa a última gravação que terminou (a normal ou o
    // MultiCorder, a que fechou por último) e não sobrescreve: "nome (2)".
    let last = engine.last_recording_files();
    let target = if last.len() == 1 { &nas } else { &backup };
    let before = files_in(target).len();
    engine.set_automation(AutomationSettings {
        enabled: false,
        rules: vec![copy(RecordingOrigin::Qualquer, target, 10)],
    })?;
    engine.run_rule_now(10)?;
    assert!(wait_until(Duration::from_secs(10), || done(
        target,
        before + last.len()
    )));
    assert!(
        files_in(target)
            .iter()
            .any(|(n, _)| n.ends_with(" (2).mkv")),
        "{:?}",
        files_in(target)
    );
    engine.shutdown();
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn play_video_from_the_start_on_output_and_destination_names() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("sintonia-auto-tocar-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let vt = dir.join("vt.mkv");
    testing::write_test_clip(&vt, Duration::from_secs(3), 320, 180)?;
    let engine = engine()?;
    let cam = bars(&engine, "Câmera 1")?;
    let clip = engine.add_file_input(&vt)?;
    engine.rename_input(clip, "VT Abertura")?;
    engine.cut_input(cam);
    assert!(wait_until(Duration::from_secs(5), || engine
        .inputs()
        .iter()
        .any(|i| i.id == clip && i.duration.is_some())));
    // O VT parado no meio: a ação volta ao início, toca e leva ao Output.
    engine.seek(clip, Duration::from_millis(2000))?;
    engine.set_automation(AutomationSettings {
        enabled: false,
        rules: vec![rule(
            6,
            Trigger::TransmissaoComecou,
            vec![(
                0.0,
                Action::TocarNoOutput {
                    input: "VT Abertura".into(),
                    mode: TakeMode::Corte,
                },
            )],
        )],
    })?;
    engine.run_rule_now(6)?;
    assert!(wait_until(Duration::from_secs(3), || engine
        .mixer_status()
        .program
        == Some(clip)));
    let info = engine
        .inputs()
        .into_iter()
        .find(|i| i.id == clip)
        .expect("VT");
    assert!(
        info.position
            .is_some_and(|p| p < Duration::from_millis(1500)),
        "{:?}",
        info.position
    );

    // Destino escolhido como "Destino 1" e depois nomeado: a regra segue o nome.
    engine.set_automation(AutomationSettings {
        enabled: false,
        rules: vec![rule(
            7,
            Trigger::TransmissaoComecou,
            vec![(
                0.0,
                Action::PararTransmissao {
                    destination: "Destino 1".into(),
                },
            )],
        )],
    })?;
    engine.update_settings(|s| s.stream.destinations[0].name = "YouTube da igreja".into())?;
    assert_eq!(
        engine.automation().rules[0].steps[0].action.destination(),
        Some("YouTube da igreja")
    );
    engine.update_settings(|s| s.stream.destinations[0].name = "YouTube".into())?;
    assert_eq!(
        engine.automation().rules[0].steps[0].action.destination(),
        Some("YouTube")
    );
    assert_eq!(engine.stream_destination_by_name("Destino 1"), Some(0));
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn rule_changes_what_the_full_screen_shows() -> anyhow::Result<()> {
    let engine = engine()?;
    let cam = bars(&engine, "Câmera 1")?;
    let tela = |mostrar, input: &str| Action::TelaCheia {
        mostrar,
        input: input.into(),
    };
    engine.set_automation(AutomationSettings {
        enabled: true,
        rules: vec![
            rule(
                1,
                Trigger::EntrouNoAr {
                    input: "Câmera 1".into(),
                },
                vec![(0.0, tela(TelaCheiaMostra::Entrada, "câmera 1"))],
            ),
            rule(
                2,
                Trigger::TransmissaoComecou,
                vec![(0.0, tela(TelaCheiaMostra::MultiView, ""))],
            ),
            rule(
                3,
                Trigger::TransmissaoComecou,
                vec![(0.0, tela(TelaCheiaMostra::Fechar, ""))],
            ),
            rule(
                4,
                Trigger::TransmissaoComecou,
                vec![(0.0, tela(TelaCheiaMostra::Entrada, "Não existe"))],
            ),
        ],
    })?;
    let next = |engine: &Engine| {
        let mut got = None;
        wait_until(Duration::from_secs(3), || {
            got = engine.take_screen_request();
            got.is_some()
        });
        got
    };
    // A câmera entrou no ar: a tela cheia passa a mostrar a câmera.
    engine.cut_input(cam);
    assert_eq!(next(&engine), Some(ScreenRequest::Input(cam)));
    engine.run_rule_now(2)?;
    assert_eq!(next(&engine), Some(ScreenRequest::MultiView));
    engine.run_rule_now(3)?;
    assert_eq!(next(&engine), Some(ScreenRequest::Close));
    // Entrada que não existe: não pede nada e o registro mostra o erro.
    engine.run_rule_now(4)?;
    assert!(wait_until(Duration::from_secs(3), || engine
        .automation_status()
        .log
        .iter()
        .any(|l| l.rule == "Regra 4" && !l.ok)));
    assert_eq!(engine.take_screen_request(), None);
    Ok(())
}

#[test]
fn rule_calls_another_programs_api_without_logging_the_key() -> anyhow::Result<()> {
    let engine = engine()?;
    let (base, seen) = fake_api(200, 2)?;
    let (refused, _) = fake_api(409, 1)?;
    let call = |metodo, url: String, corpo: &str| Action::ChamarApi {
        metodo,
        url,
        cabecalho: "X-Live-Key".into(),
        valor: "chave-secreta".into(),
        corpo: corpo.into(),
    };
    engine.set_automation(AutomationSettings {
        enabled: true,
        rules: vec![
            rule(
                1,
                Trigger::TransmissaoComecou,
                vec![
                    (
                        0.0,
                        call(
                            HttpMethod::Post,
                            format!("{base}/live/1/extend?key=chave-secreta&minutes=30"),
                            r#"{"minutes": 30}"#,
                        ),
                    ),
                    (0.0, call(HttpMethod::Get, format!("{base}/estado"), "")),
                ],
            ),
            rule(
                2,
                Trigger::TransmissaoComecou,
                vec![(
                    0.0,
                    call(HttpMethod::Post, format!("{refused}/live/1/end"), ""),
                )],
            ),
            rule(
                3,
                Trigger::TransmissaoComecou,
                vec![(0.0, call(HttpMethod::Post, "ftp://x/y".into(), ""))],
            ),
        ],
    })?;
    for id in [1, 2, 3] {
        engine.run_rule_now(id)?;
    }
    // Cada regra roda na sua thread: espera as quatro respostas no registro.
    let done = |engine: &Engine| {
        let log = engine.automation_status().log;
        log.iter()
            .filter(|l| l.text.contains("respondeu 200"))
            .count()
            == 2
            && log.iter().any(|l| l.rule == "Regra 2" && !l.ok)
            && log.iter().any(|l| l.rule == "Regra 3" && !l.ok)
    };
    assert!(
        wait_until(Duration::from_secs(15), || done(&engine)),
        "{:?}",
        engine.automation_status().log
    );
    let requests = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    assert_eq!(requests.len(), 2, "{requests:?}");
    let post = requests[0].to_lowercase();
    assert!(
        post.starts_with("post /live/1/extend?key=chave-secreta&minutes=30 http/1.1"),
        "{post}"
    );
    assert!(post.contains("x-live-key: chave-secreta"), "{post}");
    assert!(post.contains("content-type: application/json"), "{post}");
    assert!(post.ends_with(r#"{"minutes": 30}"#), "{post}");
    assert!(
        requests[1].starts_with("GET /estado HTTP/1.1"),
        "{}",
        requests[1]
    );
    let log = engine.automation_status().log;
    let text: Vec<String> = log
        .iter()
        .map(|l| format!("{} {} {}", l.rule, l.ok, l.text))
        .collect();
    assert!(
        text.iter().all(|t| !t.contains("chave-secreta")),
        "a chave apareceu no registro: {text:?}"
    );
    assert!(
        log.iter()
            .any(|l| l.ok && l.text.ends_with("/live/1/extend respondeu 200 OK")),
        "{text:?}"
    );
    assert!(
        log.iter()
            .any(|l| l.rule == "Regra 2" && !l.ok && l.text.contains("respondeu 409")),
        "{text:?}"
    );
    assert!(
        log.iter()
            .any(|l| l.rule == "Regra 3" && !l.ok && l.text.contains("http://")),
        "{text:?}"
    );
    Ok(())
}

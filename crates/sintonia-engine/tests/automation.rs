//! Automação: regras "quando X, faça Y" de verdade (exige GStreamer).

use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::automation::{
    Action, AutomationRule, AutomationSettings, Step, TakeMode, TimeTrigger, Trigger,
};
use sintonia_core::capture::{AudioChoice, CaptureRequest, VideoChoice};
use sintonia_core::settings::Settings;
use sintonia_core::{InputId, VideoFormat};
use sintonia_engine::Engine;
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
            Trigger::GravacaoParou,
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

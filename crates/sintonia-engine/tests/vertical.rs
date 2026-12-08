//! Saída vertical 9:16 de verdade: prévia, gravação "… vertical", destino 9:16
//! e automação (exige GStreamer).

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::automation::{Action, AutomationRule, AutomationSettings, Step, Trigger};
use sintonia_core::capture::{AudioChoice, CaptureRequest, VideoChoice};
use sintonia_core::settings::{RecordingContainer, Settings, StreamProtocol};
use sintonia_core::vertical::{StreamFormat, VerticalModel, vertical_format};
use sintonia_core::{InputId, VideoFormat};
use sintonia_engine::Engine;
use sintonia_media::FileInput;

const FORMAT: VideoFormat = VideoFormat::new(320, 180, 30, 1);
const GREEN: [u8; 4] = [0, 255, 0, 255];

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

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sintonia-vertical-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("pasta");
    dir
}

fn settings() -> Settings {
    let mut s = Settings {
        video: FORMAT,
        ..Settings::default()
    };
    s.audio.monitor.enabled = false;
    s
}

fn bars(engine: &Engine) -> anyhow::Result<InputId> {
    Ok(engine.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::Tone,
        title: Some("Câmera 1".into()),
    })?)
}

#[test]
fn vertical_preview_and_recording_next_to_the_normal_one() -> anyhow::Result<()> {
    let dir = temp_dir("gravacao");
    let mut s = settings();
    s.recording.directory = dir.clone();
    s.recording.container = RecordingContainer::Mkv;
    s.recording.encoder.video_bitrate_kbps = 800;
    s.vertical.enabled = true;
    s.vertical.model = VerticalModel::FundoDaMarca;
    s.vertical.darken = 0;
    s.vertical.background_color = [0, 255, 0];
    s.vertical.record = true;
    let engine = Engine::new(s, None)?;
    let cam = bars(&engine)?;
    // A câmera abre em segundo plano; com a suíte inteira rodando, pode demorar.
    assert!(wait_until(Duration::from_secs(15), || engine
        .inputs()
        .iter()
        .all(|i| i.has_video)));
    engine.cut_input(cam);
    assert!(engine.is_vertical_on());

    // Prévia em pé: fundo da marca em cima e embaixo, as barras no meio.
    let t0 = Instant::now();
    let ok = wait_until(Duration::from_secs(15), || {
        engine
            .vertical_preview()
            .is_some_and(|(_, f)| f.pixel(180, 320) != Some(GREEN))
    });
    eprintln!("prévia vertical em {:?} ({ok})", t0.elapsed());
    assert!(
        ok,
        "prévia {:?}; quadro da câmera {:?}; programa {:?}; +10 s: {}",
        engine
            .vertical_preview()
            .map(|(_, f)| (f.width(), f.height(), f.pixel(180, 320))),
        engine
            .input_frame(cam)
            .map(|(_, f)| (f.width(), f.height(), f.pixel(160, 90))),
        engine.mixer_status().program,
        wait_until(Duration::from_secs(10), || engine
            .vertical_preview()
            .is_some_and(|(_, f)| f.pixel(180, 320) != Some(GREEN)))
    );
    let (_, preview) = engine.vertical_preview().expect("prévia");
    assert_eq!((preview.width(), preview.height()), (360, 640));
    assert_eq!(preview.pixel(180, 5), Some(GREEN));
    assert_eq!(preview.pixel(180, 635), Some(GREEN));
    assert!(!engine.is_vertical_busy());

    let path = engine.start_recording()?;
    assert!(wait_until(Duration::from_secs(3), || engine.is_vertical_busy()));
    thread::sleep(Duration::from_millis(1500));
    engine.stop_recording();

    // Os dois arquivos fecham juntos (a automação recebe os dois).
    assert!(
        wait_until(Duration::from_secs(20), || engine
            .last_recording_files()
            .len()
            == 2),
        "{:?}",
        std::fs::read_dir(&dir)?.collect::<Vec<_>>()
    );
    let vpath = path.with_file_name(format!(
        "{} vertical.mkv",
        path.file_stem().unwrap_or_default().to_string_lossy()
    ));
    assert!(engine.last_recording_files().contains(&vpath));
    assert!(std::fs::metadata(&vpath)?.len() > 5_000);

    // O arquivo vertical é mesmo em pé: aberto em 180×320, o alto é verde.
    let vformat = vertical_format(&FORMAT);
    assert_eq!((vformat.width, vformat.height), (180, 320));
    let input = FileInput::open(&vpath, vformat)?;
    let handle = input.source_handle();
    assert!(wait_until(Duration::from_secs(5), || handle
        .video
        .latest()
        .is_some()));
    let px = handle
        .video
        .latest()
        .and_then(|f| f.pixel(90, 8))
        .expect("pixel");
    assert!(px[1] > 180 && px[0] < 90 && px[2] < 90, "{px:?}");
    drop(input);
    engine.shutdown();
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

fn rule(id: u32, steps: Vec<Action>) -> AutomationRule {
    AutomationRule {
        id,
        name: format!("Regra {id}"),
        enabled: true,
        trigger: Trigger::TransmissaoComecou,
        steps: steps
            .into_iter()
            .map(|action| Step {
                delay_secs: 0.0,
                action,
            })
            .collect(),
    }
}

#[test]
fn automation_turns_the_vertical_on_off_and_changes_the_model() -> anyhow::Result<()> {
    let engine = Engine::new(settings(), None)?;
    bars(&engine)?;
    assert!(!engine.is_vertical_on());
    engine.set_automation(AutomationSettings {
        enabled: false,
        rules: vec![
            rule(
                1,
                vec![
                    Action::VerticalLigar,
                    Action::VerticalModelo {
                        modelo: VerticalModel::Recorte,
                    },
                ],
            ),
            rule(2, vec![Action::VerticalDesligar]),
        ],
    })?;
    engine.run_rule_now(1)?;
    assert!(wait_until(Duration::from_secs(3), || engine
        .is_vertical_on()
        && engine.vertical().model == VerticalModel::Recorte));
    assert!(engine.vertical().enabled);
    assert!(wait_until(Duration::from_secs(3), || engine
        .vertical_preview()
        .is_some()));

    engine.run_rule_now(2)?;
    assert!(wait_until(Duration::from_secs(3), || !engine.is_vertical_on()));
    assert!(!engine.vertical().enabled);
    assert!(engine.vertical_preview().is_none());
    let log = engine.automation_status().log;
    assert!(log.iter().all(|l| l.ok), "{log:?}");
    assert!(
        log.iter().any(|l| l.text == "vertical no modelo Recorte"),
        "{log:?}"
    );
    Ok(())
}

#[test]
fn a_vertical_destination_turns_the_vertical_on() -> anyhow::Result<()> {
    let mut s = settings();
    let d = &mut s.stream.destinations[0];
    d.enabled = true;
    d.name = "Instagram da igreja".into();
    d.protocol = StreamProtocol::Rtmp;
    d.url = "rtmp://127.0.0.1:1/live".into();
    d.stream_key = "chave-de-teste".into();
    d.format = StreamFormat::Vertical;
    d.auto_reconnect = false;
    let engine = Engine::new(s, None)?;
    bars(&engine)?;
    assert!(!engine.is_vertical_on());
    // O servidor não existe: a conexão falha depois, mas a vertical já ligou.
    let _ = engine.start_stream_destination(0);
    assert!(engine.is_vertical_on());
    assert!(engine.vertical().enabled);
    engine.stop_stream_destination(0);
    // Desligar a vertical para tudo o que é 9:16.
    engine.set_vertical_enabled(false)?;
    assert!(!engine.is_vertical_on());
    Ok(())
}

#[test]
fn vertical_project_records_standing_up() -> anyhow::Result<()> {
    let dir = temp_dir("projeto");
    let mut s = settings();
    s.video = VideoFormat::new(180, 320, 30, 1);
    s.recording.directory = dir.clone();
    s.recording.container = RecordingContainer::Mkv;
    s.recording.encoder.video_bitrate_kbps = 600;
    let engine = Engine::new(s, None)?;
    assert!(engine.format().is_portrait());
    let cam = bars(&engine)?;
    assert!(wait_until(Duration::from_secs(15), || engine
        .inputs()
        .iter()
        .all(|i| i.has_video)));
    engine.cut_input(cam);
    // Só grava com as barras já no ar: com a máquina carregada (testes em
    // paralelo), o primeiro quadro do arquivo ainda podia ser o preto de antes
    // do Cut.
    assert!(wait_until(Duration::from_secs(5), || engine
        .mixer_status()
        .program
        == Some(cam)));
    thread::sleep(Duration::from_millis(300));
    let path = engine.start_recording()?;
    thread::sleep(Duration::from_millis(1200));
    engine.stop_recording();
    assert!(wait_until(Duration::from_secs(20), || engine
        .last_recording_files()
        .contains(&path)));
    // Aberto no formato do projeto (180×320), o arquivo enche o quadro (barras de
    // cor), sem as tarjas pretas que um arquivo deitado teria em cima e embaixo.
    let input = FileInput::open(&path, VideoFormat::new(180, 320, 30, 1))?;
    let handle = input.source_handle();
    assert!(wait_until(Duration::from_secs(5), || handle
        .video
        .latest()
        .is_some()));
    let px = handle
        .video
        .latest()
        .and_then(|f| f.pixel(90, 6))
        .expect("pixel");
    assert!(
        u32::from(px[0]) + u32::from(px[1]) + u32::from(px[2]) > 200,
        "{px:?}"
    );
    drop(input);
    engine.shutdown();
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

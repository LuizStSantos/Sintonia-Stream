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
    assert!(wait_until(Duration::from_secs(15), || engine
        .vertical_preview()
        .is_some_and(|(_, f)| f.pixel(180, 320) != Some(GREEN))));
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
    // Tocando o arquivo: as tarjas de um arquivo deitado estariam em todos os
    // quadros; já o 1º quadro às vezes ainda é o preto do início (máquina do
    // CI carregada), então basta um quadro com cor no alto.
    let input = FileInput::open(&path, VideoFormat::new(180, 320, 30, 1))?;
    let handle = input.source_handle();
    input.play();
    let mut last = None;
    let colored = wait_until(Duration::from_secs(5), || {
        last = handle.video.latest().and_then(|f| f.pixel(90, 6));
        last.is_some_and(|px| u32::from(px[0]) + u32::from(px[1]) + u32::from(px[2]) > 200)
    });
    assert!(colored, "{last:?}");
    drop(input);
    engine.shutdown();
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// Com o mixer na placa de vídeo, a placa desenha a vertical: a prévia e a
/// gravação "… vertical" (em NV12, direto da placa) saem em pé com o fundo da
/// marca. Sem placa nenhuma (nem por software), o teste só avisa — com
/// `SINTONIA_GPU_OBRIGATORIA=1`, falha.
#[test]
fn vertical_drawn_on_the_gpu_records_standing_up() -> anyhow::Result<()> {
    use sintonia_core::gpu::GpuSettings;
    let required = std::env::var_os("SINTONIA_GPU_OBRIGATORIA").is_some_and(|v| v != "0");
    let found = sintonia_engine::gpu::scan();
    let Some(first) = found.adapters().first() else {
        assert!(!required, "nenhuma placa de vídeo (nem por software)");
        eprintln!("sem placa de vídeo: teste pulado");
        return Ok(());
    };
    let dir = temp_dir("placa");
    let mut s = settings();
    s.gpu = GpuSettings::chosen(first.name.clone());
    s.recording.directory = dir.clone();
    s.recording.container = RecordingContainer::Mkv;
    s.recording.encoder.video_bitrate_kbps = 800;
    s.vertical.enabled = true;
    s.vertical.model = VerticalModel::FundoDaMarca;
    s.vertical.darken = 0;
    s.vertical.background_color = [0, 255, 0];
    s.vertical.record = true;
    let engine = Engine::new(s, None)?;
    let opened = wait_until(Duration::from_secs(60), || {
        let g = engine.gpu_status();
        !g.mixer_opening && (g.mixer_on_gpu || g.mixer_error.is_some())
    });
    let g = engine.gpu_status();
    if !opened || !g.mixer_on_gpu {
        assert!(
            !required,
            "o mixer não foi para a placa: {:?}",
            g.mixer_error
        );
        eprintln!(
            "o mixer não foi para a placa ({:?}): teste pulado",
            g.mixer_error
        );
        engine.shutdown();
        return Ok(());
    }
    let cam = bars(&engine)?;
    assert!(wait_until(Duration::from_secs(15), || engine
        .inputs()
        .iter()
        .all(|i| i.has_video)));
    engine.cut_input(cam);
    assert!(wait_until(Duration::from_secs(5), || engine
        .mixer_status()
        .program
        == Some(cam)));

    // A prévia pequena vem da placa: verde em cima e embaixo, barras no meio
    // (a de antes, ainda do processador e com o Program preto, não conta).
    assert!(
        wait_until(Duration::from_secs(15), || {
            engine.gpu_status().vertical_on_gpu == Some(true)
                && engine.vertical_preview().is_some_and(|(_, f)| {
                    f.pixel(180, 320)
                        .is_some_and(|p| p != GREEN && p[..3].iter().any(|&c| c > 100))
                })
        }),
        "{:?}",
        engine.gpu_status().vertical_on_gpu
    );
    let (_, preview) = engine.vertical_preview().expect("prévia");
    assert_eq!((preview.width(), preview.height()), (360, 640));
    assert_eq!(preview.pixel(180, 5), Some(GREEN));
    assert_eq!(preview.pixel(180, 635), Some(GREEN));

    // A tela cheia da vertical pede a imagem inteira, também da placa.
    engine.set_vertical_full_preview(true);
    let vformat = vertical_format(&FORMAT);
    assert!(wait_until(Duration::from_secs(5), || engine
        .vertical_preview()
        .is_some_and(
            |(_, f)| (f.width(), f.height()) == (vformat.width, vformat.height)
        )));
    engine.set_vertical_full_preview(false);
    assert!(wait_until(Duration::from_secs(5), || engine
        .vertical_preview()
        .is_some_and(|(_, f)| (f.width(), f.height()) == (360, 640))));

    let path = engine.start_recording()?;
    thread::sleep(Duration::from_millis(1500));
    engine.stop_recording();
    assert!(wait_until(Duration::from_secs(20), || engine
        .last_recording_files()
        .len()
        == 2));
    assert_eq!(engine.gpu_status().vertical_on_gpu, Some(true));
    let vpath = path.with_file_name(format!(
        "{} vertical.mkv",
        path.file_stem().unwrap_or_default().to_string_lossy()
    ));
    let input = FileInput::open(&vpath, vformat)?;
    let handle = input.source_handle();
    input.play();
    // Verde no alto do arquivo (fundo da marca), cor no meio (as barras).
    let mut last = None;
    let standing = wait_until(Duration::from_secs(5), || {
        let f = handle.video.latest();
        let top = f.as_ref().and_then(|f| f.pixel(90, 8));
        let mid = f.as_ref().and_then(|f| f.pixel(20, 160));
        last = top.zip(mid);
        top.is_some_and(|p| p[1] > 180 && p[0] < 90 && p[2] < 90)
            && mid.is_some_and(|p| p[1] < 180 || p[0] > 90 || p[2] > 90)
    });
    assert!(standing, "{last:?}");
    drop(input);
    engine.shutdown();
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

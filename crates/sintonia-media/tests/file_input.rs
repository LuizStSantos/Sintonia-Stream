//! Testes de integração da entrada de arquivo (exigem GStreamer instalado).

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::VideoFormat;
use sintonia_core::state::{InputKind, PlaybackState};
use sintonia_media::{FileInput, MediaError, testing};

const FORMAT: VideoFormat = VideoFormat::new(320, 180, 30, 1);

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sintonia-media-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("diretório temporário");
    dir
}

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

#[test]
fn video_clip_prerolls_plays_and_ends() -> anyhow::Result<()> {
    let dir = temp_dir("clip");
    let clip = dir.join("clipe teste.mkv"); // espaço no nome de propósito
    testing::write_test_clip(&clip, Duration::from_millis(1000), 640, 360)?;

    let input = FileInput::open(&clip, FORMAT)?;
    assert_eq!(input.kind(), InputKind::Video);
    assert_eq!(input.title(), "clipe teste");

    // Pré-carregamento: primeiro quadro e miniatura disponíveis, pausado.
    let handle = input.source_handle();
    assert!(wait_until(Duration::from_secs(5), || {
        handle.video.latest().is_some() && input.thumbnail().is_some()
    }));
    assert!(wait_until(Duration::from_secs(5), || input.state()
        == PlaybackState::Paused));
    let frame = handle.video.latest().expect("quadro");
    assert_eq!((frame.width(), frame.height()), (320, 180));
    let (_, thumb) = input.thumbnail().expect("miniatura");
    assert_eq!(thumb.width(), 320);
    assert!(input.has_video());
    assert!(input.has_audio());
    let duration = input.duration().expect("duração");
    assert!((900..=1100).contains(&duration.as_millis()), "{duration:?}");

    // Reprodução: áudio chega ao buffer e a mídia termina.
    input.play();
    assert!(wait_until(Duration::from_secs(3), || handle
        .audio
        .lock()
        .available_frames()
        > 0));
    assert!(wait_until(Duration::from_secs(5), || input.state()
        == PlaybackState::Ended));

    // Play após o fim recomeça do início.
    input.play();
    assert!(wait_until(Duration::from_secs(3), || input.state()
        == PlaybackState::Playing));
    drop(input);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn looping_clip_keeps_playing() -> anyhow::Result<()> {
    let dir = temp_dir("loop");
    let clip = dir.join("loop.mkv");
    testing::write_test_clip(&clip, Duration::from_millis(400), 320, 240)?;
    let input = FileInput::open(&clip, FORMAT)?;
    input.set_looping(true);
    input.play();
    assert!(wait_until(Duration::from_secs(3), || input.state()
        == PlaybackState::Playing));
    thread::sleep(Duration::from_millis(1200));
    assert_eq!(input.state(), PlaybackState::Playing);
    drop(input);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn marks_play_only_the_chosen_part() -> anyhow::Result<()> {
    let dir = temp_dir("marcas");
    let clip = dir.join("marcas.mkv");
    testing::write_test_clip(&clip, Duration::from_millis(3000), 320, 180)?;
    let input = FileInput::open(&clip, FORMAT)?;
    // Marcas antes do pré-carregamento (como ao abrir um preset).
    let (mark_in, mark_out) = (Duration::from_millis(1000), Duration::from_millis(1800));
    input.set_marks(Some(mark_in), Some(mark_out));
    assert_eq!(input.marks(), (Some(mark_in), Some(mark_out)));
    let near = |d: Option<Duration>, target: Duration, slack_ms: u128| {
        d.is_some_and(|d| d.as_millis().abs_diff(target.as_millis()) <= slack_ms)
    };
    assert!(
        wait_until(Duration::from_secs(5), || near(
            input.position(),
            mark_in,
            80
        )),
        "{:?}",
        input.position()
    );
    let info = input.info(1);
    assert_eq!(
        (info.mark_in, info.mark_out),
        (Some(mark_in), Some(mark_out))
    );
    assert_eq!(info.play_length(), Some(Duration::from_millis(800)));

    // Toca só o trecho: termina no Mark Out, bem antes do fim do arquivo.
    let started = Instant::now();
    input.play();
    assert!(wait_until(Duration::from_secs(5), || input.state()
        == PlaybackState::Ended));
    assert!(
        started.elapsed() < Duration::from_millis(1900),
        "{:?}",
        started.elapsed()
    );
    assert!(
        near(input.position(), mark_out, 150),
        "{:?}",
        input.position()
    );

    // Play depois do fim volta ao Mark In; no loop, fica dentro do trecho.
    input.set_looping(true);
    input.play();
    assert!(wait_until(Duration::from_secs(3), || input.state()
        == PlaybackState::Playing));
    let deadline = Instant::now() + Duration::from_millis(1600);
    while Instant::now() < deadline {
        if let Some(p) = input.position() {
            assert!(
                p >= mark_in.saturating_sub(Duration::from_millis(100))
                    && p <= mark_out + Duration::from_millis(150),
                "{p:?}"
            );
        }
        thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(input.state(), PlaybackState::Playing);

    // Sem marcas, o arquivo inteiro volta.
    input.set_marks(None, None);
    assert_eq!(input.marks(), (None, None));
    input.set_looping(false);
    input.seek(Duration::from_millis(2500));
    assert!(wait_until(Duration::from_secs(5), || input.state()
        == PlaybackState::Ended));
    assert!(
        near(input.position(), Duration::from_millis(3000), 150),
        "{:?}",
        input.position()
    );
    drop(input);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn image_input_shows_frame() -> anyhow::Result<()> {
    let dir = temp_dir("image");
    let image = dir.join("logo.png");
    testing::write_test_image(&image, 200, 200, "ball")?;
    let input = FileInput::open(&image, FORMAT)?;
    assert_eq!(input.kind(), InputKind::Image);
    let handle = input.source_handle();
    assert!(wait_until(Duration::from_secs(5), || handle
        .video
        .latest()
        .is_some()));
    // Imagem quadrada em projeto 16:9 → barras laterais transparentes, para o
    // PNG poder ir para uma camada de overlay sem tarja preta.
    let frame = handle.video.latest().expect("quadro");
    assert_eq!(frame.pixel(2, 90), Some([0, 0, 0, 0]));
    let mut middle = (0..frame.height()).filter_map(|y| frame.pixel(frame.width() / 2, y));
    assert!(middle.any(|p| p[3] > 0), "a imagem deve aparecer no meio");
    drop(input);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn missing_file_is_reported() {
    let err = FileInput::open(std::path::Path::new("/nao/existe.mp4"), FORMAT).unwrap_err();
    assert!(matches!(err, MediaError::FileNotFound(_)));
}

/// Regressão: "Play" logo após abrir (antes do preroll) deixava o áudio sem
/// base de tempo — ele chegava todo de uma vez e depois ficava mudo.
#[test]
fn audio_flows_continuously_when_played_immediately() -> anyhow::Result<()> {
    let dir = temp_dir("audioflow");
    let clip = dir.join("fluxo.mkv");
    testing::write_test_clip(&clip, Duration::from_secs(4), 320, 240)?;
    let input = FileInput::open(&clip, FORMAT)?;
    input.play(); // antes do preroll, de propósito
    let handle = input.source_handle();
    let mut buf = vec![0f32; 1600 * 2];
    let start = Instant::now();
    let mut windows = Vec::new();
    let mut real = 0usize;
    let mut next = Duration::from_millis(500);
    let (mut ticks, mut zeros, mut partial, mut avail_max) = (0, 0, 0, 0usize);
    let mut diag = Vec::new();
    while start.elapsed() < Duration::from_millis(3000) {
        let got = {
            let mut ring = handle.audio.lock();
            avail_max = avail_max.max(ring.available_frames());
            ring.pull(&mut buf)
        };
        real += got;
        ticks += 1;
        if got == 0 {
            zeros += 1;
        } else if got < 1600 {
            partial += 1;
        }
        thread::sleep(Duration::from_millis(33));
        if start.elapsed() >= next {
            windows.push(real);
            diag.push(format!(
                "{ticks} voltas/{zeros} vazias/{partial} parciais/máx {avail_max}"
            ));
            (real, ticks, zeros, partial, avail_max) = (0, 0, 0, 0, 0);
            next += Duration::from_millis(500);
        }
    }
    // Depois do primeiro meio segundo, cada janela de 0,5 s precisa ter
    // praticamente 24.000 amostras reais (48 kHz).
    for (i, frames) in windows.iter().enumerate().skip(1) {
        assert!(
            *frames > 19_000,
            "janela {i}: só {frames} amostras ({windows:?}) {diag:?} estado {:?}",
            input.state()
        );
    }
    drop(input);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

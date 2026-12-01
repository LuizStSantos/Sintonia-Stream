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
    // Imagem quadrada em projeto 16:9 → barras laterais pretas (letterbox).
    let frame = handle.video.latest().expect("quadro");
    assert_eq!(frame.pixel(2, 90), Some([0, 0, 0, 255]));
    drop(input);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn missing_file_is_reported() {
    let err = FileInput::open(std::path::Path::new("/nao/existe.mp4"), FORMAT).unwrap_err();
    assert!(matches!(err, MediaError::FileNotFound(_)));
}

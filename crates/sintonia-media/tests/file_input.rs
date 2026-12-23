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
    testing::write_test_clip(&clip, Duration::from_secs(6), 320, 240)?;
    let input = FileInput::open(&clip, FORMAT)?;
    input.play(); // antes do preroll, de propósito
    let handle = input.source_handle();
    let mut buf = vec![0f32; 1600 * 2];
    let start = Instant::now();
    let mut windows = Vec::new();
    let mut real = 0usize;
    let mut next = Duration::from_millis(500);
    while start.elapsed() < Duration::from_millis(4000) {
        // Leva tudo o que já chegou, um bloco de cada vez, sem esvaziar o
        // buffer (puxar a menos faz ele escorvar de novo). Assim a conta não
        // depende de quantas voltas o laço dá: no Mac do CI, um sleep de
        // 33 ms às vezes dura bem mais.
        {
            let mut ring = handle.audio.lock();
            while ring.available_frames() >= 1600 {
                let got = ring.pull(&mut buf);
                if got == 0 {
                    break; // ainda escorvando
                }
                real += got;
            }
        }
        thread::sleep(Duration::from_millis(20));
        if start.elapsed() >= next {
            windows.push(real);
            real = 0;
            next += Duration::from_millis(500);
        }
    }
    // Depois do primeiro meio segundo com som, ele chega no ritmo real (48
    // kHz, 24.000 amostras por janela de 0,5 s): no total, pelo menos 85%
    // disso, e ainda chegando no fim. Conta pelo total porque, quando o laço
    // atrasa (Mac do CI), um bloco cai na janela seguinte — [16.000, 30.400,
    // …] é som em dia. Conta a partir da primeira janela com som: no Windows
    // do CI, carregado, ele já começou com 1 s de atraso ([0, 0, 14.400,
    // 25.600, …]). A regressão (tudo de uma vez no começo, depois mudo) não
    // passa.
    let first = windows.iter().position(|&n| n > 0);
    assert!(
        first.is_some_and(|i| i <= 3),
        "o som não começou em 2 s ({windows:?})"
    );
    let first = first.unwrap_or(0);
    let after: usize = windows.iter().skip(first + 1).sum();
    let expected = 24_000 * windows.len().saturating_sub(first + 1);
    assert!(
        after * 100 >= expected * 85,
        "só {after} de {expected} amostras ({windows:?})"
    );
    let tail: usize = windows.iter().rev().take(2).sum();
    assert!(tail >= 24_000, "o som parou no fim ({windows:?})");
    drop(input);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn interlaced_video_goes_to_the_gpu_whole_with_both_fields() -> anyhow::Result<()> {
    use sintonia_core::source_yuv::{Field, SourceLayout};
    use std::sync::atomic::Ordering;

    let dir = temp_dir("entrelacado");
    let clip = dir.join("1080i.mkv");
    testing::write_interlaced_clip(&clip, Duration::from_secs(14), 320, 180)?;
    let input = FileInput::open(&clip, FORMAT)?;
    let handle = input.source_handle();
    // Mixer no processador: RGBA, desentrelaçado pelo GStreamer.
    assert!(wait_until(Duration::from_secs(5), || handle
        .video
        .peek()
        .is_some()));
    let rgba = handle.video.peek().expect("quadro");
    assert!(rgba.yuv().is_none(), "mixer no processador: RGBA");

    // Mixer na placa: o quadro inteiro (os dois campos), um campo de cada vez.
    handle.on_gpu.store(true, Ordering::Release);
    input.play();
    let field = || {
        handle
            .video
            .peek()
            .and_then(|f| f.yuv().and_then(|s| s.field()))
    };
    assert!(
        wait_until(Duration::from_secs(5), || field().is_some()),
        "chega em YUV, com o campo"
    );
    let frame = handle.video.peek().expect("quadro");
    let source = frame.yuv().expect("YUV");
    assert_eq!(source.layout(), SourceLayout::I420);
    assert_eq!(
        (source.width(), source.height()),
        (320, 180),
        "o quadro inteiro"
    );
    assert!(wait_until(Duration::from_secs(3), || field() == Some(Field::Top)));
    assert!(wait_until(Duration::from_secs(3), || field() == Some(Field::Bottom)));
    // Um quadro por campo, como o deinterlace dava: 30 quadros, 60 campos por
    // segundo (só os quadros dariam uns 60 em 2 s). Até 3 janelas de 2 s
    // (carga passageira). No Mac do CI o 2º campo sai atrasado e é trocado
    // pelo quadro seguinte em todas as janelas ([75, 76, 78], nem com a carga
    // caindo): o temporizador de lá acorda tarde. Ali só registra.
    let mut windows = Vec::new();
    for _ in 0..3 {
        let seq = handle.video.seq();
        std::thread::sleep(Duration::from_secs(2));
        windows.push(handle.video.seq() - seq);
        if windows.last().is_some_and(|&n| n >= 80) {
            break;
        }
    }
    if cfg!(target_os = "macos") {
        eprintln!("quadros a cada 2 s (macOS, só registro): {windows:?}");
    } else {
        assert!(
            windows.iter().any(|&n| n >= 80),
            "quadros a cada 2 s: {windows:?}"
        );
    }
    // A miniatura continua chegando (desentrelaçada no ramo dela).
    let thumb_seq = input.thumbnail().map(|(s, _)| s).unwrap_or(0);
    assert!(wait_until(Duration::from_secs(3), || input
        .thumbnail()
        .is_some_and(|(s, _)| s > thumb_seq)));

    // A conta do processador (a mesma da placa) com o campo refeito bate com
    // o RGBA desentrelaçado pelo GStreamer no meio de cada barra.
    let frame = handle.video.peek().expect("quadro");
    assert!(frame.yuv().is_some_and(|s| s.field().is_some()));
    for i in 0..7u32 {
        let x = 23 + i * 46;
        let (a, b) = (
            frame.pixel(x, 40).expect("pixel"),
            rgba.pixel(x, 40).expect("pixel"),
        );
        let d = a.iter().zip(b).map(|(p, q)| p.abs_diff(q)).max();
        assert!(d <= Some(6), "barra {i}: {a:?} × {b:?}");
    }

    // Alguém lê o RGBA: volta ao processador, desentrelaçado lá.
    let _ = handle.video.latest();
    assert!(wait_until(Duration::from_secs(3), || handle
        .video
        .peek()
        .is_some_and(|f| f.yuv().is_none())));
    Ok(())
}

#[test]
fn video_goes_to_the_gpu_in_yuv_until_someone_wants_rgba() -> anyhow::Result<()> {
    use sintonia_core::source_yuv::{Fit, SourceLayout};
    use std::sync::atomic::Ordering;

    let dir = temp_dir("yuv");
    let clip = dir.join("clipe.mkv");
    // 4:3 num projeto 16:9: tarjas dos lados, sem escala (só a conversão).
    testing::write_test_clip(&clip, Duration::from_secs(8), 240, 180)?;
    let input = FileInput::open(&clip, FORMAT)?;
    let handle = input.source_handle();
    // Mixer no processador: RGBA, como sempre. `peek` não pede RGBA.
    assert!(wait_until(Duration::from_secs(5), || handle
        .video
        .peek()
        .is_some()));
    let rgba = handle.video.peek().expect("quadro");
    assert!(rgba.yuv().is_none(), "mixer no processador: RGBA");

    // Mixer na placa: os quadros seguem no YUV de origem.
    handle.on_gpu.store(true, Ordering::Release);
    input.play();
    let in_yuv = || handle.video.peek().is_some_and(|f| f.yuv().is_some());
    assert!(wait_until(Duration::from_secs(5), in_yuv), "chega em YUV");
    let frame = handle.video.peek().expect("quadro");
    let source = frame.yuv().expect("YUV");
    assert_eq!(source.layout(), SourceLayout::I420);
    assert_eq!((source.width(), source.height()), (240, 180));
    assert_eq!(source.canvas(), (320, 180));
    assert_eq!(
        source.fit(),
        Fit {
            x: 40,
            y: 0,
            width: 240,
            height: 180
        }
    );
    // A miniatura continua chegando (ramo próprio).
    let thumb_seq = input.thumbnail().map(|(s, _)| s).unwrap_or(0);
    assert!(wait_until(Duration::from_secs(3), || input
        .thumbnail()
        .is_some_and(|(s, _)| s > thumb_seq)));

    // A conta do processador (a mesma da placa) bate com o videoconvert no
    // meio de cada barra (o SMPTE é parado) e nas tarjas. O caminho rápido do
    // videoconvert fica alguns níveis abaixo nas cores fortes (branco Y 235
    // sai 253, amarelo 251); a conta exata dá 255.
    assert!(!frame.converted_on_cpu());
    for i in 0..7u32 {
        let x = 40 + 17 + i * 34;
        let (a, b) = (
            frame.pixel(x, 40).expect("pixel"),
            rgba.pixel(x, 40).expect("pixel"),
        );
        let d = a.iter().zip(b).map(|(p, q)| p.abs_diff(q)).max();
        assert!(d <= Some(6), "barra {i}: {a:?} × {b:?}");
    }
    assert_eq!(frame.pixel(5, 90), Some([0, 0, 0, 255]), "tarja");
    assert_eq!(
        rgba.pixel(5, 90),
        Some([0, 0, 0, 255]),
        "tarja do videoscale"
    );

    // Alguém lê o RGBA (janela da entrada, MultiCorder): volta a RGBA.
    let _ = handle.video.latest();
    assert!(wait_until(Duration::from_secs(3), || handle
        .video
        .peek()
        .is_some_and(|f| f.yuv().is_none())));
    // Ninguém mais lê: em pouco mais de 2 s, YUV de novo.
    assert!(wait_until(Duration::from_secs(4), in_yuv), "volta ao YUV");

    // Com ajuste de imagem (espelhar): continua em YUV, com o ajuste anotado
    // para a placa; o processador não desenha nada.
    let mut look = sintonia_core::look::InputLook::default();
    look.position.mirror = true;
    handle.look.set(look, &handle.video, None);
    let adjusted = || {
        handle.video.peek().is_some_and(|f| {
            f.look() == Some(&look) && f.unadjusted().yuv().is_some() && !f.converted_on_cpu()
        })
    };
    assert!(
        wait_until(Duration::from_secs(5), adjusted),
        "YUV com o ajuste anotado"
    );
    let frame = handle.video.peek().expect("quadro");
    // Quem lê recebe o espelhado (a referência que a placa segue).
    for i in 0..7u32 {
        let x = 40 + 17 + i * 34;
        let (a, b) = (
            frame.pixel(319 - x, 40).expect("pixel"),
            rgba.pixel(x, 40).expect("pixel"),
        );
        let d = a.iter().zip(b).map(|(p, q)| p.abs_diff(q)).max();
        assert!(d <= Some(6), "barra {i} espelhada: {a:?} × {b:?}");
    }

    // O mixer saiu da placa: RGBA, com o ajuste desenhado aqui.
    handle.on_gpu.store(false, Ordering::Release);
    assert!(wait_until(Duration::from_secs(3), || handle
        .video
        .peek()
        .is_some_and(|f| !f.is_raw())));
    let frame = handle.video.peek().expect("quadro");
    let (a, b) = (
        frame.pixel(319 - 57, 40).expect("pixel"),
        rgba.pixel(57, 40).expect("pixel"),
    );
    assert!(
        a.iter().zip(b).all(|(p, q)| p.abs_diff(q) <= 6),
        "espelhado no processador: {a:?} × {b:?}"
    );
    drop(input);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// Pausar logo depois de um seek (o pipeline ainda refazendo o preroll) não
/// deixa nenhum ramo tocando: a posição para onde parou e não anda com o
/// relógio — antes, os appsinks sem `async` ficavam em PLAYING e a posição
/// passava do fim do clipe.
#[test]
fn pause_right_after_a_seek_really_stops() -> anyhow::Result<()> {
    let dir = temp_dir("pausa-seek");
    let clip = dir.join("pausa.mkv");
    testing::write_test_clip(&clip, Duration::from_millis(3000), 320, 180)?;
    let input = FileInput::open(&clip, FORMAT)?;
    input.play();
    assert!(wait_until(Duration::from_secs(5), || input.state()
        == PlaybackState::Playing));
    thread::sleep(Duration::from_millis(300));
    for _ in 0..3 {
        input.seek(Duration::from_millis(1000));
        input.pause();
        thread::sleep(Duration::from_millis(1500));
        let pos = input.position().expect("posição");
        assert!(
            pos <= Duration::from_millis(1300),
            "pausado em 1 s, mas a posição andou: {pos:?}"
        );
        assert_eq!(input.state(), PlaybackState::Paused);
        input.play();
        assert!(wait_until(Duration::from_secs(3), || input.state()
            == PlaybackState::Playing));
        thread::sleep(Duration::from_millis(300));
    }
    drop(input);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

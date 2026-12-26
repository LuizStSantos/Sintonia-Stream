//! Soak: liga quase tudo da engine e repete por vários minutos, procurando
//! travamentos, vazamentos (memória, threads, entradas) e regressões entre os
//! recursos (ex.: transmitir + gravar + vertical + MultiCorder ao mesmo tempo).
//!
//! Não roda no `cargo test` comum (é `#[ignore]`). Para rodar:
//!
//! ```text
//! SINTONIA_SOAK_MINUTOS=5 cargo test -p sintonia-engine --release --test soak -- --ignored --nocapture
//! ```
//!
//! O workflow **Soak** do GitHub (`.github/workflows/soak.yml`) roda isto
//! agendado e sob demanda, em Linux e Windows (macOS opcional).
//!
//! **Regra: recurso novo na engine = etapa nova em [`ETAPAS`]** (e, se for só
//! de tela, um passo no `scripts/soak/interface.sh`). Uma etapa exercita o
//! recurso de verdade, confere o resultado e deixa tudo como encontrou.
//!
//! Variáveis:
//! - `SINTONIA_SOAK_MINUTOS` — duração (padrão 2; sempre pelo menos 2 rodadas);
//! - `SINTONIA_SOAK_RELATORIO` — arquivo Markdown com o relatório;
//! - `SINTONIA_SOAK_MAX_MEMORIA_MB` — crescimento de memória aceito (padrão 400);
//! - `SINTONIA_SOAK_MAX_THREADS` — crescimento de threads aceito (padrão 80);
//! - `SINTONIA_SOAK_TRAVOU_S` — uma etapa parada há mais que isso = travou (padrão 180).

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::{Read, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use parking_lot::Mutex;
use sintonia_core::audio::ChannelMode;
use sintonia_core::automation::{
    Action, AutomationRule, AutomationSettings, HttpMethod, Step, TelaCheiaMostra, Trigger,
};
use sintonia_core::capture::{AudioChoice, CaptureRequest, VideoChoice};
use sintonia_core::look::{InputLook, KeyMode, KeySettings, Position};
use sintonia_core::overlay::{
    Animation, DataSourceConfig, DataSourceKind, FieldBinding, LayerKind, OverlayLayer,
    OverlayModel, ScrollDirection, Shape, VideoFit,
};
use sintonia_core::safe_area::{SafeAreaMode, VerticalMapping};
use sintonia_core::settings::{RecordingContainer, Settings, StreamProtocol};
use sintonia_core::state::{OutputState, PlaybackState};
use sintonia_core::transition::ClickAction;
use sintonia_core::vertical::{StreamFormat, VerticalModel};
use sintonia_core::{InputId, TransitionConfig, TransitionKind, VideoFormat};
use sintonia_engine::{Engine, PlaylistItem, PlaylistOptions, PresetEvent, ScreenRequest};
use sintonia_media::testing;

const CAM_A: &str = "Câmera A";
const CAM_B: &str = "Câmera B";
const MIC: &str = "Microfone";
const VT: &str = "VT Abertura";
const LOGO: &str = "Logo";
const LETTERING: &str = "Lettering";
const SRT: &str = "Retorno SRT";
const RETORNO_RTMP: &str = "Retorno RTMP (MediaMTX)";
const RETORNO_RTSP: &str = "Retorno RTSP (MediaMTX)";
/// Chave de mentira: não pode aparecer em nada que a interface mostra.
const STREAM_KEY: &str = "chave-secreta-do-soak-8231";
/// Destinos 2, 3 e 4 (índices 1–3) no MediaMTX: RTMP, SRT e RTMP vertical.
/// No RTMP a chave vira o fim do caminho; no SRT, o `streamid`.
const MTX_RTMP_KEY: &str = "chave-rtmp-soak-4471";
const MTX_SRT_KEY: &str = "chave-srt-soak-9012";
const MTX_VERTICAL_KEY: &str = "chave-vertical-soak-3307";
const MTX_DESTINOS: [usize; 3] = [1, 2, 3];

type Etapa = fn(&mut Soak) -> anyhow::Result<Option<String>>;

/// Cada recurso, na ordem em que roda a cada rodada. `Ok(Some(motivo))` =
/// ignorada neste computador (ex.: sem plugin SRT).
const ETAPAS: &[(&str, Etapa)] = &[
    (
        "Abrir e fechar entradas (vídeo, imagem, gerador)",
        abrir_e_fechar,
    ),
    (
        "Cut, Quick Play, transições 1–4 e T-bar",
        cortes_e_transicoes,
    ),
    ("Fade To Black", fade_to_black),
    ("Overlays 1–4 (Output e só Preview)", overlays),
    (
        "Títulos e Composer (imagem do tamanho do projeto, fonte do computador por estilo)",
        titulos_e_composer,
    ),
    (
        "Fontes de dados: título acompanha a linha atual, fica numa linha fixa e volta",
        fontes_de_dados,
    ),
    (
        "Composer: camada Entrada (câmera e logo lado a lado, no ar, com som das camadas ou de outra entrada)",
        composer_camada_entrada,
    ),
    (
        "Composer: fonte do computador, formas (estrela, círculo vazado) e texto correndo",
        composer_fontes_formas_letreiro,
    ),
    (
        "Composer: tocar a animação na tela e campo já ligado a uma fonte (título novo vem ligado)",
        composer_tocar_e_ligacoes,
    ),
    ("Mídia: play, pausa, seek, loop, Mark In/Out", midia),
    ("Categorias, nome, ordem e minimizar", organizacao),
    (
        "Clique da entrada (Preview, Cut, efeito próprio, overlay)",
        clique,
    ),
    (
        "Configurações da entrada (cor, chroma/luma key, posição)",
        configuracoes_da_entrada,
    ),
    (
        "Áudio: volume, mudo, som de outra entrada (microfone ou outra câmera), master",
        audio,
    ),
    ("Gravação", gravacao),
    (
        "Transmissão SRT (chave escondida) + entrada SRT",
        transmissao_srt,
    ),
    (
        "MediaMTX: RTMP, SRT e vertical juntos, retorno RTMP/RTSP e reconexão",
        transmissao_mediamtx,
    ),
    (
        "Saída vertical 9:16 (3 modelos + gravação vertical)",
        vertical,
    ),
    ("MultiCorder", multicorder),
    ("PlayLists (com Mark In/Out do VT)", playlists),
    (
        "Automação (regras, executar agora, trocar a tela cheia)",
        automacao,
    ),
    (
        "Automação: chamar a API de outro programa (POST com chave no cabeçalho, GET, erro 409)",
        automacao_chamar_api,
    ),
    (
        "Automação: ligar e desligar o Ouvir no computador",
        automacao_ouvir,
    ),
    ("Presets: salvar e abrir", presets),
    (
        "Externa (NDI/SDI): todas as marcadas e uma saída pelo nome",
        externa,
    ),
    ("Composer: exportar e importar modelos", pacote_de_modelos),
    ("Configurações: áreas seguras e categorias", configuracoes),
    (
        "Navegador: página, som, clique, navegar, voltar e fechar o auxiliar (sem processo sobrando)",
        navegador,
    ),
    (
        "Câmera: sinal recebido, tamanho, fps e formato (troca com a entrada aberta)",
        camera_formato,
    ),
    (
        "Overlay: camada travada (só a automação e a PlayList mexem)",
        camada_travada,
    ),
    (
        "Placa de vídeo: listar, testar o mixer (placa = processador) e só processador",
        placa_de_video,
    ),
    (
        "Mixer na placa: transições, camadas e FTB na placa, VT subindo em YUV e convertido na placa, com ajuste de imagem aplicado na placa, um clipe entrelaçado (1080i) desentrelaçado na placa, a vertical 9:16 (3 modelos) desenhada na placa, gravando em NV12 e com o NDI em UYVY, e de volta ao processador",
        mixer_na_placa,
    ),
    (
        "Interface na placa: a janela abre a placa do mixer e mostra o Preview e o Output direto dela (só enquanto olha), e a foto pega o Output de verdade",
        interface_na_placa,
    ),
];

#[test]
#[ignore = "longo: rode com --ignored (workflow Soak)"]
fn soak() -> anyhow::Result<()> {
    // Avisos e erros das entradas/saídas (com o detalhe do GStreamer) no log
    // do soak: sem isto, uma falha só aparece como "Internal data stream error".
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_target(false)
        .try_init();
    let minutes: f64 = env_num("SINTONIA_SOAK_MINUTOS", 2.0);
    let max_mem_mb: f64 = env_num("SINTONIA_SOAK_MAX_MEMORIA_MB", 400.0);
    let max_threads: f64 = env_num("SINTONIA_SOAK_MAX_THREADS", 80.0);
    let hang_s: f64 = env_num("SINTONIA_SOAK_TRAVOU_S", 180.0);
    let report_path = std::env::var_os("SINTONIA_SOAK_RELATORIO").map(PathBuf::from);
    let deadline = Instant::now() + Duration::from_secs_f64(minutes * 60.0);

    let mut soak = Soak::new()?;
    let current = Arc::new(Mutex::new(("preparação".to_owned(), Instant::now())));
    watchdog(
        current.clone(),
        Duration::from_secs_f64(hang_s),
        report_path.clone(),
    );

    let mut stats: Vec<Stat> = ETAPAS.iter().map(|_| Stat::default()).collect();
    let mut health = Health::default();
    let started = Instant::now();
    while soak.round < 2 || Instant::now() < deadline {
        soak.round += 1;
        for ((name, step), stat) in ETAPAS.iter().zip(stats.iter_mut()) {
            *current.lock() = ((*name).to_owned(), Instant::now());
            let t0 = Instant::now();
            let result = step(&mut soak);
            let took = t0.elapsed();
            stat.record(soak.round, took, &result);
            match result {
                Ok(None) => println!("[{}] ok {name} ({took:.1?})", soak.round),
                Ok(Some(why)) => println!("[{}] ignorada {name}: {why}", soak.round),
                Err(e) => {
                    println!("[{}] FALHOU {name}: {e:#}", soak.round);
                    // Volta a um estado conhecido para a próxima etapa.
                    soak.tidy();
                }
            }
        }
        *current.lock() = ("verificação da rodada".to_owned(), Instant::now());
        health.check(&soak);
        soak.last_frames = soak.mixer_frames();
        println!(
            "[{}] rodada ok em {:.0?} · {}",
            soak.round,
            started.elapsed(),
            health.last_line()
        );
    }
    *current.lock() = ("encerramento".to_owned(), Instant::now());

    let problems = health.verdict(max_mem_mb, max_threads);
    let failures: usize = stats.iter().map(|s| s.failures).sum();
    let report = report(&soak, &stats, &health, &problems, started.elapsed());
    println!("{report}");
    if let Some(path) = &report_path {
        std::fs::write(path, &report).context("salvar o relatório")?;
    }
    soak.engine.shutdown();
    let _ = std::fs::remove_dir_all(&soak.dir);
    if failures > 0 || !problems.is_empty() {
        bail!(
            "soak reprovado: {failures} falha(s) em etapas; {}",
            if problems.is_empty() {
                "saúde ok".to_owned()
            } else {
                problems.join("; ")
            }
        );
    }
    Ok(())
}

// ------------------------------------------------------------------ montagem

struct Soak {
    engine: Engine,
    dir: PathBuf,
    round: u32,
    clip: PathBuf,
    image: PathBuf,
    /// Entradas que ficam abertas o tempo todo (pelo título).
    base: Vec<&'static str>,
    srt: Option<String>,
    /// Servidor de verdade para as transmissões (ver [`MediaMtx`]).
    mediamtx: Option<MediaMtx>,
    last_frames: u64,
}

impl Soak {
    fn new() -> anyhow::Result<Self> {
        let dir = std::env::temp_dir().join(format!("sintonia-soak-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let clip = dir.join("vinheta.mkv");
        let image = dir.join("logo.png");
        testing::write_test_clip(&clip, Duration::from_secs(4), 320, 180)?;
        testing::write_test_image(&image, 160, 160, "ball")?;

        let port = 21_000 + (std::process::id() % 9_000) as u16;
        let mut s = Settings {
            video: VideoFormat::new(320, 180, 30, 1),
            ..Settings::default()
        };
        // O soak não toca o áudio do computador.
        s.audio.monitor.enabled = false;
        s.recording.directory = dir.join("gravacoes");
        s.recording.container = RecordingContainer::Mkv;
        s.recording.encoder.video_bitrate_kbps = 600;
        s.multicorder.directory = dir.join("multicorder");
        s.multicorder.container = RecordingContainer::Mkv;
        s.multicorder.encoder.video_bitrate_kbps = 500;
        s.multicorder.inputs = vec![CAM_A.into(), CAM_B.into()];
        s.multicorder.include_output = true;
        s.vertical.record = true;
        let d = &mut s.stream.destinations[0];
        d.enabled = true;
        d.name = "SRT local".into();
        d.protocol = StreamProtocol::Srt;
        d.url = format!("srt://127.0.0.1:{port}");
        d.stream_key = STREAM_KEY.into();
        d.auto_reconnect = true;
        d.encoder.video_bitrate_kbps = 600;
        let mediamtx = MediaMtx::from_env();
        if let Some(mtx) = &mediamtx {
            for (i, name, protocol, url, key, format) in [
                (
                    1,
                    "MediaMTX RTMP",
                    StreamProtocol::Rtmp,
                    format!("rtmp://{}:1935/sintonia", mtx.host),
                    MTX_RTMP_KEY.to_owned(),
                    StreamFormat::Horizontal,
                ),
                (
                    2,
                    "MediaMTX SRT",
                    StreamProtocol::Srt,
                    format!("srt://{}:8890", mtx.host),
                    format!("publish:sintonia/{MTX_SRT_KEY}"),
                    StreamFormat::Horizontal,
                ),
                (
                    3,
                    "MediaMTX vertical",
                    StreamProtocol::Rtmp,
                    format!("rtmp://{}:1935/sintonia", mtx.host),
                    MTX_VERTICAL_KEY.to_owned(),
                    StreamFormat::Vertical,
                ),
            ] {
                let d = &mut s.stream.destinations[i];
                d.enabled = true;
                d.name = name.into();
                d.protocol = protocol;
                d.url = url;
                d.stream_key = key;
                d.format = format;
                d.auto_reconnect = true;
                d.encoder.video_bitrate_kbps = 500;
            }
        }
        let engine = Engine::new(s, None)?;

        let gen_ = |title: &str, video: bool, tone: bool| {
            engine.add_capture_input(&CaptureRequest {
                video: video.then_some(VideoChoice::ColorBars),
                audio: if tone {
                    AudioChoice::Tone
                } else {
                    AudioChoice::None
                },
                title: Some(title.into()),
            })
        };
        gen_(CAM_A, true, true)?;
        gen_(CAM_B, true, false)?;
        gen_(MIC, false, true)?;
        let vt = engine.add_file_input(&clip)?;
        engine.rename_input(vt, VT)?;
        let logo = engine.add_file_input(&image)?;
        engine.rename_input(logo, LOGO)?;
        let model = engine.overlay_settings().models[0].id;
        let title = engine.add_title_input(model)?;
        engine.rename_input(title, LETTERING)?;
        let mut base = vec![CAM_A, CAM_B, MIC, VT, LOGO, LETTERING];
        // Recebe a própria transmissão: testa a entrada SRT e a saída juntas.
        let srt = match engine.add_capture_input(&CaptureRequest {
            video: Some(VideoChoice::Url(format!(
                "srt://127.0.0.1:{port}?mode=listener"
            ))),
            audio: AudioChoice::Embedded,
            title: Some(SRT.into()),
        }) {
            Ok(_) => {
                base.push(SRT);
                None
            }
            Err(e) => Some(format!("sem SRT neste computador ({e})")),
        };
        let soak = Self {
            engine,
            dir,
            round: 0,
            clip,
            image,
            base,
            srt,
            mediamtx,
            last_frames: 0,
        };
        soak.wait_media_ready(Duration::from_secs(30))?;
        Ok(soak)
    }

    fn id(&self, title: &str) -> anyhow::Result<InputId> {
        self.engine
            .input_by_title(title)
            .with_context(|| format!("entrada \"{title}\" sumiu"))
    }

    /// As entradas de vídeo/áudio da base já abriram.
    fn wait_media_ready(&self, timeout: Duration) -> anyhow::Result<()> {
        wait(timeout, "entradas da base abrirem", || {
            let inputs = self.engine.inputs();
            [CAM_A, CAM_B, VT, LOGO, LETTERING].iter().all(|t| {
                inputs
                    .iter()
                    .any(|i| i.title == *t && i.has_video && !is_error(&i.state))
            }) && inputs.iter().any(|i| i.title == MIC && i.has_audio)
        })
    }

    /// Depois de uma falha: para o que estiver ligado e volta ao básico.
    fn tidy(&self) {
        let e = &self.engine;
        e.stop_recording();
        e.stop_multicorder();
        e.stop_streaming();
        e.stop_external();
        e.playlist_stop();
        e.overlay_out_all();
        let _ = e.set_automation_enabled(false);
        let _ = e.set_vertical_enabled(false);
        if e.mixer_status().ftb_active {
            e.toggle_fade_to_black();
        }
        e.set_tbar(0.0);
        for input in e.inputs() {
            if !e.input_look(input.id).is_ok_and(|l| l.is_neutral()) {
                let _ = e.set_input_look(input.id, InputLook::default());
            }
        }
    }

    fn mixer_frames(&self) -> u64 {
        self.engine.mixer_status().stats.frame_count
    }
}

// ------------------------------------------------------------------ etapas

fn abrir_e_fechar(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let before = e.inputs().len();
    let clip = e.add_file_input(&s.clip)?;
    let image = e.add_file_input(&s.image)?;
    let bars = e.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::ColorBars),
        audio: AudioChoice::Tone,
        title: Some(format!("Gerador {}", s.round)),
    })?;
    wait(Duration::from_secs(15), "entradas novas abrirem", || {
        let inputs = e.inputs();
        [clip, image, bars].iter().all(|id| {
            inputs
                .iter()
                .any(|i| i.id == *id && i.has_video && e.input_thumbnail(*id).is_some())
        })
    })?;
    for id in [clip, image, bars] {
        e.remove_input(id)?;
    }
    let after = e.inputs().len();
    if after != before {
        bail!("eram {before} entradas e ficaram {after}");
    }
    Ok(None)
}

fn cortes_e_transicoes(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let (a, b) = (s.id(CAM_A)?, s.id(CAM_B)?);
    e.set_preview(Some(b));
    e.cut();
    wait_program(e, b, "Cut")?;
    let mut target = a;
    for slot in 0..4 {
        e.set_preview(Some(target));
        e.transition_slot(slot);
        wait_program(e, target, &format!("transição {}", slot + 1))?;
        target = if target == a { b } else { a };
    }
    e.set_preview(Some(target));
    e.quick_play();
    wait_program(e, target, "Quick Play")?;
    let other = if target == a { b } else { a };
    e.set_preview(Some(other));
    for p in [0.2, 0.45, 0.7, 0.9, 1.0] {
        e.set_tbar(p);
        thread::sleep(Duration::from_millis(40));
    }
    e.set_tbar(0.0);
    wait_program(e, other, "T-bar")?;
    e.set_preview(Some(target));
    e.transition(TransitionConfig::new(TransitionKind::Zoom, 200));
    wait_program(e, target, "transição direta")?;
    Ok(None)
}

fn fade_to_black(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    e.toggle_fade_to_black();
    wait(Duration::from_secs(8), "FTB escurecer", || {
        let m = e.mixer_status();
        m.ftb_active && m.ftb_level >= 0.99
    })?;
    e.toggle_fade_to_black();
    wait(Duration::from_secs(8), "FTB voltar", || {
        let m = e.mixer_status();
        !m.ftb_active && m.ftb_level <= 0.01
    })
    .map(|()| None)
}

fn overlays(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let (logo, title) = (s.id(LOGO)?, s.id(LETTERING)?);
    for ch in 0..4 {
        e.overlay_toggle_input(ch, if ch % 2 == 0 { title } else { logo })?;
    }
    wait(Duration::from_secs(8), "as 4 camadas entrarem", || {
        e.mixer_status()
            .overlays
            .iter()
            .all(|o| o.input.is_some() && o.level >= 0.99)
    })?;
    e.overlay_out(1)?;
    e.overlay_out_all();
    wait(Duration::from_secs(8), "as camadas saírem", || {
        e.mixer_status().overlays.iter().all(|o| o.input.is_none())
    })?;
    // Só no Preview: entra na próxima transição.
    e.overlay_preview_toggle(0, logo)?;
    if e.mixer_status().overlays[0].preview != Some(logo) {
        bail!("overlay só no Preview não ficou marcado");
    }
    e.overlay_preview_toggle(0, logo)?;
    if e.mixer_status().overlays[0].preview.is_some() {
        bail!("overlay só no Preview não desmarcou");
    }
    Ok(None)
}

fn titulos_e_composer(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let title = s.id(LETTERING)?;
    let fields = e.title_fields(title).context("campos do título")?;
    let field = fields.fields.first().context("modelo sem campos")?.clone();
    let text = format!("Rodada {}", s.round);
    let mut typed = BTreeMap::new();
    typed.insert(field.clone(), text.clone());
    e.set_title_text(title, typed)?;
    wait(Duration::from_secs(5), "o texto do título mudar", || {
        e.title_fields(title)
            .is_some_and(|f| f.values.get(&field) == Some(&text))
    })?;
    let mut model = e.overlay_settings().models[0].clone();
    // Arte do tamanho do projeto escolhida numa camada Imagem ocupa a tela
    // inteira (o Composer lê o tamanho do arquivo e ajusta a camada).
    let f = e.format();
    let art = s.dir.join("arte-do-projeto.png");
    if !art.exists() {
        testing::write_test_image(&art, f.width, f.height, "smpte")?;
    }
    let mut layer = OverlayLayer::new(model.next_layer_id(), LayerKind::Image);
    layer.fit_image(image::image_dimensions(&art)?, (f.width, f.height), true);
    if (layer.x, layer.y, layer.width, layer.height) != (0.0, 0.0, 100.0, 100.0) {
        bail!(
            "imagem do tamanho do projeto não ocupou a tela: {} {} {} {}",
            layer.x,
            layer.y,
            layer.width,
            layer.height
        );
    }
    layer.image = Some(art);
    model.layers.insert(0, layer);
    // Fonte do computador por estilo ("Gotham Bold"): cada rodada usa um nome
    // da lista, que conta como instalado e desenha o título.
    if let Some(name) = e
        .system_fonts()
        .and_then(|names| names.get(s.round as usize % names.len().max(1)))
    {
        if e.system_font_installed(name) != Some(true) {
            bail!("a fonte {name} está na lista mas não conta como instalada");
        }
        if let Some(text) = model.layers.iter_mut().find(|l| l.kind == LayerKind::Text) {
            text.font_name = name.clone();
        }
    }
    let before = e.composer_frame().map_or(0, |(seq, _)| seq);
    let mut values = HashMap::new();
    values.insert(field, text);
    e.composer_render(model, values);
    wait(Duration::from_secs(5), "o Composer desenhar", || {
        e.composer_frame().is_some_and(|(seq, _)| seq > before)
    })?;
    Ok(None)
}

/// Um modelo com um campo já ligado a uma fonte de dados (no Composer): o
/// título novo feito com ele começa ligado e mostra o dado. A tela do Composer
/// toca a animação (entrada, no ar, saída), para sozinha, repete e para com
/// "Parar". Modelo, fonte e título saem no fim.
fn composer_tocar_e_ligacoes(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let mut ov = e.overlay_settings();
    let source = ov.next_source_id();
    ov.sources.push(DataSourceConfig {
        id: source,
        name: format!("Soak prévia {}", s.round),
        kind: DataSourceKind::Csv {
            url: String::new(),
            text: "nome\nPrimeira\nSegunda\n".into(),
            header: Default::default(),
        },
        refresh_secs: 0,
        auto_next_secs: 0,
    });
    let mut model = ov.models.first().context("sem modelos")?.clone();
    let field = model.fields().first().context("modelo sem campos")?.clone();
    model.id = ov.next_model_id();
    model.name = format!("Soak ligado {}", s.round);
    model.bindings.clear();
    model.bindings.insert(
        field.clone(),
        FieldBinding {
            source,
            column: "nome".into(),
            row: None,
        },
    );
    for l in &mut model.layers {
        l.anim_in = Animation::Fade;
        l.anim_out = Animation::Fade;
        l.anim_ms = 200;
        l.delay_ms = 0;
    }
    ov.models.push(model.clone());
    e.save_overlay_settings(ov)?;
    let title = e.add_title_input(model.id)?;
    wait(
        Duration::from_secs(5),
        "o título novo mostrar o dado da fonte ligada no modelo",
        || {
            e.title_fields(title)
                .and_then(|f| f.values.get(&field).cloned())
                .as_deref()
                == Some("Primeira")
        },
    )?;

    let mut values = HashMap::new();
    values.insert(field, "Primeira".to_owned());
    e.composer_render(model.clone(), values);
    wait(Duration::from_secs(5), "o Composer desenhar", || {
        e.composer_frame().is_some()
    })?;
    let before = e.composer_frame().map_or(0, |(seq, _)| seq);
    e.composer_play(false);
    if !e.composer_playing() {
        bail!("a tela do Composer não começou a tocar");
    }
    wait(
        Duration::from_secs(10),
        "a animação do Composer terminar",
        || !e.composer_playing(),
    )?;
    let drawn = e.composer_frame().map_or(0, |(seq, _)| seq) - before;
    if drawn < 10 {
        bail!("a animação do Composer desenhou só {drawn} quadros");
    }
    e.composer_play(true);
    thread::sleep(Duration::from_millis(300));
    e.composer_stop();
    if e.composer_playing() {
        bail!("\"Parar\" não parou a animação do Composer");
    }
    e.composer_idle();

    e.remove_input(title)?;
    let mut ov = e.overlay_settings();
    ov.models.retain(|m| m.id != model.id);
    ov.sources.retain(|d| d.id != source);
    e.save_overlay_settings(ov)?;
    Ok(None)
}

/// Uma fonte de dados (CSV colado) ligada ao Lettering: o campo acompanha a
/// linha atual da fonte (◀ ▶), fica preso numa linha fixa (que não muda com a
/// linha atual) e volta a acompanhar; a fonte sai no fim.
fn fontes_de_dados(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let title = s.id(LETTERING)?;
    let fields = e.title_fields(title).context("campos do título")?;
    let field = fields.fields.first().context("modelo sem campos")?.clone();
    let mut ov = e.overlay_settings();
    let source = ov.next_source_id();
    ov.sources.push(DataSourceConfig {
        id: source,
        name: format!("Soak {}", s.round),
        kind: DataSourceKind::Csv {
            url: String::new(),
            text: "valor\nUm\nDois\nTrês\n".into(),
            header: Default::default(),
        },
        refresh_secs: 0,
        auto_next_secs: 0,
    });
    e.save_overlay_settings(ov)?;
    e.set_title_binding(
        title,
        &field,
        Some(FieldBinding {
            source,
            column: "valor".into(),
            row: None,
        }),
    )?;
    let value = || {
        e.title_fields(title)
            .and_then(|f| f.values.get(&field).cloned())
    };
    wait(
        Duration::from_secs(5),
        "o título mostrar a 1ª linha da fonte",
        || value().as_deref() == Some("Um"),
    )?;
    e.data_next_row(source);
    if value().as_deref() != Some("Dois") {
        bail!("o título não acompanhou a linha atual: {:?}", value());
    }
    e.set_title_source_row(title, source, Some(2))?;
    e.data_prev_row(source);
    if value().as_deref() != Some("Três") {
        bail!(
            "a linha fixa mudou com a linha atual da fonte: {:?}",
            value()
        );
    }
    e.set_title_source_row(title, source, None)?;
    if value().as_deref() != Some("Um") {
        bail!("o título não voltou a acompanhar a fonte: {:?}", value());
    }
    e.set_title_binding(title, &field, None)?;
    let mut ov = e.overlay_settings();
    ov.sources.retain(|d| d.id != source);
    e.save_overlay_settings(ov)?;
    Ok(None)
}

/// Um modelo com a Câmera A na metade esquerda e o Logo na direita (camadas
/// Entrada, esticadas): o título mostra o vídeo de cada uma no lugar certo,
/// vai ao ar e sai; o modelo é apagado no fim.
fn composer_camada_entrada(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let (cam, logo, mic) = (s.id(CAM_A)?, s.id(LOGO)?, s.id(MIC)?);
    let number = |id: InputId| {
        e.inputs()
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| u32::try_from(i.number).ok())
            .context("entrada sumiu")
    };
    let side = |layer: u32, input: u32, x: f32| OverlayLayer {
        x,
        y: 0.0,
        width: 50.0,
        height: 100.0,
        input,
        fit: VideoFit::Esticar,
        border: 0.0,
        anim_in: Animation::None,
        anim_out: Animation::None,
        ..OverlayLayer::new(layer, LayerKind::Input)
    };
    let mut overlays = e.overlay_settings();
    let model_id = overlays.next_model_id();
    overlays.models.push(OverlayModel {
        id: model_id,
        name: format!("Lado a lado {}", s.round),
        layers: vec![side(1, number(cam)?, 0.0), side(2, number(logo)?, 50.0)],
        ..OverlayModel::default()
    });
    e.save_overlay_settings(overlays)?;
    let title = e.add_title_input(model_id)?;
    let result = (|| {
        // Pixel do título vs. pixel da entrada no ponto correspondente.
        let matches = |fx: f32, source: InputId, sx: f32| {
            let (Some((_, t)), Some((_, f))) = (e.input_frame(title), e.input_frame(source)) else {
                return false;
            };
            let at = |frame: &sintonia_core::VideoFrame, x: f32| {
                frame.pixel((x * frame.width() as f32) as u32, frame.height() / 2)
            };
            match (at(&t, fx), at(&f, sx)) {
                (Some(a), Some(b)) => a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 40),
                _ => false,
            }
        };
        wait(
            Duration::from_secs(10),
            "o modelo mostrar a câmera (esquerda) e o logo (direita)",
            || matches(0.25, cam, 0.5) && matches(0.75, logo, 0.5),
        )?;
        // No ar: o título segue desenhando o vídeo ao vivo.
        e.cut_input(title);
        wait_program(e, title, "o modelo com as entradas ir ao ar")?;
        let before = e.input_frame(title).map_or(0, |(seq, _)| seq);
        wait(Duration::from_secs(5), "o modelo redesenhar no ar", || {
            e.input_frame(title)
                .is_some_and(|(seq, _)| seq > before + 5)
        })?;
        // Som das camadas: o título no ar (a câmera A, que tem tom, não) só
        // soa com o som das entradas do modelo ligado.
        e.set_muted(mic, true)?;
        let loud = || {
            e.mixer_status()
                .master_levels
                .iter()
                .fold(0.0f32, |a, b| a.max(*b))
        };
        wait(
            Duration::from_secs(5),
            "o título no ar ficar sem som (som das camadas desligado)",
            || loud() < 0.01,
        )?;
        e.set_layers_audio(title, true)?;
        if !e.inputs().iter().any(|i| i.id == title && i.layers_audio) {
            bail!("o título não ficou com o som das camadas");
        }
        wait(
            Duration::from_secs(5),
            "o som da câmera A sair junto com o título no ar",
            || loud() > 0.02,
        )?;
        e.set_layers_audio(title, false)?;
        wait(
            Duration::from_secs(5),
            "o título no ar ficar sem som de novo",
            || loud() < 0.01,
        )?;
        // Som de qualquer outra entrada (aqui a câmera A, que tem vídeo): vai
        // junto com o título no ar.
        e.set_audio_source(title, Some(cam))?;
        if !e
            .inputs()
            .iter()
            .any(|i| i.id == title && i.audio_from == Some(cam) && !i.layers_audio)
        {
            bail!("o título não ficou com o som da câmera A");
        }
        wait(
            Duration::from_secs(5),
            "o som da câmera A sair com o título (som de outra entrada)",
            || loud() > 0.02,
        )?;
        e.set_audio_source(title, None)?;
        e.cut_input(cam);
        wait_program(e, cam, "a câmera voltar ao ar")
    })();
    let _ = e.set_muted(mic, false);
    e.remove_input(title)?;
    let mut overlays = e.overlay_settings();
    overlays.models.retain(|m| m.id != model_id);
    e.save_overlay_settings(overlays)?;
    result?;
    Ok(None)
}

/// Fontes do computador, formas e texto correndo: o desenho com uma fonte
/// instalada sai diferente do com a embutida; um título com uma estrela
/// vermelha, um círculo só com contorno azul e uma faixa de texto correndo
/// mostra as formas no lugar e o texto anda sozinho. O modelo é apagado no fim.
fn composer_fontes_formas_letreiro(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    wait(
        Duration::from_secs(60),
        "a lista das fontes do computador",
        || e.system_fonts().is_some(),
    )?;
    let installed = e.system_fonts().unwrap_or_default();
    const LATINAS: [&str; 6] = [
        "Arial",
        "Segoe UI",
        "Helvetica",
        "DejaVu Sans",
        "Liberation Sans",
        "Noto Sans",
    ];
    let font = LATINAS
        .iter()
        .find(|f| installed.iter().any(|n| n == *f))
        .map(|f| (*f).to_owned())
        .or_else(|| installed.first().cloned());
    let no_anim = |layer: OverlayLayer| OverlayLayer {
        anim_in: Animation::None,
        anim_out: Animation::None,
        ..layer
    };
    let band = |font_name: &str, scroll: ScrollDirection| {
        no_anim(OverlayLayer {
            x: 0.0,
            y: 80.0,
            width: 100.0,
            height: 14.0,
            text: "Sintonia Stream · texto correndo · ".into(),
            font_name: font_name.to_owned(),
            font_size: 8.0,
            fill: Some([0x14, 0x16, 0x1A, 0xFF]),
            scroll,
            scroll_speed: 400.0,
            ..OverlayLayer::new(3, LayerKind::Text)
        })
    };

    // 1. A fonte instalada é usada de verdade (o desenho muda).
    if let Some(font) = &font {
        let draw = |font_name: &str| -> anyhow::Result<Arc<sintonia_core::VideoFrame>> {
            let before = e.composer_frame().map_or(0, |(seq, _)| seq);
            e.composer_render(
                OverlayModel {
                    layers: vec![band(font_name, ScrollDirection::Static)],
                    ..OverlayModel::default()
                },
                HashMap::new(),
            );
            wait(Duration::from_secs(10), "o Composer desenhar", || {
                e.composer_frame().is_some_and(|(seq, _)| seq > before)
            })?;
            e.composer_frame()
                .map(|(_, f)| f)
                .context("o Composer não desenhou")
        };
        let system = draw(font)?;
        let builtin = draw("")?;
        let differ = system
            .data()
            .chunks_exact(4)
            .zip(builtin.data().chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        if differ < 50 {
            bail!("o texto com a fonte \"{font}\" saiu igual ao da fonte embutida");
        }
    }

    // 2. Formas e texto correndo num título.
    let star = no_anim(OverlayLayer {
        x: 5.0,
        y: 5.0,
        width: 20.0,
        height: 35.0,
        shape: Shape::Star,
        fill: Some([0xE4, 0x37, 0x2B, 0xFF]),
        ..OverlayLayer::new(1, LayerKind::Box)
    });
    let ring = no_anim(OverlayLayer {
        x: 60.0,
        y: 5.0,
        width: 20.0,
        height: 35.0,
        shape: Shape::Ellipse,
        fill: None,
        border: 3.0,
        color: [0x10, 0x60, 0xFF, 0xFF],
        ..OverlayLayer::new(2, LayerKind::Box)
    });
    let mut overlays = e.overlay_settings();
    let model_id = overlays.next_model_id();
    overlays.models.push(OverlayModel {
        id: model_id,
        name: format!("Formas e letreiro {}", s.round),
        layers: vec![
            star,
            ring,
            band(font.as_deref().unwrap_or(""), ScrollDirection::RightToLeft),
        ],
        ..OverlayModel::default()
    });
    e.save_overlay_settings(overlays)?;
    let title = e.add_title_input(model_id)?;
    let result = (|| {
        let frame = || e.input_frame(title).map(|(_, f)| f);
        let at = |f: &sintonia_core::VideoFrame, x: f32, y: f32| {
            f.pixel(
                (x / 100.0 * f.width() as f32) as u32,
                (y / 100.0 * f.height() as f32) as u32,
            )
        };
        wait(
            Duration::from_secs(10),
            "a estrela vermelha e o círculo vazado aparecerem",
            || {
                frame().is_some_and(|f| {
                    let red = at(&f, 15.0, 22.5)
                        .is_some_and(|[r, g, b, a]| r > 180 && g < 90 && b < 90 && a > 200);
                    let hollow = at(&f, 70.0, 22.5).is_some_and(|p| p[3] == 0);
                    let blue_edge = (0..30).any(|i| {
                        at(&f, 70.0, 5.0 + i as f32 * 0.1)
                            .is_some_and(|[r, _, b, a]| b > 180 && r < 90 && a > 200)
                    });
                    red && hollow && blue_edge
                })
            },
        )?;
        // Texto correndo: a faixa muda sozinha de um quadro para outro.
        let row = |f: &sintonia_core::VideoFrame| -> Vec<[u8; 4]> {
            (0..100).filter_map(|x| at(f, x as f32, 87.0)).collect()
        };
        let first = frame().map(|f| row(&f)).context("título sem quadro")?;
        wait(Duration::from_secs(5), "o texto correr", || {
            frame().is_some_and(|f| row(&f) != first)
        })
    })();
    e.remove_input(title)?;
    let mut overlays = e.overlay_settings();
    overlays.models.retain(|m| m.id != model_id);
    e.save_overlay_settings(overlays)?;
    result?;
    Ok(font
        .is_none()
        .then(|| "nenhuma fonte instalada: só formas e texto correndo".to_owned()))
}

fn midia(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let vt = s.id(VT)?;
    let (mark_in, mark_out) = (Duration::from_millis(600), Duration::from_millis(2600));
    e.set_looping(vt, true)?;
    e.set_marks(vt, Some(mark_in), Some(mark_out))?;
    e.restart(vt)?;
    e.play(vt)?;
    let info = |e: &Engine| e.inputs().into_iter().find(|i| i.id == vt);
    wait(
        Duration::from_secs(6),
        "o VT tocar dentro das marcas",
        || {
            info(e).is_some_and(|i| {
                i.state == PlaybackState::Playing
                    && i.position.is_some_and(|p| {
                        p + Duration::from_millis(100) >= mark_in
                            && p <= mark_out + Duration::from_millis(150)
                    })
            })
        },
    )?;
    e.seek(vt, Duration::from_millis(1500))?;
    e.pause(vt)?;
    e.toggle_play(vt)?;
    // Com loop e Mark Out, passa do fim do trecho e volta ao Mark In.
    thread::sleep(Duration::from_millis(1800));
    let i = info(e).context("VT sumiu")?;
    if i.position
        .is_some_and(|p| p > mark_out + Duration::from_millis(300))
    {
        bail!("passou do Mark Out: {:?}", i.position);
    }
    e.set_marks(vt, None, None)?;
    let i = info(e).context("VT sumiu")?;
    if i.mark_in.is_some() || i.mark_out.is_some() {
        bail!("as marcas não limparam");
    }
    e.pause(vt)?;
    Ok(None)
}

fn organizacao(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let vt = s.id(VT)?;
    let category = (s.round % 7 != 6).then_some((s.round % 7) as u8);
    e.set_input_category(vt, category);
    let got = e
        .inputs()
        .into_iter()
        .find(|i| i.id == vt)
        .map(|i| i.category);
    if got != Some(category) {
        bail!("categoria {category:?} virou {got:?}");
    }
    e.rename_input(vt, "VT temporário")?;
    e.rename_input(vt, VT)?;
    let index = e.inputs().iter().position(|i| i.id == vt).context("VT")?;
    e.move_input(vt, 0);
    if e.inputs().first().map(|i| i.id) != Some(vt) {
        bail!("mover para o começo não funcionou");
    }
    e.move_input(vt, index);
    e.set_input_collapsed(vt, true);
    e.set_input_collapsed(vt, false);
    Ok(None)
}

/// O que o clique na caixa faz (configurações da entrada): Preview, Cut, um
/// efeito próprio ou ligar/tirar numa camada de overlay.
fn clique(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let (a, b, logo) = (s.id(CAM_A)?, s.id(CAM_B)?, s.id(LOGO)?);
    let result = (|| -> anyhow::Result<()> {
        e.set_input_click(b, ClickAction::Preview);
        e.click_input(b)?;
        wait(Duration::from_secs(2), "o clique pôr no Preview", || {
            e.mixer_status().preview == Some(b)
        })?;
        e.set_input_click(a, ClickAction::Cut);
        e.click_input(a)?;
        wait_program(e, a, "o clique dar Cut")?;
        e.set_input_click(
            b,
            ClickAction::Efeito(TransitionConfig::new(TransitionKind::Wipe, 200)),
        );
        e.click_input(b)?;
        wait_program(e, b, "o clique levar ao ar com o efeito")?;
        e.set_input_click(logo, ClickAction::Overlay(3));
        let was_on = e.mixer_status().overlays[2].input == Some(logo);
        for round in 0..2 {
            e.click_input(logo)?;
            let want_on = (round == 0) != was_on;
            wait(
                Duration::from_secs(3),
                "o clique ligar/tirar o overlay 3",
                || {
                    let layer = &e.mixer_status().overlays[2];
                    (layer.input == Some(logo) && !layer.leaving) == want_on
                        && (want_on || layer.input.is_none())
                },
            )?;
        }
        Ok(())
    })();
    for id in [a, b, logo] {
        e.set_input_click(id, ClickAction::Preview);
    }
    result?;
    Ok(None)
}

fn configuracoes_da_entrada(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let (cam, logo, title) = (s.id(CAM_B)?, s.id(LOGO)?, s.id(LETTERING)?);
    let alpha_at = |id: InputId, fx: f32, fy: f32| {
        e.input_frame(id).and_then(|(_, f)| {
            let x = ((f.width() as f32 * fx) as u32).min(f.width() - 1);
            let y = ((f.height() as f32 * fy) as u32).min(f.height() - 1);
            f.pixel(x, y).map(|p| p[3])
        })
    };
    // A imagem escalada pode ter 254 no meio.
    let opaque = |a: Option<u8>| a.is_some_and(|a| a >= 250);
    // Conta-gotas e cor automática (as barras têm verde: pode achar ou não).
    if e.input_sample_color(cam, 0.5, 0.5).is_none() {
        bail!("conta-gotas não leu a cor da câmera");
    }
    let _ = e.input_auto_key_color(cam);

    // Recorte da metade esquerda: a borda esquerda fica transparente.
    let mut crop = InputLook::default();
    crop.position.crop[0] = 0.5;
    e.set_input_look(cam, crop)?;
    wait(
        Duration::from_secs(4),
        "recorte aparecer na câmera",
        || alpha_at(cam, 0.02, 0.5) == Some(0) && opaque(alpha_at(cam, 0.9, 0.5)),
    )?;

    // Um ajuste diferente a cada rodada, com a câmera no ar.
    let mut look = InputLook::default();
    match s.round % 4 {
        0 => {
            look.key.mode = KeyMode::Chroma;
            look.key.color = KeySettings::GREEN;
        }
        1 => {
            look.key.mode = KeyMode::Luma;
            look.colour.brightness = 0.1;
        }
        2 => look.position = Position::picture_in_picture((s.round / 4 % 4) as u8),
        _ => {
            look.position.rotate = 90.0;
            look.position.mirror = true;
            look.colour.saturation = 0.0;
            look.colour.contrast = 1.3;
        }
    }
    e.set_input_look(cam, look)?;
    if e.input_look(cam)? != look.clamped() {
        bail!("os ajustes da câmera não ficaram como pedido");
    }
    e.set_preview(Some(cam));
    e.cut();
    wait_program(e, cam, "câmera com ajustes no ar")?;
    let before = e.input_frame(cam).map(|(seq, _)| seq);
    wait(
        Duration::from_secs(3),
        "câmera com ajustes seguir rodando",
        || e.input_frame(cam).map(|(seq, _)| seq) > before,
    )?;

    // Imagem parada: o ajuste aparece sem quadro novo (redesenho).
    let mut half = InputLook::default();
    half.colour.opacity = 0.5;
    half.position.mirror = true;
    e.set_input_look(logo, half)?;
    wait(Duration::from_secs(4), "opacidade na imagem parada", || {
        alpha_at(logo, 0.5, 0.5).is_some_and(|a| (118..=136).contains(&a))
    })?;

    // Títulos não têm ajustes (o Composer cuida).
    if e.set_input_look(title, half).is_ok() {
        bail!("título aceitou configurações de imagem");
    }

    // Volta tudo ao normal.
    e.set_input_look(cam, InputLook::default())?;
    e.set_input_look(logo, InputLook::default())?;
    wait(Duration::from_secs(4), "câmera voltar ao normal", || {
        opaque(alpha_at(cam, 0.02, 0.5))
    })?;
    wait(Duration::from_secs(4), "imagem voltar ao normal", || {
        opaque(alpha_at(logo, 0.5, 0.5))
    })?;
    Ok(None)
}

fn audio(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let (b, mic) = (s.id(CAM_B)?, s.id(MIC)?);
    e.set_volume(mic, 0.5 + (s.round % 5) as f32 * 0.1)?;
    e.set_muted(mic, true)?;
    e.set_muted(mic, false)?;
    e.set_audio_follow_video(mic, s.round.is_multiple_of(2))?;
    e.set_audio_source(b, Some(mic))?;
    let linked = e
        .inputs()
        .into_iter()
        .find(|i| i.id == b)
        .and_then(|i| i.audio_from);
    if linked != Some(mic) {
        bail!("câmera B não ficou com o áudio do microfone");
    }
    e.set_audio_source(b, None)?;
    // Som de uma entrada que também tem vídeo (NDI com o som da placa de
    // captura): aqui a câmera B com o som da câmera A.
    let a = s.id(CAM_A)?;
    let som_de_a = e
        .inputs()
        .into_iter()
        .find(|i| i.id == a)
        .and_then(|i| i.audio_from)
        .unwrap_or(a);
    e.set_audio_source(b, Some(a))?;
    let inputs = e.inputs();
    if !inputs
        .iter()
        .any(|i| i.id == b && i.audio_from == Some(som_de_a))
    {
        bail!("câmera B não ficou com o som da câmera A");
    }
    if !inputs
        .iter()
        .any(|i| i.id == som_de_a && i.audio_users.contains(&b))
    {
        bail!("a câmera A não mostra a B entre quem usa o som dela");
    }
    e.set_audio_source(b, None)?;
    // Aba Áudio: ganho e canais (esquerdo nos dois, mono…).
    let mode = ChannelMode::ALL[s.round as usize % ChannelMode::ALL.len()];
    let gain = (s.round % 4) as f32 * 3.0;
    e.set_channel_mode(mic, mode)?;
    e.set_audio_gain_db(mic, gain)?;
    let info = e
        .inputs()
        .into_iter()
        .find(|i| i.id == mic)
        .context("microfone")?;
    if info.channel_mode != mode || (info.gain_db - gain).abs() > 0.05 {
        bail!(
            "aba Áudio: pediu {mode:?} e {gain} dB, ficou {:?} e {:.2} dB",
            info.channel_mode,
            info.gain_db
        );
    }
    e.set_master_volume(0.8);
    e.set_master_muted(true);
    e.set_master_muted(false);
    e.set_master_volume(1.0);
    e.reset_loudness();
    let m = e.mixer_status();
    if m.master_levels.iter().any(|l| !l.is_finite()) {
        bail!("nível do master inválido: {:?}", m.master_levels);
    }
    Ok(None)
}

fn gravacao(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let path = e.start_recording()?;
    wait_running(|| e.recording_info().state, "gravação começar")?;
    thread::sleep(Duration::from_secs(2));
    e.stop_recording();
    wait(Duration::from_secs(15), "o arquivo fechar", || {
        !e.is_recording() && file_size(&path) > 10_000
    })?;
    clear_dir(&s.dir.join("gravacoes"));
    Ok(None)
}

fn transmissao_srt(s: &mut Soak) -> anyhow::Result<Option<String>> {
    if let Some(why) = &s.srt {
        return Ok(Some(why.clone()));
    }
    let e = &s.engine;
    let input = s.id(SRT)?;
    e.start_stream_destination(0)?;
    let result = (|| {
        wait_running(
            || e.stream_infos()[0].state.clone(),
            "a transmissão SRT entrar",
        )?;
        wait(Duration::from_secs(20), "a entrada SRT receber", || {
            e.inputs()
                .iter()
                .any(|i| i.id == input && i.has_video && i.state == PlaybackState::Playing)
        })?;
        thread::sleep(Duration::from_secs(2));
        // A chave nunca aparece no que a interface mostra.
        let info = &e.stream_infos()[0];
        let shown = format!("{} {:?}", info.detail, info.note);
        if shown.contains(STREAM_KEY) {
            bail!("a chave de transmissão apareceu na tela: {shown}");
        }
        if let OutputState::Error(err) = &info.state {
            bail!("transmissão com erro: {err}");
        }
        Ok(())
    })();
    e.stop_stream_destination(0);
    result?;
    wait(Duration::from_secs(10), "a transmissão parar", || {
        !e.stream_infos()[0].state.is_active()
    })?;
    Ok(None)
}

/// Transmite de verdade para o MediaMTX: RTMP, SRT e RTMP vertical (9:16)
/// juntos; confere no servidor que chegam vídeo e som e que os dados
/// continuam chegando; lê de volta pelo Sintonia (entradas RTMP e RTSP); o
/// servidor derruba o RTMP e o destino tem de voltar sozinho (reconexão).
fn transmissao_mediamtx(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let Some(mtx) = &s.mediamtx else {
        return Ok(Some(
            "sem MediaMTX (defina SINTONIA_SOAK_MEDIAMTX; o workflow Soak sobe um com \
             scripts/soak/mediamtx.sh)"
                .into(),
        ));
    };
    let e = &s.engine;
    let rtmp_path = format!("sintonia/{MTX_RTMP_KEY}");
    let srt_path = format!("sintonia/{MTX_SRT_KEY}");
    let vertical_path = format!("sintonia/{MTX_VERTICAL_KEY}");
    let paths = [
        (rtmp_path.as_str(), "o RTMP"),
        (srt_path.as_str(), "o SRT"),
        (vertical_path.as_str(), "o RTMP vertical"),
    ];
    let mut started = Ok(());
    for i in MTX_DESTINOS {
        if let Err(err) = e.start_stream_destination(i) {
            started = Err(anyhow::anyhow!("destino {}: {err}", i + 1));
            break;
        }
    }
    let result = started.and_then(|()| {
        for i in MTX_DESTINOS {
            wait_running(
                || e.stream_infos()[i].state.clone(),
                &format!("o destino {} entrar", i + 1),
            )?;
        }
        // O servidor recebe os três, cada um com vídeo e som.
        for (path, what) in paths {
            wait(
                Duration::from_secs(20),
                &format!("o MediaMTX receber {what} (vídeo e som)"),
                || {
                    mtx.online(path)
                        .ok()
                        .flatten()
                        .is_some_and(|p| p.tracks >= 2 && p.bytes > 0)
                },
            )?;
        }
        // E os dados continuam chegando.
        for (path, what) in paths {
            let before = mtx.online(path)?.map_or(0, |p| p.bytes);
            wait(
                Duration::from_secs(10),
                &format!("mais dados d{what} no MediaMTX"),
                || {
                    mtx.online(path)
                        .ok()
                        .flatten()
                        .is_some_and(|p| p.bytes > before + 5_000)
                },
            )?;
        }
        // Lê de volta pelo Sintonia: entrada RTMP e entrada RTSP.
        let open = |url: String, title: &str| {
            e.add_capture_input(&CaptureRequest {
                video: Some(VideoChoice::Url(url)),
                audio: AudioChoice::Embedded,
                title: Some(title.into()),
            })
        };
        let back_rtmp = open(
            format!("rtmp://{}:1935/{rtmp_path}", mtx.host),
            RETORNO_RTMP,
        )?;
        // RTSP por TCP (rtspt://): por UDP o vídeo às vezes se perdia na
        // máquina do CI e o retorno ficava só com o áudio.
        let back_rtsp = match open(
            format!("rtspt://{}:8554/{srt_path}", mtx.host),
            RETORNO_RTSP,
        ) {
            Ok(id) => id,
            Err(err) => {
                let _ = e.remove_input(back_rtmp);
                return Err(err.into());
            }
        };
        let back = wait(
            Duration::from_secs(25),
            "os retornos RTMP e RTSP tocarem",
            || {
                let inputs = e.inputs();
                [back_rtmp, back_rtsp].iter().all(|id| {
                    inputs
                        .iter()
                        .any(|i| i.id == *id && i.has_video && i.state == PlaybackState::Playing)
                })
            },
        );
        // Na falha, diz em que pé ficou cada retorno (o erro do GStreamer).
        let back = back.map_err(|err| {
            let inputs = e.inputs();
            let situacao = |id: InputId| {
                inputs.iter().find(|i| i.id == id).map_or_else(
                    || "sumiu".to_owned(),
                    |i| {
                        format!(
                            "{:?}, vídeo {}, áudio {}",
                            i.state, i.has_video, i.has_audio
                        )
                    },
                )
            };
            anyhow::anyhow!(
                "{err} (RTMP: {} · RTSP: {})",
                situacao(back_rtmp),
                situacao(back_rtsp)
            )
        });
        e.remove_input(back_rtmp)?;
        e.remove_input(back_rtsp)?;
        back?;
        // A chave nunca aparece no que a interface mostra.
        for (i, info) in e.stream_infos().iter().enumerate() {
            let shown = format!("{} {:?}", info.detail, info.note);
            for key in [MTX_RTMP_KEY, MTX_SRT_KEY, MTX_VERTICAL_KEY] {
                if shown.contains(key) {
                    bail!("a chave do destino {} apareceu na tela: {shown}", i + 1);
                }
            }
        }
        // Reconexão: o servidor derruba o RTMP e o destino volta sozinho.
        let first = mtx
            .online(&rtmp_path)?
            .context("o RTMP sumiu do MediaMTX antes da reconexão")?;
        mtx.kick(&first)?;
        wait(
            Duration::from_secs(45),
            "o destino RTMP reconectar sozinho depois que o servidor derrubou",
            || {
                mtx.online(&rtmp_path)
                    .ok()
                    .flatten()
                    .is_some_and(|p| p.source_id != first.source_id && p.tracks >= 2)
            },
        )?;
        wait(
            Duration::from_secs(15),
            "o destino RTMP voltar ao ar",
            || matches!(e.stream_infos()[1].state, OutputState::Running { .. }),
        )?;
        Ok(())
    });
    for i in MTX_DESTINOS {
        e.stop_stream_destination(i);
    }
    // O destino vertical liga a saída vertical; volta como estava.
    let vertical_off = e.set_vertical_enabled(false);
    result?;
    vertical_off?;
    wait(Duration::from_secs(10), "as transmissões pararem", || {
        let infos = e.stream_infos();
        MTX_DESTINOS.iter().all(|i| !infos[*i].state.is_active())
    })?;
    wait(
        Duration::from_secs(15),
        "o MediaMTX ver o fim das transmissões",
        || {
            paths
                .iter()
                .all(|(path, _)| mtx.online(path).is_ok_and(|p| p.is_none()))
        },
    )?;
    Ok(None)
}

fn vertical(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    e.set_vertical_enabled(true)?;
    for model in VerticalModel::ALL {
        e.set_vertical_model(model)?;
        let before = e.vertical_preview().map_or(0, |(seq, _)| seq);
        wait(
            Duration::from_secs(8),
            &format!("a vertical desenhar ({})", model.label()),
            || {
                e.vertical_preview()
                    .is_some_and(|(seq, _)| seq > before + 2)
            },
        )?;
    }
    // Gravação normal + "… vertical" juntas: os dois arquivos, pelo nome.
    let dir = s.dir.join("gravacoes");
    clear_dir(&dir);
    let path = e.start_recording()?;
    let stem = path
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|x| format!(".{}", x.to_string_lossy()))
        .unwrap_or_default();
    let standing = path.with_file_name(format!("{stem} vertical{ext}"));
    wait_running(|| e.recording_info().state, "gravação com vertical")?;
    thread::sleep(Duration::from_millis(1500));
    e.stop_recording();
    wait(Duration::from_secs(15), "os 2 arquivos fecharem", || {
        !e.is_recording() && file_size(&path) > 5_000 && file_size(&standing) > 5_000
    })
    .map_err(|err| anyhow::anyhow!("{err} — na pasta: {:?}", files_in(&dir)))?;
    clear_dir(&dir);
    e.set_vertical_enabled(false)?;
    if e.is_vertical_on() {
        bail!("a vertical não desligou");
    }
    Ok(None)
}

fn multicorder(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let n = e.start_multicorder()?;
    if n != 3 {
        e.stop_multicorder();
        bail!("MultiCorder abriu {n} gravações (esperava 3: A, B e Output)");
    }
    thread::sleep(Duration::from_millis(1500));
    e.stop_multicorder();
    let dir = s.dir.join("multicorder");
    wait(
        Duration::from_secs(15),
        "os arquivos do MultiCorder",
        || {
            let files = files_in(&dir);
            !e.is_multicorder() && files.len() == 3 && files.iter().all(|(_, size)| *size > 5_000)
        },
    )?;
    clear_dir(&dir);
    Ok(None)
}

fn playlists(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let (a, b) = (s.id(CAM_A)?, s.id(CAM_B)?);
    e.playlist_select(0);
    e.set_playlist_options(PlaylistOptions::default());
    let item = |input, kind| PlaylistItem {
        input,
        duration_secs: 0.6,
        transition: TransitionConfig::new(kind, 150),
        from_start: true,
    };
    e.set_playlist_items(vec![
        item(a, TransitionKind::Cut),
        item(b, TransitionKind::Fade),
    ]);
    e.playlist_start(0);
    wait_program(e, b, "PlayList chegar ao 2º item")?;
    wait(Duration::from_secs(5), "a PlayList acabar", || {
        e.playlist().current.is_none()
    })?;
    // VT com Mark In/Out no automático: toca só o trecho marcado e segue.
    let vt = s.id(VT)?;
    let (mark_in, mark_out) = (Duration::from_millis(1000), Duration::from_millis(2200));
    e.set_marks(vt, Some(mark_in), Some(mark_out))?;
    e.set_playlist_items(vec![
        PlaylistItem {
            duration_secs: 0.0,
            ..item(vt, TransitionKind::Cut)
        },
        item(a, TransitionKind::Cut),
    ]);
    e.playlist_start(0);
    let result = (|| {
        wait_program(e, vt, "PlayList pôr o VT marcado no ar")?;
        let started = Instant::now();
        while e.mixer_status().program == Some(vt) && started.elapsed() < Duration::from_secs(5) {
            let pos = e
                .inputs()
                .into_iter()
                .find(|i| i.id == vt)
                .and_then(|i| i.position);
            if pos.is_some_and(|p| p > mark_out + Duration::from_millis(300)) {
                bail!("a PlayList passou do Mark Out: {pos:?}");
            }
            thread::sleep(Duration::from_millis(50));
        }
        wait_program(e, a, "PlayList sair do VT no Mark Out")?;
        let took = started.elapsed();
        if took < Duration::from_millis(700) {
            bail!("o VT marcado saiu cedo demais ({took:?})");
        }
        Ok(())
    })();
    e.playlist_stop();
    e.set_marks(vt, None, None)?;
    result?;
    // Lista com nome: criar, usar e apagar.
    let index = e.playlist_add(&format!("Intervalo {}", s.round));
    e.set_playlist_items(vec![PlaylistItem::new(a)]);
    if e.playlists().len() < 2 {
        bail!("a PlayList nova não apareceu");
    }
    e.playlist_remove(index);
    e.playlist_select(0);
    Ok(None)
}

fn automacao(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let (a, b, vt) = (s.id(CAM_A)?, s.id(CAM_B)?, s.id(VT)?);
    let rule = |id, trigger, action| AutomationRule {
        id,
        name: format!("Regra {id}"),
        enabled: true,
        trigger,
        steps: vec![Step {
            delay_secs: 0.0,
            action,
        }],
    };
    e.cut_input(a);
    wait_program(e, a, "câmera A no ar")?;
    // Os eventos "saiu/entrou no ar" desse Cut (e do fim da etapa anterior)
    // chegam à automação pela thread de eventos: com a automação já ligada,
    // um "Câmera B saiu do ar" atrasado desligava o overlay 4 logo depois de a
    // regra ligá-lo. Deixa a fila esvaziar antes de ligar.
    thread::sleep(Duration::from_millis(500));
    e.set_automation(AutomationSettings {
        enabled: true,
        rules: vec![
            rule(
                1,
                Trigger::EntrouNoAr {
                    input: CAM_B.into(),
                },
                Action::OverlayLigar {
                    channel: 4,
                    input: LOGO.into(),
                },
            ),
            rule(
                2,
                Trigger::SaiuDoAr {
                    input: CAM_B.into(),
                },
                Action::OverlayDesligar { channel: 4 },
            ),
            rule(
                3,
                Trigger::TransmissaoComecou,
                Action::Preview { input: VT.into() },
            ),
            rule(
                4,
                Trigger::TransmissaoComecou,
                Action::TelaCheia {
                    mostrar: TelaCheiaMostra::Entrada,
                    input: CAM_B.into(),
                },
            ),
            rule(
                5,
                Trigger::TransmissaoComecou,
                Action::TelaCheia {
                    mostrar: TelaCheiaMostra::Fechar,
                    input: String::new(),
                },
            ),
        ],
    })?;
    let _ = e.take_screen_request();
    let with_log = |err: anyhow::Error| {
        let log: Vec<String> = e
            .automation_status()
            .log
            .iter()
            .take(6)
            .map(|l| format!("{} {}: {}", l.time, l.rule, l.text))
            .collect();
        anyhow::anyhow!("{err} — registro: {log:?}")
    };
    e.cut_input(b);
    wait(Duration::from_secs(5), "a regra ligar o overlay 4", || {
        e.mixer_status().overlays[3].input.is_some()
    })
    .map_err(with_log)?;
    e.cut_input(a);
    wait(Duration::from_secs(5), "a regra tirar o overlay 4", || {
        e.mixer_status().overlays[3].input.is_none()
    })
    .map_err(with_log)?;
    e.run_rule_now(3)?;
    wait(
        Duration::from_secs(5),
        "\"executar agora\" pôr o VT no Preview",
        || e.mixer_status().preview == Some(vt),
    )?;
    // Tela cheia: a automação troca o que ela mostra e depois a fecha.
    for (id, want) in [(4, ScreenRequest::Input(b)), (5, ScreenRequest::Close)] {
        e.run_rule_now(id)?;
        let mut got = None;
        wait(
            Duration::from_secs(5),
            "a automação trocar a tela cheia",
            || {
                got = got.or_else(|| e.take_screen_request());
                got.is_some()
            },
        )?;
        if got != Some(want) {
            bail!("tela cheia: pedido {got:?}, esperado {want:?}");
        }
    }
    e.set_automation_enabled(false)?;
    // Só as regras desta etapa: a "Chamar API" deixa um 409 de propósito no
    // registro (que passa de uma rodada para a outra).
    let failed: Vec<String> = e
        .automation_status()
        .log
        .iter()
        .filter(|l| !l.ok && l.rule.starts_with("Regra "))
        .map(|l| format!("{}: {}", l.rule, l.text))
        .collect();
    if !failed.is_empty() {
        bail!("ações da automação falharam: {failed:?}");
    }
    Ok(None)
}

fn automacao_chamar_api(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let (base, seen) = fake_api(200, 2)?;
    let (refused, _) = fake_api(409, 1)?;
    // Nome novo a cada rodada: o registro guarda as rodadas anteriores.
    static RODADA: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let round = RODADA.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = move |id: u32| format!("API {id} (rodada {round})");
    let call = |id, metodo, url: String, corpo: &str| AutomationRule {
        id,
        name: name(id),
        enabled: true,
        trigger: Trigger::TransmissaoComecou,
        steps: vec![Step {
            delay_secs: 0.0,
            action: Action::ChamarApi {
                metodo,
                url,
                cabecalho: "X-Live-Key".into(),
                valor: "chave-do-soak".into(),
                corpo: corpo.into(),
            },
        }],
    };
    e.set_automation(AutomationSettings {
        enabled: true,
        rules: vec![
            call(
                1,
                HttpMethod::Post,
                format!("{base}/live/1/extend?key=chave-do-soak&minutes=30"),
                r#"{"minutes": 30}"#,
            ),
            call(2, HttpMethod::Get, format!("{base}/estado"), ""),
            call(3, HttpMethod::Post, format!("{refused}/live/1/end"), ""),
        ],
    })?;
    for id in [1, 2, 3] {
        e.run_rule_now(id)?;
    }
    // Cada regra roda na sua thread: espera as três respostas no registro.
    let answered = |id: u32, ok: bool, text: &str| {
        e.automation_status()
            .log
            .iter()
            .any(|l| l.rule == name(id) && l.ok == ok && l.text.contains(text))
    };
    wait(Duration::from_secs(15), "as 3 chamadas no registro", || {
        answered(1, true, "respondeu 200")
            && answered(2, true, "respondeu 200")
            && answered(3, false, "respondeu 409")
    })?;
    e.set_automation_enabled(false)?;
    let requests = seen.lock().clone();
    let post = requests
        .iter()
        .find(|r| r.starts_with("POST "))
        .map(|r| r.to_lowercase())
        .unwrap_or_default();
    if !post.contains("x-live-key: chave-do-soak") || !post.ends_with(r#"{"minutes": 30}"#) {
        bail!("POST chegou sem o cabeçalho ou o corpo: {requests:?}");
    }
    if !requests.iter().any(|r| r.starts_with("GET /estado ")) {
        bail!("o GET não chegou: {requests:?}");
    }
    if e.automation_status()
        .log
        .iter()
        .any(|l| l.text.contains("chave-do-soak"))
    {
        bail!("a chave apareceu no registro da automação");
    }
    Ok(None)
}

fn automacao_ouvir(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    // Liga a saída de verdade, mas com volume zero: o soak não toca no computador.
    let volume = e.settings().audio.monitor.volume;
    e.set_monitor_volume(0.0)?;
    static RODADA: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let round = RODADA.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = move |id: u32| format!("Ouvir {id} (rodada {round})");
    let rule = |id, action| AutomationRule {
        id,
        name: name(id),
        enabled: true,
        trigger: Trigger::TransmissaoComecou,
        steps: vec![Step {
            delay_secs: 0.0,
            action,
        }],
    };
    e.set_automation(AutomationSettings {
        enabled: true,
        rules: vec![rule(1, Action::OuvirLigar), rule(2, Action::OuvirDesligar)],
    })?;
    let logged = |id: u32, ok: Option<bool>, text: &str| {
        e.automation_status()
            .log
            .iter()
            .any(|l| l.rule == name(id) && ok.is_none_or(|ok| l.ok == ok) && l.text.contains(text))
    };
    e.run_rule_now(1)?;
    // Sem placa de som (CI), ligar registra o erro do dispositivo: o que vale
    // é a regra ter ligado a opção e o registro ter a resposta.
    wait(
        Duration::from_secs(15),
        "Ouvir no computador ligado",
        || e.monitor_info().enabled && logged(1, None, "Ouvir no computador"),
    )?;
    e.run_rule_now(2)?;
    wait(
        Duration::from_secs(15),
        "Ouvir no computador desligado",
        || !e.monitor_info().enabled && logged(2, Some(true), "desligado"),
    )?;
    e.set_automation_enabled(false)?;
    e.set_monitor_volume(volume)?;
    Ok(None)
}

fn presets(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let path = s.dir.join("Soak.sintonia");
    e.request_save_preset(&path);
    match next_preset_event(e)? {
        PresetEvent::Saved { .. } => {}
        other => bail!("salvar: {other:?}"),
    }
    let count = e.inputs().len();
    e.request_open_preset(&path);
    match next_preset_event(e)? {
        PresetEvent::Opened { problems, .. } if problems.is_empty() => {}
        other => bail!("abrir: {other:?}"),
    }
    s.wait_media_ready(Duration::from_secs(30))?;
    let now = e.inputs().len();
    if now != count {
        bail!("eram {count} entradas e o preset abriu {now}");
    }
    for title in &s.base {
        s.id(title)?;
    }
    Ok(None)
}

fn externa(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    // Três NDI (o Output inteiro, um retorno leve em 720p 15 e a Câmera A
    // crua) e duas saídas SDI (DeckLink Duo): o Output em 4K e a Câmera A
    // crua em 1080i 10 bits, em conectores diferentes.
    e.update_settings(|c| {
        c.external.ndi = vec![
            sintonia_core::ndi::NdiOutput::main(),
            sintonia_core::ndi::NdiOutput {
                enabled: true,
                name: "Sintonia Retorno".into(),
                height: 720,
                fps: "15".into(),
                ..Default::default()
            },
            sintonia_core::ndi::NdiOutput {
                enabled: true,
                name: "Sintonia Câmera A".into(),
                source: sintonia_core::sdi::ExternalSource::Entrada,
                input: CAM_A.into(),
                ..Default::default()
            },
        ];
        c.external.sdi = vec![
            sintonia_core::sdi::SdiOutput {
                enabled: true,
                name: "Telão".into(),
                mode: "2160p30".into(),
                ..Default::default()
            },
            sintonia_core::sdi::SdiOutput {
                enabled: true,
                device: 1,
                mode: "1080i5994".into(),
                ten_bit: true,
                source: sintonia_core::sdi::ExternalSource::Entrada,
                input: CAM_A.into(),
                ..Default::default()
            },
        ];
    })?;
    let result = match e.start_external() {
        Ok(_) => {
            thread::sleep(Duration::from_millis(500));
            e.stop_external();
            None
        }
        Err(err) => {
            let text = err.to_string();
            if !(text.contains("NDI") || text.contains("SDI")) {
                bail!("erro sem explicar o que falta: {text}");
            }
            Some(format!("sem NDI/SDI neste computador ({text})"))
        }
    };
    // Uma saída só, pelo nome (a automação "Ligar a saída externa …"),
    // sem ligar as outras.
    match e.start_external_output("sintonia retorno") {
        Ok(label) => {
            if !e.is_external_output("Sintonia Retorno") {
                bail!("a saída {label} não ficou no ar");
            }
            if e.is_external_output("Sintonia Câmera A") {
                bail!("ligar uma saída pelo nome ligou outra junto");
            }
            if !e.stop_external_output("Sintonia Retorno")? {
                bail!("a saída {label} não estava no ar para desligar");
            }
        }
        Err(err) => {
            let text = err.to_string();
            if !text.contains("NDI") {
                bail!("erro da saída pelo nome sem explicar o que falta: {text}");
            }
        }
    }
    if e.start_external_output("Saída que não existe").is_ok() {
        bail!("ligou uma saída externa que não existe");
    }
    if e.is_external() {
        bail!("a Externa ficou ligada");
    }
    e.update_settings(|c| {
        for out in &mut c.external.ndi {
            out.enabled = false;
        }
        for out in &mut c.external.sdi {
            out.enabled = false;
        }
    })?;
    Ok(result)
}

fn pacote_de_modelos(s: &mut Soak) -> anyhow::Result<Option<String>> {
    use sintonia_engine::model_package::{MODEL_EXTENSION, export_models, import_models};
    let models = s.engine.overlay_settings().models;
    let file = s.dir.join(format!("modelos.{MODEL_EXTENSION}"));
    let images = s.dir.join("imagens-importadas");
    let exported = export_models(&models, &file)?;
    if exported.models != models.len() {
        bail!("exportou {} de {} modelos", exported.models, models.len());
    }
    let back = import_models(&file, &images)?;
    let names = |m: &[sintonia_core::overlay::OverlayModel]| {
        m.iter().map(|x| x.name.clone()).collect::<Vec<_>>()
    };
    if names(&back) != names(&models) {
        bail!("importou {:?}, esperava {:?}", names(&back), names(&models));
    }
    let _ = std::fs::remove_file(&file);
    Ok(None)
}

fn configuracoes(s: &mut Soak) -> anyhow::Result<Option<String>> {
    let e = &s.engine;
    let mode = SafeAreaMode::ALL[s.round as usize % SafeAreaMode::ALL.len()];
    e.update_settings(|c| {
        c.interface.safe_areas.mode = mode;
        c.interface.safe_areas.vertical_guide = s.round.is_multiple_of(2);
        c.categories.names[0] = format!("Câmeras {}", s.round);
    })?;
    let saved = e.settings();
    if saved.interface.safe_areas.mode != mode
        || saved.categories.label(0) != format!("Câmeras {}", s.round)
    {
        bail!("as configurações não ficaram");
    }
    // A guia da vertical sempre cai dentro do quadro.
    for model in VerticalModel::ALL {
        let mut look = e.vertical();
        look.model = model;
        look.crop_center = (s.round * 37 % 101) as u8;
        let m = VerticalMapping::new(&e.format(), &look);
        for r in [m.visible, m.placed] {
            let inside =
                r.x >= -1e-4 && r.y >= -1e-4 && r.x + r.w <= 1.0 + 1e-4 && r.y + r.h <= 1.0 + 1e-4;
            if !inside {
                bail!("guia da vertical fora do quadro: {r:?} ({})", model.label());
            }
        }
    }
    Ok(None)
}

/// Tom de 440 Hz (meia escala, 1 s, 48 kHz estéreo) em WAV, para a página do
/// Navegador tocar sozinha num `<audio autoplay>` (como o YouTube faz).
fn tom_wav() -> Vec<u8> {
    const TAXA: u32 = 48_000;
    let amostras: Vec<i16> = (0..TAXA)
        .flat_map(|n| {
            let v = (f64::from(n) * 440.0 * std::f64::consts::TAU / f64::from(TAXA)).sin();
            let a = (v * 16_384.0) as i16;
            [a, a]
        })
        .collect();
    let dados = (amostras.len() * 2) as u32;
    let mut w = Vec::with_capacity(44 + dados as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + dados).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&2u16.to_le_bytes()); // estéreo
    w.extend_from_slice(&TAXA.to_le_bytes());
    w.extend_from_slice(&(TAXA * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&dados.to_le_bytes());
    for a in amostras {
        w.extend_from_slice(&a.to_le_bytes());
    }
    w
}

/// Entrada Navegador com o auxiliar de verdade (Chromium): a página local
/// chega azul e toca um tom sozinha (o som chega ao medidor da entrada), o
/// clique a deixa vermelha e muda o título, navegar e voltar funcionam, e
/// fechar a entrada encerra o auxiliar.
fn navegador(s: &mut Soak) -> anyhow::Result<Option<String>> {
    use sintonia_core::navegador::{AcaoMouse, Botao, Comando, Mouse};
    let e = &s.engine;
    if !e.browser_available() {
        return Ok(Some(
            "sem o auxiliar do navegador (defina SINTONIA_NAVEGADOR; o workflow Soak \
             usa o do workflow Navegador)"
                .into(),
        ));
    }
    let pagina = s.dir.join("pagina.html");
    if !pagina.is_file() {
        std::fs::write(s.dir.join("tom.wav"), tom_wav())?;
        std::fs::write(
            &pagina,
            "<!doctype html><title>pronto</title><body style='margin:0;background:#0000ff'>\
             <audio autoplay loop src='tom.wav'></audio>\
             <script>addEventListener('mousedown',()=>{document.body.style.background=\
             '#ff0000';document.title='clicou'});</script></body>",
        )?;
    }
    let before = e.inputs().len();
    let id = e.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::Browser {
            url: format!("file://{}", pagina.display()),
            width: 0,
            height: 0,
            transparent: false,
        }),
        audio: AudioChoice::Embedded,
        title: Some(format!("Navegador {}", s.round)),
    })?;
    let titulo = |t: &str| e.browser_state(id).is_some_and(|b| b.titulo == t);
    let cor = || {
        e.input_frame(id).map(|(_, f)| {
            let (w, h) = (f.width() as usize, f.height() as usize);
            let i = (h / 2 * w + w / 2) * 4;
            let px = &f.data()[i..i + 3];
            (px[0], px[1], px[2])
        })
    };
    let result = (|| {
        wait(Duration::from_secs(40), "a página azul chegar", || {
            titulo("pronto") && cor().is_some_and(|(r, _, b)| b > 200 && r < 50)
        })?;
        // O som da página (tocando sozinho, sem clique) chega ao medidor da
        // entrada, que mede mesmo fora do Output.
        let nivel = || {
            e.inputs()
                .iter()
                .find(|i| i.id == id)
                .map_or(0.0, |i| i.levels[0].max(i.levels[1]))
        };
        wait(Duration::from_secs(15), "o som da página chegar", || {
            nivel() > 0.2
        })
        .with_context(|| format!("medidor da entrada em {:.3}", nivel()))?;
        let (w, h) = {
            let b = e.browser_state(id).context("estado do navegador")?;
            (b.largura as i32, b.altura as i32)
        };
        for acao in [AcaoMouse::Mover, AcaoMouse::Apertar, AcaoMouse::Soltar] {
            e.browser_command(
                id,
                Comando::Mouse(Mouse {
                    acao,
                    x: w / 2,
                    y: h / 2,
                    botao: Botao::Esquerdo,
                    cliques: 1,
                    dx: 0,
                    dy: 0,
                    mods: 0,
                }),
            )?;
        }
        wait(Duration::from_secs(15), "o clique mudar a página", || {
            titulo("clicou") && cor().is_some_and(|(r, _, b)| r > 200 && b < 50)
        })?;
        e.browser_command(
            id,
            Comando::Navegar {
                url: "data:text/html,<title>segunda</title><body style='background:%2300ff00'>"
                    .into(),
            },
        )?;
        wait(
            Duration::from_secs(15),
            "navegar para a segunda página",
            || titulo("segunda") && e.browser_state(id).is_some_and(|b| b.pode_voltar),
        )?;
        e.browser_command(id, Comando::Voltar)?;
        wait(Duration::from_secs(15), "voltar para a primeira", || {
            titulo("pronto")
        })
    })();
    let abertos = processos_do_navegador();
    if let Some(mb) = memoria_mb(&abertos) {
        println!(
            "  navegador aberto: {} processo(s) do Chromium, {mb:.0} MB",
            abertos.len()
        );
    }
    e.remove_input(id)?;
    result?;
    if e.browser_state(id).is_some() {
        bail!("a entrada Navegador continuou aberta depois de removida");
    }
    // Fechar a entrada encerra o auxiliar e todos os processos do Chromium:
    // nada fica segurando memória depois.
    wait(
        Duration::from_secs(10),
        "os processos do navegador fecharem",
        || processos_do_navegador().is_empty(),
    )
    .with_context(|| {
        let sobra = processos_do_navegador();
        format!(
            "{} processo(s) do navegador continuaram rodando ({:.0} MB)",
            sobra.len(),
            memoria_mb(&sobra).unwrap_or(0.0)
        )
    })?;
    let after = e.inputs().len();
    if after != before {
        bail!("eram {before} entradas e ficaram {after}");
    }
    Ok(None)
}

/// Camada de overlay travada: o operador (tela e API) não põe, não tira, não
/// muda o título nem fecha a entrada que está nela; "Tirar todas" passa por
/// cima. A automação põe e tira; a PlayList (tirar overlays ao começar) tira.
/// Placa de vídeo (ADR 0006): lista as placas, testa a escolhida (o que o
/// mixer desenha na placa tem de dar o mesmo que no processador) e "só
/// processador". Sem placa nenhuma (nem por software), fica ignorada.
fn placa_de_video(s: &mut Soak) -> anyhow::Result<Option<String>> {
    use sintonia_core::gpu::GpuSettings;
    let e = &s.engine;
    e.gpu_scan();
    wait(
        Duration::from_secs(30),
        "listar as placas de vídeo",
        || {
            let g = e.gpu_status();
            !g.scanning && g.adapters.is_some()
        },
    )?;
    let adapters = e.gpu_status().adapters.unwrap_or_default();
    let Some(first) = adapters.first() else {
        return Ok(Some("nenhuma placa de vídeo (nem por software)".to_owned()));
    };
    // Automática se houver placa de verdade; senão a por software, escolhida
    // pelo nome (é o caso do CI).
    let auto = sintonia_engine::gpu::choose(&adapters, &GpuSettings::default());
    let settings = if auto.index.is_some() {
        GpuSettings::default()
    } else {
        GpuSettings::chosen(first.name.clone())
    };
    let run = |settings: GpuSettings| -> anyhow::Result<Result<_, String>> {
        e.gpu_self_test(settings);
        wait(Duration::from_secs(90), "terminar o teste da placa", || {
            let g = e.gpu_status();
            !g.testing && g.last_test.is_some()
        })?;
        e.gpu_status()
            .last_test
            .context("o teste da placa não deixou resultado")
    };
    match run(settings)? {
        Ok(r) if r.passed() => {}
        Ok(r) => bail!(
            "mixer na placa {} diferente do processador (diferença {})",
            r.adapter.name,
            r.max_diff
        ),
        Err(why) => bail!("teste da placa {} falhou: {why}", first.name),
    }
    match run(GpuSettings::processor())? {
        Err(why) if why.contains("processador") => {}
        other => bail!("\"só processador\" não deveria testar a placa: {other:?}"),
    }
    Ok(None)
}

/// Mixer na placa (ADR 0006, fase 3): escolhe a placa em Configurações, faz
/// transições, camadas e FTB com o mixer nela (sem cair para o processador) e
/// volta para a escolha de antes. No CI a placa é a por software, pelo nome.
fn mixer_na_placa(s: &mut Soak) -> anyhow::Result<Option<String>> {
    use sintonia_core::gpu::GpuSettings;
    let (a, b, logo, vt) = (s.id(CAM_A)?, s.id(CAM_B)?, s.id(LOGO)?, s.id(VT)?);
    let e = &s.engine;
    e.gpu_scan();
    wait(Duration::from_secs(30), "listar as placas", || {
        let g = e.gpu_status();
        !g.scanning && g.adapters.is_some()
    })?;
    let adapters = e.gpu_status().adapters.unwrap_or_default();
    let Some(first) = adapters.first() else {
        return Ok(Some("nenhuma placa de vídeo (nem por software)".to_owned()));
    };
    let auto = sintonia_engine::gpu::choose(&adapters, &GpuSettings::default());
    let chosen = if auto.index.is_some() {
        GpuSettings::default()
    } else {
        GpuSettings::chosen(first.name.clone())
    };
    let before = e.settings().gpu;
    // Um clipe entrelaçado (como o 1080i de uma placa de captura).
    let interlaced = s.dir.join("entrelacado.mkv");
    if !interlaced.exists() {
        testing::write_interlaced_clip(&interlaced, Duration::from_secs(4), 320, 180)?;
    }
    // Gravando desde antes: a gravação começa em RGBA (processador), passa a
    // receber NV12 da placa e volta para RGBA no fim, sem parar.
    let dir = s.dir.join("gravacoes");
    clear_dir(&dir);
    let path = e.start_recording()?;
    // O NDI do Output, onde houver NDI: passa a receber UYVY da placa.
    let external = e.settings().external;
    e.update_settings(|c| {
        c.external.ndi = vec![sintonia_core::ndi::NdiOutput::main()];
        c.external.sdi.clear();
    })?;
    let ndi = match e.start_external() {
        Ok(_) => true,
        Err(err) if err.to_string().contains("NDI") => {
            println!("[{}] mixer na placa sem NDI aqui: só a gravação", s.round);
            false
        }
        Err(err) => bail!("erro da Externa sem explicar o que falta: {err}"),
    };
    let on_gpu = (|| -> anyhow::Result<()> {
        wait_running(|| e.recording_info().state, "gravação começar")?;
        e.update_settings(|c| c.gpu = chosen)?;
        wait(Duration::from_secs(60), "o mixer ir para a placa", || {
            let g = e.gpu_status();
            !g.mixer_opening && (g.mixer_on_gpu || g.mixer_error.is_some())
        })?;
        if let Some(why) = e.gpu_status().mixer_error {
            bail!("o mixer não foi para a placa: {why}");
        }
        let start = e.mixer_status().stats.frame_count;
        e.overlay_toggle_input(0, logo)?;
        let mut target = b;
        for kind in [
            TransitionKind::Fade,
            TransitionKind::Wipe,
            TransitionKind::Slide,
            TransitionKind::Zoom,
        ] {
            e.set_preview(Some(target));
            e.transition(TransitionConfig::new(kind, 300));
            wait_program(e, target, &format!("{kind:?} com o mixer na placa"))?;
            target = if target == a { b } else { a };
        }
        e.toggle_fade_to_black();
        wait(Duration::from_secs(8), "FTB na placa", || {
            e.mixer_status().ftb_level >= 0.99
        })?;
        e.toggle_fade_to_black();
        wait(Duration::from_secs(8), "FTB voltar", || {
            e.mixer_status().ftb_level <= 0.01
        })?;
        // A vertical 9:16 desenhada na placa: cada modelo sai da placa (não do
        // processador) e a prévia anda; com a tela cheia da vertical, a
        // imagem inteira também vem da placa.
        let vertical = e.vertical().enabled;
        e.set_vertical_enabled(true)?;
        let drawn = (|| -> anyhow::Result<()> {
            for model in VerticalModel::ALL {
                e.set_vertical_model(model)?;
                let before = e.vertical_preview().map_or(0, |(seq, _)| seq);
                wait(
                    Duration::from_secs(8),
                    &format!("a vertical desenhada na placa ({})", model.label()),
                    || {
                        e.gpu_status().vertical_on_gpu == Some(true)
                            && e.vertical_preview()
                                .is_some_and(|(seq, _)| seq > before + 2)
                    },
                )?;
            }
            e.set_vertical_full_preview(true);
            let whole = e.vertical_format();
            let full = wait(
                Duration::from_secs(8),
                "a vertical inteira (tela cheia) da placa",
                || {
                    e.gpu_status().vertical_on_gpu == Some(true)
                        && e.vertical_preview().is_some_and(|(_, f)| {
                            (f.width(), f.height()) == (whole.width, whole.height)
                        })
                },
            );
            e.set_vertical_full_preview(false);
            full
        })();
        e.set_vertical_enabled(vertical)?;
        drawn?;
        // Fase 4: o VT (arquivo I420) no ar sobe no YUV de origem e a placa
        // converte e encaixa; o Program mostra o VT, não preto.
        e.set_looping(vt, true)?;
        e.set_marks(vt, None, None)?;
        e.restart(vt)?;
        e.play(vt)?;
        e.set_preview(Some(vt));
        e.cut();
        wait_program(e, vt, "o VT no ar com o mixer na placa")?;
        wait(
            Duration::from_secs(8),
            "o VT subir em YUV para a placa",
            || e.gpu_status().inputs_on_gpu >= 1,
        )?;
        wait(Duration::from_secs(8), "o Program mostrar o VT", || {
            e.program_frame().is_some_and(|(_, f)| {
                let y = f.height() / 2;
                (0..f.width()).any(|x| f.pixel(x, y).is_some_and(|p| p[0] > 100 || p[1] > 100))
            })
        })?;
        // Com ajuste de imagem (só o verde), o VT continua subindo cru e a
        // placa aplica: o Program sem vermelho nem azul, e a entrada contada
        // como da placa (desenhado no processador, não contaria). Sem o logo
        // por cima, que tem cor.
        e.overlay_out_all();
        let mut green = InputLook::default();
        green.colour.red = 0.0;
        green.colour.blue = 0.0;
        e.set_input_look(vt, green)?;
        wait(
            Duration::from_secs(8),
            "o ajuste do VT aplicado na placa",
            || {
                e.gpu_status().inputs_on_gpu >= 1
                    && e.program_frame().is_some_and(|(_, f)| {
                        let y = f.height() / 2;
                        let row: Vec<[u8; 4]> =
                            (0..f.width()).filter_map(|x| f.pixel(x, y)).collect();
                        row.iter().all(|p| p[0] <= 4 && p[2] <= 4) && row.iter().any(|p| p[1] > 100)
                    })
            },
        )?;
        e.set_input_look(vt, InputLook::default())?;
        e.pause(vt)?;
        // Entrelaçado: o quadro inteiro (os dois campos) sobe para a placa,
        // que mostra um campo de cada vez; o Program mostra a imagem.
        let fields_input = e.add_file_input(&interlaced)?;
        let fields = (|| -> anyhow::Result<()> {
            e.set_looping(fields_input, true)?;
            e.play(fields_input)?;
            e.set_preview(Some(fields_input));
            e.cut();
            wait_program(e, fields_input, "o entrelaçado no ar com o mixer na placa")?;
            wait(
                Duration::from_secs(8),
                "o entrelaçado subir inteiro para a placa desentrelaçar",
                || e.gpu_status().interlaced_on_gpu >= 1,
            )?;
            wait(
                Duration::from_secs(8),
                "o Program mostrar o entrelaçado",
                || {
                    e.program_frame().is_some_and(|(_, f)| {
                        let y = f.height() / 2;
                        (0..f.width())
                            .any(|x| f.pixel(x, y).is_some_and(|p| p[0] > 100 || p[1] > 100))
                    })
                },
            )?;
            Ok(())
        })();
        e.set_preview(Some(a));
        e.cut();
        let back = wait_program(e, a, "a câmera de volta ao ar");
        e.remove_input(fields_input)?;
        fields?;
        back?;
        e.overlay_out_all();
        let g = e.gpu_status();
        if !g.mixer_on_gpu {
            bail!(
                "o mixer saiu da placa no meio: {}",
                g.mixer_error.unwrap_or_default()
            );
        }
        let frames = e.mixer_status().stats.frame_count.saturating_sub(start);
        if frames < 30 {
            bail!("só {frames} quadros com o mixer na placa");
        }
        if ndi {
            for (name, info) in e.external_infos() {
                if let OutputState::Error(err) = info.state {
                    bail!("o NDI {name} falhou com o mixer na placa (UYVY): {err}");
                }
            }
        }
        Ok(())
    })();
    // Sempre: volta a escolha de antes, desliga o NDI e fecha a gravação.
    e.stop_external();
    e.update_settings(|c| c.external = external)?;
    e.overlay_out_all();
    e.update_settings(|c| c.gpu = before)?;
    wait(
        Duration::from_secs(30),
        "o mixer voltar à escolha de antes",
        || !e.gpu_status().mixer_opening,
    )?;
    thread::sleep(Duration::from_millis(500));
    let state = e.recording_info().state;
    e.stop_recording();
    let closed = wait(
        Duration::from_secs(15),
        "a gravação (RGBA → NV12 → RGBA) fechar",
        || !e.is_recording() && file_size(&path) > 10_000,
    );
    clear_dir(&dir);
    on_gpu?;
    if let OutputState::Error(err) = state {
        bail!("a gravação falhou com o mixer na placa (NV12): {err}");
    }
    closed?;
    Ok(None)
}

/// Interface na placa (ADR 0006, fase 2): a janela abre a placa (como faz
/// antes de aparecer), o mixer passa para ela e o Output fica nas imagens da
/// tela enquanto a janela olha. A foto lê o Output de verdade, igual ao que
/// está na tela. No CI a placa é a por software, pelo nome.
fn interface_na_placa(s: &mut Soak) -> anyhow::Result<Option<String>> {
    use sintonia_core::gpu::GpuSettings;
    use sintonia_engine::gpu::ScreenMonitor;
    let logo = s.id(LOGO)?;
    let e = &s.engine;
    e.gpu_scan();
    wait(Duration::from_secs(30), "listar as placas", || {
        let g = e.gpu_status();
        !g.scanning && g.adapters.is_some()
    })?;
    let adapters = e.gpu_status().adapters.unwrap_or_default();
    // A janela só desenha na placa pelo Vulkan, Direct3D 12 ou Metal.
    let Some(first) = adapters.iter().find(|a| a.draws_window()) else {
        return Ok(Some(if adapters.is_empty() {
            "nenhuma placa de vídeo (nem por software)".to_owned()
        } else {
            "nenhuma placa com Vulkan, Direct3D 12 ou Metal (a janela fica no OpenGL)".to_owned()
        }));
    };
    let auto = sintonia_engine::gpu::choose(&adapters, &GpuSettings::default());
    let chosen = match auto.index.and_then(|i| adapters.get(i)) {
        Some(a) if a.draws_window() => GpuSettings::default(),
        _ => GpuSettings::chosen(first.name.clone()),
    };
    let before = e.settings().gpu;
    e.update_settings(|c| c.gpu = chosen)?;
    let result = (|| -> anyhow::Result<()> {
        let device = e.open_screen_gpu().context("a placa da janela não abriu")?;
        wait(
            Duration::from_secs(60),
            "o mixer ir para a placa da janela",
            || {
                let g = e.gpu_status();
                !g.mixer_opening && (g.screen_shared || g.mixer_error.is_some())
            },
        )?;
        let g = e.gpu_status();
        if let Some(why) = g.mixer_error {
            bail!("o mixer não foi para a placa da janela: {why}");
        }
        if g.interface_adapter.as_deref() != Some(device.label.as_str()) {
            bail!(
                "a página não mostra a placa da janela: {:?}",
                g.interface_adapter
            );
        }
        let screen = e.gpu_screen().context("sem o Output na placa da janela")?;
        if !screen.same_device(&device.device) {
            bail!("o Output está em outra cópia da placa, não na da janela");
        }
        // O logo no ar com ele mesmo por cima: a placa desenha a camada.
        e.set_preview(Some(logo));
        e.cut();
        wait_program(e, logo, "o logo no ar")?;
        e.overlay_toggle_input(0, logo)?;
        let start = screen.frames(ScreenMonitor::Program);
        wait(
            Duration::from_secs(8),
            "o Output chegar na tela da placa",
            || {
                screen.watch();
                screen.shows(ScreenMonitor::Program)
                    && screen.frames(ScreenMonitor::Program) > start + 10
            },
        )?;
        // A foto (o Output lido de verdade) é igual ao que está na tela.
        wait(
            Duration::from_secs(8),
            "a foto igual ao Output na tela da placa",
            || {
                screen.watch();
                let Some(photo) = e.program_snapshot(Duration::from_secs(1)) else {
                    return false;
                };
                screen
                    .read(&device.queue, ScreenMonitor::Program)
                    .is_ok_and(|shown| shown.data() == photo.data())
            },
        )?;
        // Sem a janela olhar, a placa para de copiar para a tela.
        thread::sleep(Duration::from_millis(1500));
        let idle = screen.frames(ScreenMonitor::Program);
        thread::sleep(Duration::from_millis(500));
        if screen.frames(ScreenMonitor::Program) != idle {
            bail!("a placa continua copiando para a tela sem a janela olhar");
        }
        Ok(())
    })();
    e.overlay_out_all();
    e.update_settings(|c| c.gpu = before)?;
    wait(
        Duration::from_secs(30),
        "o mixer voltar à escolha de antes",
        || !e.gpu_status().mixer_opening,
    )?;
    result?;
    Ok(None)
}

fn camada_travada(s: &mut Soak) -> anyhow::Result<Option<String>> {
    const CH: usize = 3;
    let e = &s.engine;
    let (logo, title, vt) = (s.id(LOGO)?, s.id(LETTERING)?, s.id(VT)?);
    let layer = || e.mixer_status().overlays[CH];
    e.overlay_out_all();
    wait(Duration::from_secs(5), "a camada 4 esvaziar", || {
        layer().input.is_none()
    })?;
    e.update_settings(|c| c.overlays.channels[CH].locked = true)?;
    let saved = e.automation();
    let rule = |id, action| AutomationRule {
        id,
        name: format!("Trava {id}"),
        enabled: true,
        trigger: Trigger::TransmissaoComecou,
        steps: vec![Step {
            delay_secs: 0.0,
            action,
        }],
    };
    e.set_automation(AutomationSettings {
        enabled: false,
        rules: vec![
            rule(
                1,
                Action::OverlayLigar {
                    channel: 4,
                    input: LETTERING.into(),
                },
            ),
            rule(2, Action::OverlayDesligar { channel: 4 }),
        ],
    })?;
    let result = (|| {
        if !layer().locked || !e.overlay_locked(CH) {
            bail!("a camada 4 não aparece travada");
        }
        if e.overlay_toggle_input(CH, logo).is_ok()
            || e.overlay_preview_toggle(CH, logo).is_ok()
            || e.overlay_in(CH, logo).is_ok()
        {
            bail!("o operador conseguiu pôr algo na camada travada");
        }
        thread::sleep(Duration::from_millis(200));
        if layer().input.is_some() || layer().preview.is_some() {
            bail!("a camada travada recebeu algo do operador");
        }
        // A automação põe.
        e.run_rule_now(1)?;
        wait(
            Duration::from_secs(5),
            "a automação pôr o título",
            || layer().input == Some(title) && !layer().leaving,
        )?;
        // O operador não tira, nem pelo "Tirar todas".
        if e.overlay_out(CH).is_ok() {
            bail!("o operador conseguiu tirar a camada travada");
        }
        e.overlay_out_all();
        thread::sleep(Duration::from_millis(300));
        if layer().input != Some(title) || layer().leaving {
            bail!("\"Tirar todas\" tirou a camada travada");
        }
        // O título nela também fica travado e a entrada não fecha.
        if e.input_locked_layer(title) != Some(CH) {
            bail!("o título não aparece na camada travada");
        }
        if e.set_title_text(title, BTreeMap::new()).is_ok() {
            bail!("mudou o texto do título da camada travada");
        }
        if e.remove_input(title).is_ok() {
            bail!("fechou a entrada que estava na camada travada");
        }
        // A automação tira.
        e.run_rule_now(2)?;
        wait(
            Duration::from_secs(5),
            "a automação tirar o título",
            || layer().input.is_none(),
        )?;
        // A PlayList que tira os overlays ao começar também tira a travada.
        e.run_rule_now(1)?;
        wait(Duration::from_secs(5), "a automação pôr de novo", || {
            layer().input == Some(title) && !layer().leaving
        })?;
        e.playlist_select(0);
        e.set_playlist_options(PlaylistOptions {
            clear_overlays: true,
            ..PlaylistOptions::default()
        });
        e.set_playlist_items(vec![PlaylistItem::new(vt)]);
        e.playlist_start(0);
        let cleared = wait(
            Duration::from_secs(5),
            "a PlayList tirar a camada travada",
            || layer().input.is_none(),
        );
        e.playlist_stop();
        e.set_playlist_options(PlaylistOptions::default());
        cleared
    })();
    e.set_automation(saved)?;
    e.update_settings(|c| c.overlays.channels[CH].locked = false)?;
    result?;
    // Destravada: o operador volta a mexer.
    e.overlay_toggle_input(CH, logo)?;
    wait(Duration::from_secs(5), "o operador pôr o logo", || {
        layer().input == Some(logo)
    })?;
    e.overlay_out(CH)?;
    wait(Duration::from_secs(5), "o operador tirar o logo", || {
        layer().input.is_none()
    })?;
    Ok(None)
}

/// O sinal das entradas ao vivo ("1920×1080 · 30 fps · …") e, se a máquina
/// tiver uma câmera de verdade (o GitHub não tem), abrir num modo, trocar
/// para outro com a entrada aberta e conferir o que chega.
fn camera_formato(s: &mut Soak) -> anyhow::Result<Option<String>> {
    use sintonia_core::camera::{CameraMode, CameraSetting, fps_label, size_label};
    use sintonia_core::capture::DeviceCategory;
    let e = &s.engine;
    let cam = s.id(CAM_A)?;
    wait(
        Duration::from_secs(10),
        "o sinal da Câmera A aparecer",
        || {
            e.input_signal(cam)
                .is_some_and(|t| t.contains('×') && t.contains("fps"))
        },
    )?;
    if e.camera_format(cam).is_some() {
        bail!("o gerador veio com formato de câmera");
    }
    if e.set_camera_format(cam, CameraSetting::AUTO).is_ok() {
        bail!("trocar o formato de câmera do gerador deveria dar erro");
    }

    if !e.devices_ready() {
        e.refresh_devices();
        wait(Duration::from_secs(30), "a lista de dispositivos", || {
            e.devices_ready()
        })?;
    }
    let camera = e
        .capture_devices()
        .into_iter()
        .find(|d| d.category == DeviceCategory::Camera && d.modes.len() >= 2);
    let Some(dev) = camera else {
        return Ok(Some(
            "sem câmera com dois modos nesta máquina: só o sinal do gerador foi conferido".into(),
        ));
    };
    // O menor modo e outro de tamanho ou fps diferente.
    let a = *dev.modes.last().context("modos da câmera")?;
    let b = dev
        .modes
        .iter()
        .copied()
        .find(|m| (m.width, m.height) != (a.width, a.height))
        .unwrap_or(dev.modes[0]);
    let prefix = |m: &CameraMode| {
        format!(
            "{} · {}",
            size_label(m.width, m.height),
            fps_label(m.fps_num, m.fps_den)
        )
    };
    let id = e.add_capture_input(&CaptureRequest {
        video: Some(VideoChoice::Camera {
            key: dev.key.clone(),
            setting: CameraSetting::exactly(&a),
        }),
        audio: AudioChoice::None,
        title: Some(format!("Câmera do soak {}", s.round)),
    })?;
    let result = (|| {
        wait(
            Duration::from_secs(20),
            "a câmera abrir no modo pedido",
            || {
                e.input_signal(id)
                    .is_some_and(|t| t.starts_with(&prefix(&a)))
            },
        )?;
        let info = e.camera_format(id).context("formato da câmera")?;
        if info.mode != Some(a) {
            bail!("pedido {}, em uso {:?}", a.label(), info.mode);
        }
        e.set_camera_format(id, CameraSetting::exactly(&b))?;
        wait(
            Duration::from_secs(20),
            "a câmera reabrir no outro modo",
            || {
                e.input_signal(id)
                    .is_some_and(|t| t.starts_with(&prefix(&b)))
            },
        )?;
        let info = e.camera_format(id).context("formato da câmera")?;
        if info.setting != CameraSetting::exactly(&b) {
            bail!("a escolha não ficou guardada: {}", info.setting.label());
        }
        let auto = sintonia_core::camera::resolve(&dev.modes, &CameraSetting::AUTO, &e.format())
            .context("o automático não achou modo")?;
        e.set_camera_format(id, CameraSetting::AUTO)?;
        wait(
            Duration::from_secs(20),
            "a câmera reabrir no automático",
            || {
                e.input_signal(id)
                    .is_some_and(|t| t.starts_with(&prefix(&auto)))
            },
        )
    })();
    e.remove_input(id)?;
    result?;
    Ok(None)
}

// ------------------------------------------------------------------ saúde

#[derive(Default)]
struct Stat {
    runs: usize,
    failures: usize,
    skipped: usize,
    total: Duration,
    max: Duration,
    first_error: Option<(u32, String)>,
    skip_reason: Option<String>,
}

impl Stat {
    fn record(&mut self, round: u32, took: Duration, result: &anyhow::Result<Option<String>>) {
        self.runs += 1;
        self.total += took;
        self.max = self.max.max(took);
        match result {
            Ok(None) => {}
            Ok(Some(why)) => {
                self.skipped += 1;
                self.skip_reason.get_or_insert_with(|| why.clone());
            }
            Err(e) => {
                self.failures += 1;
                self.first_error
                    .get_or_insert_with(|| (round, format!("{e:#}")));
            }
        }
    }
}

/// Amostra por rodada: quadros do mixer, memória (Linux, Windows, macOS) e
/// threads (só no Linux).
#[derive(Default)]
struct Health {
    samples: Vec<Sample>,
    problems: Vec<String>,
}

struct Sample {
    round: u32,
    frames: u64,
    dropped: u64,
    fps: f32,
    rss_mb: Option<f64>,
    threads: Option<u64>,
    inputs: usize,
}

impl Health {
    fn check(&mut self, soak: &Soak) {
        let e = &soak.engine;
        let m = e.mixer_status();
        let frames = m.stats.frame_count;
        // O mixer nunca para de desenhar.
        if frames <= soak.last_frames {
            self.problems.push(format!(
                "rodada {}: o mixer parou de desenhar ({frames} quadros)",
                soak.round
            ));
        }
        // As entradas da base continuam abertas e sem erro.
        let inputs = e.inputs();
        for title in &soak.base {
            match inputs.iter().find(|i| i.title == *title) {
                None => self
                    .problems
                    .push(format!("rodada {}: a entrada {title} sumiu", soak.round)),
                Some(i) if is_error(&i.state) && *title != SRT => self.problems.push(format!(
                    "rodada {}: {title} com erro: {:?}",
                    soak.round, i.state
                )),
                Some(_) => {}
            }
        }
        if inputs.len() != soak.base.len() {
            self.problems.push(format!(
                "rodada {}: {} entradas abertas (esperava {})",
                soak.round,
                inputs.len(),
                soak.base.len()
            ));
        }
        let (rss_mb, threads) = proc_status();
        self.samples.push(Sample {
            round: soak.round,
            frames,
            dropped: m.stats.dropped_frames,
            fps: m.stats.fps,
            rss_mb,
            threads,
            inputs: inputs.len(),
        });
    }

    fn last_line(&self) -> String {
        self.samples.last().map_or_else(String::new, |s| {
            format!(
                "{} quadros · {:.1} fps · {} descartados · memória {} · threads {}",
                s.frames,
                s.fps,
                s.dropped,
                s.rss_mb.map_or("n/d".into(), |m| format!("{m:.0} MB")),
                s.threads.map_or("n/d".into(), |t| t.to_string())
            )
        })
    }

    /// Problemas da execução inteira: os das rodadas + vazamentos.
    fn verdict(&self, max_mem_mb: f64, max_threads: f64) -> Vec<String> {
        let mut out = self.problems.clone();
        // Base: depois da 1ª rodada (caches e pipelines já aquecidos).
        let (Some(base), Some(last)) = (self.samples.get(1), self.samples.last()) else {
            return out;
        };
        if let (Some(a), Some(b)) = (base.rss_mb, last.rss_mb)
            && b - a > max_mem_mb
        {
            out.push(format!(
                "memória cresceu {:.0} MB (de {a:.0} para {b:.0}; limite {max_mem_mb:.0})",
                b - a
            ));
        }
        if let (Some(a), Some(b)) = (base.threads, last.threads)
            && (b as f64 - a as f64) > max_threads
        {
            out.push(format!(
                "threads cresceram {} (de {a} para {b}; limite {max_threads:.0})",
                b - a
            ));
        }
        out
    }
}

fn report(
    soak: &Soak,
    stats: &[Stat],
    health: &Health,
    problems: &[String],
    took: Duration,
) -> String {
    let failures: usize = stats.iter().map(|s| s.failures).sum();
    let ok = failures == 0 && problems.is_empty();
    let mut r = String::new();
    let _ = writeln!(
        r,
        "## Soak da engine — {}\n",
        if ok { "aprovado" } else { "REPROVADO" }
    );
    let _ = writeln!(
        r,
        "{} rodadas em {:.1} min · {} · {}\n",
        soak.round,
        took.as_secs_f64() / 60.0,
        std::env::consts::OS,
        health.last_line()
    );
    let _ = writeln!(r, "| Etapa | Rodou | Falhou | Ignorada | Média | Máx. |");
    let _ = writeln!(r, "|---|---:|---:|---:|---:|---:|");
    for ((name, _), s) in ETAPAS.iter().zip(stats) {
        let avg = s
            .total
            .checked_div(s.runs.max(1) as u32)
            .unwrap_or_default();
        let _ = writeln!(
            r,
            "| {name} | {} | {} | {} | {avg:.1?} | {:.1?} |",
            s.runs, s.failures, s.skipped, s.max
        );
    }
    let notes: Vec<String> = ETAPAS
        .iter()
        .zip(stats)
        .filter_map(|((name, _), s)| {
            s.first_error
                .as_ref()
                .map(|(round, e)| format!("- **{name}** (rodada {round}): {e}"))
                .or_else(|| {
                    s.skip_reason
                        .as_ref()
                        .map(|w| format!("- {name}: ignorada — {w}"))
                })
        })
        .collect();
    if !notes.is_empty() {
        let _ = writeln!(r, "\n### Falhas e etapas ignoradas\n\n{}", notes.join("\n"));
    }
    if !problems.is_empty() {
        let _ = writeln!(
            r,
            "\n### Saúde\n\n{}",
            problems
                .iter()
                .map(|p| format!("- {p}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    let _ = writeln!(r, "\n### Por rodada\n");
    let _ = writeln!(
        r,
        "| Rodada | Quadros | fps | Descartados | Memória | Threads | Entradas |"
    );
    let _ = writeln!(r, "|---:|---:|---:|---:|---:|---:|---:|");
    for s in &health.samples {
        let _ = writeln!(
            r,
            "| {} | {} | {:.1} | {} | {} | {} | {} |",
            s.round,
            s.frames,
            s.fps,
            s.dropped,
            s.rss_mb.map_or("n/d".into(), |m| format!("{m:.0} MB")),
            s.threads.map_or("n/d".into(), |t| t.to_string()),
            s.inputs
        );
    }
    r
}

/// Se uma etapa ficar parada tempo demais, é travamento: registra e encerra.
fn watchdog(current: Arc<Mutex<(String, Instant)>>, limit: Duration, report: Option<PathBuf>) {
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_secs(1));
            let (name, since) = current.lock().clone();
            if since.elapsed() > limit {
                let text = format!(
                    "## Soak da engine — TRAVOU\n\nA etapa **{name}** ficou parada por mais de \
                     {} s (sem responder). Veja o log acima dela.\n",
                    limit.as_secs()
                );
                eprintln!("{text}");
                if let Some(path) = &report {
                    let _ = std::fs::write(path, &text);
                }
                std::process::exit(3);
            }
        }
    });
}

// ------------------------------------------------------------------ ajudas

// ------------------------------------------------------------------ MediaMTX

/// Servidor MediaMTX para transmitir de verdade e ler de volta. Endereço em
/// `SINTONIA_SOAK_MEDIAMTX` (ex.: `127.0.0.1`); o workflow Soak sobe um com
/// `scripts/soak/mediamtx.sh`. Portas padrão do MediaMTX: RTMP 1935, RTSP
/// 8554, SRT 8890 e a API (ligada com `MTX_API=yes`) 9997.
struct MediaMtx {
    host: String,
}

/// Um caminho no ar no MediaMTX.
struct MtxPath {
    /// Quem publica: tipo ("rtmpConn", "srtConn"...) e id (para derrubar).
    source_type: String,
    source_id: String,
    /// Faixas (vídeo, som) e bytes recebidos.
    tracks: usize,
    bytes: u64,
}

impl MediaMtx {
    fn from_env() -> Option<Self> {
        let host = std::env::var("SINTONIA_SOAK_MEDIAMTX").ok()?;
        let host = host.trim();
        (!host.is_empty()).then(|| Self {
            host: host.to_owned(),
        })
    }

    /// Pedido à API (HTTP/1.0, sem biblioteca): (código, corpo).
    fn api(&self, method: &str, path: &str) -> anyhow::Result<(u16, String)> {
        use std::io::{Read, Write};
        let mut conn = std::net::TcpStream::connect((self.host.as_str(), 9997))
            .with_context(|| format!("API do MediaMTX em {}:9997", self.host))?;
        conn.set_read_timeout(Some(Duration::from_secs(5)))?;
        conn.set_write_timeout(Some(Duration::from_secs(5)))?;
        write!(
            conn,
            "{method} /v3/{path} HTTP/1.0\r\nHost: {}\r\nContent-Length: 0\r\n\r\n",
            self.host
        )?;
        let mut raw = String::new();
        conn.read_to_string(&mut raw)?;
        let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw.as_str(), ""));
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse().ok())
            .unwrap_or(0);
        Ok((status, body.to_owned()))
    }

    /// O caminho, se alguém está publicando nele agora.
    fn online(&self, name: &str) -> anyhow::Result<Option<MtxPath>> {
        let (status, body) = self.api("GET", &format!("paths/get/{name}"))?;
        if status == 404 {
            return Ok(None);
        }
        if status != 200 {
            bail!("API do MediaMTX respondeu {status}: {body}");
        }
        let v: serde_json::Value = serde_json::from_str(&body)
            .with_context(|| format!("resposta da API do MediaMTX: {body}"))?;
        // "online" nas versões novas; "ready" nas antigas.
        let on = v["online"]
            .as_bool()
            .or_else(|| v["ready"].as_bool())
            .unwrap_or(false);
        if !on {
            return Ok(None);
        }
        let text = |x: &serde_json::Value| x.as_str().unwrap_or_default().to_owned();
        Ok(Some(MtxPath {
            source_type: text(&v["source"]["type"]),
            source_id: text(&v["source"]["id"]),
            tracks: v["tracks2"]
                .as_array()
                .or_else(|| v["tracks"].as_array())
                .map_or(0, Vec::len),
            bytes: v["inboundBytes"]
                .as_u64()
                .or_else(|| v["bytesReceived"].as_u64())
                .unwrap_or(0),
        }))
    }

    /// Derruba quem está publicando no caminho (como uma queda de rede).
    fn kick(&self, path: &MtxPath) -> anyhow::Result<()> {
        let kind = match path.source_type.as_str() {
            "rtmpConn" => "rtmpconns",
            "srtConn" => "srtconns",
            other => bail!("não sei derrubar uma conexão \"{other}\" no MediaMTX"),
        };
        let (status, body) = self.api("POST", &format!("{kind}/kick/{}", path.source_id))?;
        if status != 200 {
            bail!("MediaMTX não derrubou a conexão ({status}): {body}");
        }
        Ok(())
    }
}

fn env_num(name: &str, default: f64) -> f64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().replace(',', ".").parse().ok())
        .unwrap_or(default)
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

fn wait(timeout: Duration, what: &str, mut cond: impl FnMut() -> bool) -> anyhow::Result<()> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(25));
    }
    bail!("esperou {timeout:?} por {what}")
}

fn wait_program(e: &Engine, id: InputId, what: &str) -> anyhow::Result<()> {
    wait(Duration::from_secs(6), what, || {
        let m = e.mixer_status();
        m.program == Some(id) && m.transition.is_none()
    })
}

fn wait_running(state: impl Fn() -> OutputState, what: &str) -> anyhow::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        match state() {
            OutputState::Running { .. } => return Ok(()),
            OutputState::Error(e) => bail!("{what}: {e}"),
            _ => thread::sleep(Duration::from_millis(25)),
        }
    }
    bail!("esperou 20 s por {what}")
}

fn next_preset_event(e: &Engine) -> anyhow::Result<PresetEvent> {
    let deadline = Instant::now() + Duration::from_secs(40);
    while Instant::now() < deadline {
        if let Some(ev) = e.take_preset_events().into_iter().next() {
            return Ok(ev);
        }
        thread::sleep(Duration::from_millis(25));
    }
    bail!("o preset não terminou em 40 s")
}

fn is_error(state: &PlaybackState) -> bool {
    matches!(state, PlaybackState::Error(_))
}

fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn files_in(dir: &Path) -> Vec<(String, u64)> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| {
                    let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                    (e.file_name().to_string_lossy().into_owned(), size)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Apaga os arquivos da pasta. No Windows um arquivo que a gravação ainda não
/// soltou não pode ser apagado: tenta de novo por até 5 s, senão o que sobra
/// atrapalha a contagem da próxima etapa.
fn clear_dir(dir: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let mut left = false;
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            left |= std::fs::remove_file(entry.path()).is_err();
        }
        if !left || Instant::now() >= deadline {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Memória (MB) e threads do processo. Linux: `/proc/self/status`; Windows e
/// macOS: só a memória, pelo `tasklist`/`ps` (o mesmo número do Gerenciador
/// de Tarefas / Monitor de Atividade).
fn proc_status() -> (Option<f64>, Option<u64>) {
    let Ok(text) = std::fs::read_to_string("/proc/self/status") else {
        return (memoria_mb(&[std::process::id()]), None);
    };
    let field = |name: &str| {
        text.lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
    };
    (
        field("VmRSS:").map(|kb| kb as f64 / 1024.0),
        field("Threads:"),
    )
}

/// Só os dígitos de um texto ("1.234.567 K" → 1234567).
fn digitos(t: &str) -> Option<u64> {
    let d: String = t.chars().filter(char::is_ascii_digit).collect();
    d.parse().ok()
}

/// Memória somada (MB) dos processos `pids`, por linha de comando.
fn memoria_mb(pids: &[u32]) -> Option<f64> {
    let mut total_kb = 0u64;
    for pid in pids {
        let kb = if cfg!(windows) {
            // "nome.exe","1234","Console","1","123.456 K"
            let out = std::process::Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
                .output()
                .ok()?;
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            text.lines()
                .find(|l| l.starts_with('"'))
                .and_then(|l| l.rsplit("\",\"").next())
                .and_then(digitos)?
        } else {
            let out = std::process::Command::new("ps")
                .args(["-o", "rss=", "-p", &pid.to_string()])
                .output()
                .ok()?;
            digitos(String::from_utf8_lossy(&out.stdout).trim())?
        };
        total_kb += kb;
    }
    Some(total_kb as f64 / 1024.0)
}

/// Processos do auxiliar do navegador (e os do Chromium que ele abre) que
/// estão rodando agora.
fn processos_do_navegador() -> Vec<u32> {
    let Some(aux) = std::env::var_os(sintonia_media::browser::VAR_AUXILIAR) else {
        return Vec::new();
    };
    let aux = std::path::PathBuf::from(aux);
    let proprio = std::process::id();
    let pids: Vec<u32> = if cfg!(windows) {
        let nome = aux
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("IMAGENAME eq {nome}"), "/FO", "CSV", "/NH"])
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter(|l| l.starts_with('"'))
                    .filter_map(|l| l.split("\",\"").nth(1).and_then(digitos))
                    .filter_map(|p| u32::try_from(p).ok())
                    .collect()
            })
            .unwrap_or_default()
    } else {
        // O Chromium abre os filhos com o mesmo executável (no macOS, os
        // "Helper" ficam dentro da mesma pasta): o caminho aparece no comando.
        let pasta = aux.parent().unwrap_or(&aux).to_string_lossy().into_owned();
        std::process::Command::new("pgrep")
            .args(["-f", &pasta])
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter_map(|l| l.trim().parse::<u32>().ok())
                    .collect()
            })
            .unwrap_or_default()
    };
    pids.into_iter().filter(|p| *p != proprio).collect()
}

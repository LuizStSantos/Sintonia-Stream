//! Entrada **Navegador**: o Chromium roda no auxiliar `sintonia-navegador`,
//! outro processo (se a página travar ou o Chromium cair, o switcher continua
//! no ar). Aqui o auxiliar é iniciado, vigiado e reaberto, e o que ele manda
//! vira vídeo e áudio de dois `appsrc` ligados aos ramos comuns.
//!
//! ```text
//! sintonia-navegador ──TCP 127.0.0.1──► leitor ─┬─ appsrc (BGRA)    → ramo de vídeo
//!          ▲                                     └─ appsrc (F32 48k) → ramo de áudio
//!          └── escritor ◄── comandos (mouse, teclado, endereço) da interface/API
//! ```
//!
//! A conversa segue `sintonia_core::navegador`. A porta só aceita conexões
//! de 127.0.0.1 e a primeira mensagem precisa trazer a chave aleatória
//! passada na linha de comando do auxiliar.

use std::collections::BTreeSet;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use gst::prelude::*;
use parking_lot::Mutex;
use sintonia_core::navegador::{self as nav, Comando, EstadoNavegador, Evento, Inicio, Mensagem};
use sintonia_core::state::PlaybackState;

use crate::error::{MediaError, MediaResult};
use crate::util::audio_caps;

/// Quanto esperar o auxiliar conectar (o Chromium leva alguns segundos na
/// primeira vez, criando o perfil).
const ESPERA_CONEXAO: Duration = Duration::from_secs(30);
/// Espera antes de reabrir um auxiliar que caiu (dobra a cada queda rápida).
const REABRIR_MIN: Duration = Duration::from_secs(2);
const REABRIR_MAX: Duration = Duration::from_secs(30);
/// Ficou no ar este tempo: a próxima queda volta a esperar pouco.
const VIVEU_BEM: Duration = Duration::from_secs(30);
/// Variável de ambiente com o caminho do auxiliar (desenvolvimento, testes).
pub const VAR_AUXILIAR: &str = "SINTONIA_NAVEGADOR";

/// Mensagem quando o auxiliar não vem nesta cópia do programa.
pub const NAO_INSTALADO: &str = "o navegador embutido não está instalado nesta cópia do \
     Sintonia (falta a pasta \"navegador\" ao lado do programa)";

/// Sem som da página há mais que isso: os quadros passam a levar silêncio.
const SEM_SOM: Duration = Duration::from_millis(250);

/// O que abrir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserSpec {
    pub inicio: Inicio,
    /// Desenhar com a GPU (sem ela, no processador: funciona em qualquer máquina).
    pub gpu: bool,
}

fn nome_do_programa() -> String {
    format!("{}{}", nav::PROGRAMA, std::env::consts::EXE_SUFFIX)
}

/// Onde está o auxiliar: `SINTONIA_NAVEGADOR`, a pasta `navegador/` ao lado do
/// executável, o próprio lado do executável, o pacote do Mac ou a instalação
/// do Linux (`/usr/lib/sintonia-stream/navegador` ou a mesma pasta em `~/.local/lib`).
pub fn helper_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(VAR_AUXILIAR).map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let nome = nome_do_programa();
    let mut candidatos = vec![dir.join("navegador").join(&nome), dir.join(&nome)];
    if cfg!(target_os = "macos") {
        candidatos.push(
            dir.join("../Frameworks/Sintonia Navegador.app/Contents/MacOS")
                .join(&nome),
        );
    }
    if cfg!(target_os = "linux") {
        // .deb e o instalar.sh do .tar.gz (sem sudo, em ~/.local).
        candidatos.push(Path::new("/usr/lib/sintonia-stream/navegador").join(&nome));
        if let Some(casa) = std::env::var_os("HOME") {
            candidatos.push(
                Path::new(&casa)
                    .join(".local/lib/sintonia-stream/navegador")
                    .join(&nome),
            );
        }
    }
    candidatos.into_iter().find(|p| p.is_file())
}

/// O navegador embutido está disponível nesta instalação.
pub fn available() -> bool {
    helper_path().is_some()
}

// ---------------------------------------------------------------- perfis

static PERFIS_EM_USO: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());

/// Pasta de perfil do Chromium (cookies, logins). Duas instâncias não podem
/// usar a mesma ao mesmo tempo: cada entrada aberta pega o menor número livre,
/// então a primeira entrada Navegador sempre reencontra os logins do `perfil-1`.
struct Perfil {
    numero: u32,
    dir: PathBuf,
}

impl Perfil {
    fn reservar() -> MediaResult<Self> {
        let base = sintonia_core::settings::Settings::browser_profiles_dir()
            .unwrap_or_else(|| std::env::temp_dir().join("sintonia-navegador"));
        let numero = {
            let mut usados = PERFIS_EM_USO.lock();
            let n = (1..).find(|n| !usados.contains(n)).unwrap_or(1);
            usados.insert(n);
            n
        };
        let dir = base.join(format!("perfil-{numero}"));
        if let Err(e) = std::fs::create_dir_all(&dir) {
            PERFIS_EM_USO.lock().remove(&numero);
            return Err(MediaError::Gst(format!(
                "não foi possível criar a pasta do navegador ({}): {e}",
                dir.display()
            )));
        }
        Ok(Self { numero, dir })
    }
}

impl Drop for Perfil {
    fn drop(&mut self) {
        PERFIS_EM_USO.lock().remove(&self.numero);
    }
}

/// Chave aleatória (128 bits) para o auxiliar se apresentar.
fn chave_aleatoria() -> String {
    let parte = |extra: u128| {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(extra);
        h.write_u32(std::process::id());
        h.finish()
    };
    let agora = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{:016x}{:016x}", parte(agora), parte(agora.rotate_left(64)))
}

/// Só o host do endereço, para o log (o caminho pode ter tokens).
pub fn url_host(url: &str) -> &str {
    let sem_esquema = url.split_once("://").map_or(url, |(_, r)| r);
    sem_esquema
        .split(['/', '?', '#'])
        .next()
        .and_then(|h| h.rsplit('@').next())
        .unwrap_or(sem_esquema)
}

// ---------------------------------------------------------------- fontes

/// Os dois `appsrc` da entrada (vídeo BGRA e, se pedido, áudio).
pub(crate) struct Fontes {
    pub video: gst_app::AppSrc,
    pub audio: Option<gst_app::AppSrc>,
    fps: u32,
}

/// Caps do vídeo da página. A taxa é a pedida ao Chromium; cada buffer leva a
/// duração de um quadro (o `videorate` das miniaturas aborta sem ela).
fn caps_bgra(largura: u32, altura: u32, fps: u32) -> gst::Caps {
    gst::Caps::builder("video/x-raw")
        .field("format", "BGRA")
        .field("width", i32::try_from(largura).unwrap_or(1920))
        .field("height", i32::try_from(altura).unwrap_or(1080))
        .field(
            "framerate",
            gst::Fraction::new(i32::try_from(fps.max(1)).unwrap_or(30), 1),
        )
        .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
        .build()
}

fn appsrc(nome: &str, caps: &gst::Caps, max_bytes: u64) -> gst_app::AppSrc {
    let src = gst_app::AppSrc::builder()
        .name(nome)
        .caps(caps)
        .format(gst::Format::Time)
        .is_live(true)
        .do_timestamp(true)
        .max_bytes(max_bytes)
        .build();
    // Se o pipeline não consumir (reabrindo), descarta o mais velho em vez de
    // acumular memória.
    if src.has_property("leaky-type") {
        src.set_property_from_str("leaky-type", "downstream");
    }
    src
}

impl Fontes {
    pub(crate) fn new(spec: &BrowserSpec, com_audio: bool) -> Self {
        let (l, a) = (spec.inicio.largura, spec.inicio.altura);
        let quadro = u64::from(l) * u64::from(a) * 4;
        Self {
            video: appsrc(
                "navegador-video",
                &caps_bgra(l, a, spec.inicio.fps),
                quadro * 3,
            ),
            audio: com_audio.then(|| {
                appsrc(
                    "navegador-audio",
                    &audio_caps(),
                    u64::from(nav::TAXA_AUDIO * nav::CANAIS_AUDIO) * 4,
                )
            }),
            fps: spec.inicio.fps.max(1),
        }
    }
}

// ---------------------------------------------------------------- ligação

struct Compartilhado {
    parar: AtomicBool,
    estado: Mutex<EstadoNavegador>,
    /// Conexão atual com o auxiliar (para o escritor e para fechar).
    sock: Mutex<Option<TcpStream>>,
    filho: Mutex<Option<Child>>,
    situacao: Arc<Mutex<PlaybackState>>,
}

impl Compartilhado {
    fn situacao(&self, s: PlaybackState) {
        *self.situacao.lock() = s;
    }

    fn parar(&self) -> bool {
        self.parar.load(Ordering::Acquire)
    }

    /// Espera `tempo` (ou até pedirem para parar).
    fn dormir(&self, tempo: Duration) {
        let fim = Instant::now() + tempo;
        while !self.parar() && Instant::now() < fim {
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Fecha a conexão e o processo do auxiliar.
    fn derrubar(&self) {
        if let Some(s) = self.sock.lock().take() {
            let _ = s.shutdown(Shutdown::Both);
        }
        if let Some(mut f) = self.filho.lock().take() {
            let fim = Instant::now() + Duration::from_secs(2);
            while Instant::now() < fim {
                if matches!(f.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let _ = f.kill();
            let _ = f.wait();
        }
    }
}

/// O auxiliar de uma entrada Navegador: abre, vigia, reabre e conversa.
pub(crate) struct BrowserLink {
    comp: Arc<Compartilhado>,
    comandos: mpsc::Sender<Comando>,
    threads: Vec<JoinHandle<()>>,
}

impl BrowserLink {
    pub(crate) fn start(
        spec: BrowserSpec,
        fontes: Fontes,
        situacao: Arc<Mutex<PlaybackState>>,
        titulo: &str,
    ) -> MediaResult<Self> {
        let perfil = Perfil::reservar()?;
        let comp = Arc::new(Compartilhado {
            parar: AtomicBool::new(false),
            estado: Mutex::new(EstadoNavegador {
                url: spec.inicio.url.clone(),
                largura: spec.inicio.largura,
                altura: spec.inicio.altura,
                carregando: true,
                ..Default::default()
            }),
            sock: Mutex::new(None),
            filho: Mutex::new(None),
            situacao,
        });
        let (tx, rx) = mpsc::channel::<Comando>();
        let escritor = {
            let comp = Arc::clone(&comp);
            thread::Builder::new()
                .name("navegador-comandos".into())
                .spawn(move || escrever_comandos(&comp, &rx))
                .map_err(|e| MediaError::Gst(format!("thread do navegador: {e}")))?
        };
        let vigia = {
            let comp = Arc::clone(&comp);
            let nome = titulo.to_owned();
            thread::Builder::new()
                .name("navegador".into())
                .spawn(move || vigiar(&comp, &spec, &fontes, &perfil, &nome))
                .map_err(|e| MediaError::Gst(format!("thread do navegador: {e}")))?
        };
        Ok(Self {
            comp,
            comandos: tx,
            threads: vec![escritor, vigia],
        })
    }

    /// Manda um comando (não bloqueia; perdido se o auxiliar estiver reabrindo).
    pub(crate) fn send(&self, c: Comando) {
        if let Comando::Tamanho { largura, altura } = c {
            let mut e = self.comp.estado.lock();
            e.largura = largura;
            e.altura = altura;
        }
        let _ = self.comandos.send(c);
    }

    pub(crate) fn state(&self) -> EstadoNavegador {
        self.comp.estado.lock().clone()
    }
}

impl Drop for BrowserLink {
    fn drop(&mut self) {
        self.comp.parar.store(true, Ordering::Release);
        // Pede para fechar com calma (cookies salvos); `derrubar` força se não.
        if let Some(s) = self.comp.sock.lock().as_mut() {
            let _ = s.write_all(Comando::Sair.linha().as_bytes());
        }
        self.comp.derrubar();
        // O canal fecha junto: o escritor sai.
        let (tx, _) = mpsc::channel();
        self.comandos = tx;
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Repassa os comandos para o auxiliar conectado.
fn escrever_comandos(comp: &Compartilhado, rx: &mpsc::Receiver<Comando>) {
    loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(c) => {
                let linha = c.linha();
                let mut sock = comp.sock.lock();
                if let Some(s) = sock.as_mut()
                    && s.write_all(linha.as_bytes()).is_err()
                {
                    // O leitor percebe a queda e reabre.
                    let _ = s.shutdown(Shutdown::Both);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) if !comp.parar() => {}
            Err(_) => return,
        }
    }
}

/// Abre o auxiliar, lê até ele cair e reabre, até a entrada fechar.
fn vigiar(comp: &Compartilhado, spec: &BrowserSpec, fontes: &Fontes, perfil: &Perfil, nome: &str) {
    let mut espera = REABRIR_MIN;
    while !comp.parar() {
        // Reabre no endereço em que estava (a pessoa pode ter navegado).
        let mut inicio = spec.inicio.clone();
        {
            let e = comp.estado.lock();
            if !e.url.is_empty() {
                inicio.url.clone_from(&e.url);
            }
            inicio.largura = e.largura;
            inicio.altura = e.altura;
        }
        let resultado = rodar(comp, &inicio, spec.gpu, fontes, perfil, nome);
        comp.derrubar();
        if comp.parar() {
            return;
        }
        match resultado {
            Ok(viveu) => {
                tracing::warn!(entrada = nome, "o navegador fechou; reabrindo");
                comp.situacao(PlaybackState::Error(
                    "o navegador fechou — reabrindo".into(),
                ));
                espera = if viveu >= VIVEU_BEM {
                    REABRIR_MIN
                } else {
                    (espera * 2).min(REABRIR_MAX)
                };
            }
            Err(e) => {
                tracing::warn!(entrada = nome, "navegador: {e}");
                comp.situacao(PlaybackState::Error(e.clone()));
                if e == NAO_INSTALADO {
                    return;
                }
                espera = (espera * 2).min(REABRIR_MAX);
            }
        }
        comp.dormir(espera);
    }
}

/// Uma vida do auxiliar: inicia, conecta, lê até cair. Devolve quanto tempo
/// ficou no ar.
fn rodar(
    comp: &Compartilhado,
    inicio: &Inicio,
    gpu: bool,
    fontes: &Fontes,
    perfil: &Perfil,
    nome: &str,
) -> Result<Duration, String> {
    let exe = helper_path().ok_or_else(|| NAO_INSTALADO.to_owned())?;
    let ouvinte = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|l| l.set_nonblocking(true).map(|()| l))
        .map_err(|e| format!("não abriu a porta local do navegador: {e}"))?;
    let porta = ouvinte
        .local_addr()
        .map_err(|e| format!("porta local: {e}"))?
        .port();
    let chave = chave_aleatoria();

    let mut cmd = Command::new(&exe);
    cmd.arg("--porta")
        .arg(porta.to_string())
        .arg("--chave")
        .arg(&chave)
        .arg("--perfil")
        .arg(&perfil.dir)
        .args(inicio.argumentos())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if gpu {
        cmd.arg("--gpu");
    }
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    comp.situacao(PlaybackState::Loading);
    let mut filho = cmd
        .spawn()
        .map_err(|e| format!("o navegador não abriu ({}): {e}", exe.display()))?;
    tracing::info!(
        entrada = nome,
        host = url_host(&inicio.url),
        "navegador iniciado"
    );
    if let Some(err) = filho.stderr.take() {
        let nome = nome.to_owned();
        let _ = thread::Builder::new()
            .name("navegador-log".into())
            .spawn(move || registrar_log(err, &nome));
    }
    *comp.filho.lock() = Some(filho);
    let comeco = Instant::now();

    let sock = loop {
        if comp.parar() {
            return Ok(comeco.elapsed());
        }
        match ouvinte.accept() {
            Ok((s, de)) if de.ip().is_loopback() => break s,
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) => return Err(format!("porta local do navegador: {e}")),
        }
        if let Some(f) = comp.filho.lock().as_mut()
            && let Ok(Some(s)) = f.try_wait()
        {
            return Err(format!("o navegador fechou ao abrir ({s})"));
        }
        if comeco.elapsed() > ESPERA_CONEXAO {
            return Err("o navegador não respondeu".into());
        }
        thread::sleep(Duration::from_millis(50));
    };
    drop(ouvinte);
    let _ = sock.set_nonblocking(false);
    let _ = sock.set_nodelay(true);
    let _ = sock.set_write_timeout(Some(Duration::from_secs(2)));
    let leitura = sock
        .try_clone()
        .map_err(|e| format!("conexão do navegador: {e}"))?;
    let mut r = BufReader::with_capacity(1 << 20, leitura);
    match nav::ler(&mut r) {
        Ok(Mensagem::Evento(Evento::Ola { chave: c })) if c == chave => {}
        _ => return Err("o navegador respondeu fora do combinado".into()),
    }
    *comp.sock.lock() = Some(sock);

    let mut tamanho = (0, 0);
    let mut no_ar = false;
    let duracao_quadro = gst::ClockTime::SECOND / u64::from(fontes.fps);
    // Página sem som: o Chromium não manda áudio nenhum, e o ramo de áudio da
    // entrada sem a primeira amostra segura o pipeline (o vídeo congela no
    // primeiro quadro). Enquanto não chega som, cada quadro leva junto o
    // silêncio da sua duração; isso também mantém o mixer recebendo.
    let silencio_quadro = (nav::TAXA_AUDIO / fontes.fps) as usize * nav::CANAIS_AUDIO as usize;
    let mut ultimo_som: Option<Instant> = None;
    while let Ok(m) = nav::ler(&mut r) {
        match m {
            Mensagem::Video {
                largura,
                altura,
                bgra,
            } => {
                if tamanho != (largura, altura) {
                    tamanho = (largura, altura);
                    fontes
                        .video
                        .set_caps(Some(&caps_bgra(largura, altura, fontes.fps)));
                }
                let mut buf = gst::Buffer::from_mut_slice(bgra);
                if let Some(b) = buf.get_mut() {
                    b.set_duration(duracao_quadro);
                }
                let _ = fontes.video.push_buffer(buf);
                if let Some(a) = &fontes.audio
                    && ultimo_som.is_none_or(|t| t.elapsed() > SEM_SOM)
                {
                    let mut buf = gst::Buffer::from_mut_slice(vec![0u8; silencio_quadro * 4]);
                    if let Some(b) = buf.get_mut() {
                        b.set_duration(duracao_quadro);
                    }
                    let _ = a.push_buffer(buf);
                }
                if !no_ar {
                    no_ar = true;
                    comp.situacao(PlaybackState::Playing);
                }
            }
            Mensagem::Audio(amostras) => {
                ultimo_som = Some(Instant::now());
                if let Some(a) = &fontes.audio {
                    let mut bytes = Vec::with_capacity(amostras.len() * 4);
                    for s in amostras {
                        bytes.extend_from_slice(&s.to_le_bytes());
                    }
                    let quadros = (bytes.len() / 4 / nav::CANAIS_AUDIO as usize) as u64;
                    let mut buf = gst::Buffer::from_mut_slice(bytes);
                    if let Some(b) = buf.get_mut() {
                        b.set_duration(gst::ClockTime::from_nseconds(
                            quadros * 1_000_000_000 / u64::from(nav::TAXA_AUDIO),
                        ));
                    }
                    let _ = a.push_buffer(buf);
                }
            }
            Mensagem::Evento(e) => comp.estado.lock().aplicar(&e),
        }
    }
    Ok(comeco.elapsed())
}

/// Linhas do auxiliar no log do Sintonia. As do Chromium (muito barulhentas)
/// só em `debug`; as do auxiliar em `warn`.
fn registrar_log(err: impl std::io::Read, nome: &str) {
    for linha in BufReader::new(err).lines().map_while(Result::ok) {
        if linha.starts_with(nav::PROGRAMA) {
            tracing::warn!(entrada = nome, "{linha}");
        } else {
            tracing::debug!(entrada = nome, "chromium: {linha}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_shows_only_the_host() {
        assert_eq!(url_host("https://youtube.com/watch?v=1"), "youtube.com");
        assert_eq!(url_host("https://u:p@painel.x/a?token=9"), "painel.x");
        assert_eq!(url_host("about:blank"), "about:blank");
    }

    #[test]
    fn each_open_browser_gets_its_own_profile() {
        let a = Perfil::reservar().expect("perfil a");
        let b = Perfil::reservar().expect("perfil b");
        assert_ne!(a.dir, b.dir);
        let n = a.numero;
        drop(a);
        let c = Perfil::reservar().expect("perfil c");
        assert_eq!(c.numero, n, "o número livre volta a ser usado");
    }

    #[test]
    fn keys_are_long_and_different() {
        let (a, b) = (chave_aleatoria(), chave_aleatoria());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}

//! Supervisor da API: segue `Settings::api` (liga, desliga, troca de porta ou
//! de senha sem reiniciar o programa), aceita as conexões e guarda o estado
//! compartilhado entre elas. Nada aqui roda na thread da interface.

use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::{Mutex, RwLock};
use sintonia_core::api::ApiSettings;
use sintonia_engine::Engine;

use crate::estado::Estado;

/// Conexões HTTP/WebSocket ao mesmo tempo.
pub const LIMITE_HTTP: usize = 32;
/// Conexões TCP (formato do vMix) ao mesmo tempo.
pub const LIMITE_TCP: usize = 16;
/// De quanto em quanto tempo o supervisor confere as configurações.
const INTERVALO: Duration = Duration::from_millis(250);
/// Espera entre tentativas de abrir uma porta ocupada.
const NOVA_TENTATIVA: Duration = Duration::from_secs(3);
/// Idade máxima da foto do estado compartilhada entre as conexões.
const VALIDADE_ESTADO: Duration = Duration::from_millis(50);

/// Situação da API, para a tela de Configurações.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiStatus {
    Desligada,
    NoAr {
        porta: u16,
        /// Porta do TCP do vMix, se estiver ligado e no ar.
        tcp: Option<u16>,
        /// Conexões abertas agora (HTTP, WebSocket e TCP).
        conexoes: usize,
        /// Endereços deste computador na rede (para os outros acessarem).
        enderecos: Vec<IpAddr>,
        /// Algo que não impediu a API de subir (ex.: porta do TCP ocupada).
        aviso: Option<String>,
    },
    Erro(String),
}

/// O que as conexões compartilham.
pub(crate) struct Contexto {
    pub(crate) engine: Arc<Engine>,
    parar: AtomicBool,
    /// Muda a cada reconfiguração: ouvintes e conexões antigas encerram.
    geracao: AtomicU64,
    senha: RwLock<String>,
    estado: Mutex<Option<(Instant, Arc<Estado>)>>,
    http: AtomicUsize,
    tcp: AtomicUsize,
}

impl Contexto {
    /// A conexão aberta na geração `g` ainda vale?
    pub(crate) fn ativo(&self, g: u64) -> bool {
        !self.parar.load(Ordering::Acquire) && self.geracao.load(Ordering::Acquire) == g
    }

    pub(crate) fn pede_senha(&self) -> bool {
        !self.senha.read().is_empty()
    }

    /// Confere a senha em tempo constante.
    pub(crate) fn senha_confere(&self, tentativa: &str) -> bool {
        let senha = self.senha.read();
        let (a, b) = (senha.as_bytes(), tentativa.as_bytes());
        let mut diferenca = a.len() ^ b.len();
        for i in 0..a.len().max(b.len()) {
            let x = a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
            diferenca |= usize::from(x);
        }
        diferenca == 0
    }

    /// Foto recente do estado (a mesma para todas as conexões).
    pub(crate) fn estado(&self) -> Arc<Estado> {
        let mut cache = self.estado.lock();
        if let Some((quando, estado)) = cache.as_ref()
            && quando.elapsed() < VALIDADE_ESTADO
        {
            return Arc::clone(estado);
        }
        let estado = Arc::new(Estado::ler(&self.engine));
        *cache = Some((Instant::now(), Arc::clone(&estado)));
        estado
    }

    /// Depois de um comando: a próxima foto já mostra o efeito dele.
    pub(crate) fn invalidar_estado(&self) {
        *self.estado.lock() = None;
    }
}

/// Vaga de conexão; devolve ao sair.
struct Vaga {
    ctx: Arc<Contexto>,
    tcp: bool,
}

impl Vaga {
    fn reservar(ctx: &Arc<Contexto>, tcp: bool) -> Option<Self> {
        let (contador, limite) = if tcp {
            (&ctx.tcp, LIMITE_TCP)
        } else {
            (&ctx.http, LIMITE_HTTP)
        };
        contador
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < limite).then_some(n + 1)
            })
            .ok()
            .map(|_| Self {
                ctx: Arc::clone(ctx),
                tcp,
            })
    }
}

impl Drop for Vaga {
    fn drop(&mut self) {
        let contador = if self.tcp {
            &self.ctx.tcp
        } else {
            &self.ctx.http
        };
        contador.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Servidor da API. Vive o programa inteiro; segue as configurações sozinho.
pub struct ApiServer {
    ctx: Arc<Contexto>,
    status: Arc<Mutex<ApiStatus>>,
    supervisor: Mutex<Option<JoinHandle<()>>>,
}

impl std::fmt::Debug for ApiServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiServer")
            .field("status", &*self.status.lock())
            .finish_non_exhaustive()
    }
}

impl ApiServer {
    /// Começa a seguir `Settings::api` (desligada, só espera ser ligada).
    pub fn start(engine: Arc<Engine>) -> Self {
        let ctx = Arc::new(Contexto {
            engine,
            parar: AtomicBool::new(false),
            geracao: AtomicU64::new(0),
            senha: RwLock::new(String::new()),
            estado: Mutex::new(None),
            http: AtomicUsize::new(0),
            tcp: AtomicUsize::new(0),
        });
        let status = Arc::new(Mutex::new(ApiStatus::Desligada));
        let supervisor = {
            let (ctx, status) = (Arc::clone(&ctx), Arc::clone(&status));
            thread::Builder::new()
                .name("api".into())
                .spawn(move || supervisionar(&ctx, &status))
                .map_err(|e| tracing::error!("a API não pôde iniciar: {e}"))
                .ok()
        };
        Self {
            ctx,
            status,
            supervisor: Mutex::new(supervisor),
        }
    }

    /// Situação agora (rápido: pode chamar a cada quadro da interface).
    pub fn status(&self) -> ApiStatus {
        let mut s = self.status.lock().clone();
        if let ApiStatus::NoAr { conexoes, .. } = &mut s {
            *conexoes =
                self.ctx.http.load(Ordering::Acquire) + self.ctx.tcp.load(Ordering::Acquire);
        }
        s
    }

    /// Fecha tudo (ao sair do programa).
    pub fn shutdown(&self) {
        self.ctx.parar.store(true, Ordering::Release);
        if let Some(h) = self.supervisor.lock().take() {
            let _ = h.join();
        }
    }
}

impl Drop for ApiServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Clone, Copy)]
enum Tipo {
    Http,
    VmixTcp,
}

fn abrir(porta: u16) -> Result<TcpListener, String> {
    let l = TcpListener::bind((Ipv4Addr::UNSPECIFIED, porta)).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AddrInUse {
            format!("a porta {porta} já está em uso por outro programa")
        } else {
            format!("não foi possível abrir a porta {porta}: {e}")
        }
    })?;
    l.set_nonblocking(true)
        .map_err(|e| format!("porta {porta}: {e}"))?;
    Ok(l)
}

fn supervisionar(ctx: &Arc<Contexto>, status: &Mutex<ApiStatus>) {
    let mut aplicada: Option<ApiSettings> = None;
    let mut ouvintes: Vec<JoinHandle<()>> = Vec::new();
    let mut tentar_em: Option<Instant> = None;
    while !ctx.parar.load(Ordering::Acquire) {
        let cfg = ctx.engine.settings().api;
        let mudou = aplicada.as_ref() != Some(&cfg);
        if mudou || tentar_em.is_some_and(|t| Instant::now() >= t) {
            ctx.geracao.fetch_add(1, Ordering::AcqRel);
            for h in ouvintes.drain(..) {
                let _ = h.join();
            }
            cfg.password.clone_into(&mut ctx.senha.write());
            tentar_em = None;
            let novo = if cfg.enabled {
                subir(ctx, &cfg, &mut ouvintes)
            } else {
                ApiStatus::Desligada
            };
            if mudou {
                match &novo {
                    ApiStatus::Desligada => tracing::info!("API desligada"),
                    ApiStatus::NoAr { porta, tcp, .. } => tracing::info!(
                        porta,
                        tcp = ?tcp,
                        com_senha = cfg.has_password(),
                        "API no ar"
                    ),
                    ApiStatus::Erro(e) => tracing::warn!("a API não subiu: {e}"),
                }
            }
            if matches!(novo, ApiStatus::Erro(_)) {
                tentar_em = Some(Instant::now() + NOVA_TENTATIVA);
            }
            *status.lock() = novo;
            aplicada = Some(cfg);
        }
        thread::sleep(INTERVALO);
    }
    ctx.geracao.fetch_add(1, Ordering::AcqRel);
    for h in ouvintes {
        let _ = h.join();
    }
    *status.lock() = ApiStatus::Desligada;
}

fn subir(ctx: &Arc<Contexto>, cfg: &ApiSettings, ouvintes: &mut Vec<JoinHandle<()>>) -> ApiStatus {
    let http = match abrir(cfg.port) {
        Ok(l) => l,
        Err(e) => return ApiStatus::Erro(e),
    };
    let g = ctx.geracao.load(Ordering::Acquire);
    let mut aviso = None;
    let mut tcp = None;
    if cfg.vmix_tcp {
        if cfg.tcp_port == cfg.port {
            aviso = Some("o TCP do vMix precisa de uma porta diferente da API".to_owned());
        } else {
            match abrir(cfg.tcp_port) {
                Ok(l) => {
                    if let Some(h) = ouvir(ctx, l, g, Tipo::VmixTcp) {
                        ouvintes.push(h);
                        tcp = Some(cfg.tcp_port);
                    }
                }
                Err(e) => aviso = Some(format!("TCP do vMix: {e}")),
            }
        }
    }
    match ouvir(ctx, http, g, Tipo::Http) {
        Some(h) => ouvintes.push(h),
        None => return ApiStatus::Erro("não foi possível criar a thread da API".into()),
    }
    ApiStatus::NoAr {
        porta: cfg.port,
        tcp,
        conexoes: 0,
        enderecos: enderecos_locais(),
        aviso,
    }
}

fn ouvir(ctx: &Arc<Contexto>, listener: TcpListener, g: u64, tipo: Tipo) -> Option<JoinHandle<()>> {
    let ctx = Arc::clone(ctx);
    let nome = match tipo {
        Tipo::Http => "api-http",
        Tipo::VmixTcp => "api-vmix-tcp",
    };
    thread::Builder::new()
        .name(nome.into())
        .spawn(move || aceitar(&ctx, &listener, g, tipo))
        .ok()
}

fn aceitar(ctx: &Arc<Contexto>, listener: &TcpListener, g: u64, tipo: Tipo) {
    while ctx.ativo(g) {
        match listener.accept() {
            Ok((stream, _)) => conexao(ctx, stream, g, tipo),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(30));
            }
            Err(e) => {
                tracing::debug!("API: falha ao aceitar conexão: {e}");
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn conexao(ctx: &Arc<Contexto>, mut stream: TcpStream, g: u64, tipo: Tipo) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let Some(vaga) = Vaga::reservar(ctx, matches!(tipo, Tipo::VmixTcp)) else {
        if matches!(tipo, Tipo::Http) {
            let _ = stream.write_all(
                b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
        return;
    };
    let ctx = Arc::clone(ctx);
    let criada = thread::Builder::new()
        .name("api-conexao".into())
        .spawn(move || {
            let _vaga = vaga;
            match tipo {
                Tipo::Http => crate::http::atender(&ctx, stream, g),
                Tipo::VmixTcp => crate::vmix::tcp::atender(&ctx, stream, g),
            }
        });
    if let Err(e) = criada {
        tracing::warn!("API: sem thread para a conexão: {e}");
    }
}

/// Endereços deste computador na rede local (o da rota padrão). Não envia
/// nada: só pergunta ao sistema qual interface usaria.
fn enderecos_locais() -> Vec<IpAddr> {
    let principal = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|s| {
            s.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
            s.local_addr()
        })
        .map(|a| a.ip())
        .ok()
        .filter(|ip| !ip.is_unspecified() && !ip.is_loopback());
    principal.into_iter().collect()
}

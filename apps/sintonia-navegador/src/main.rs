//! # sintonia-navegador
//!
//! Auxiliar da entrada **Navegador** do Sintonia Stream: roda o Chromium (CEF)
//! fora da tela, num processo à parte. Se a página travar ou o Chromium cair,
//! o switcher continua no ar e o Sintonia reabre o auxiliar.
//!
//! Conversa com o Sintonia por TCP em 127.0.0.1, no formato de
//! `sintonia_core::navegador`: manda os quadros (BGRA), o som (48 kHz estéreo)
//! e os eventos (endereço, título, carregando, erro); recebe comandos JSON
//! (navegar, mouse, teclado, tamanho, sair).
//!
//! ```text
//! sintonia-navegador --porta P --chave K --perfil PASTA --url U
//!                    --largura L --altura A --fps F [--transparente] [--gpu]
//! ```
//!
//! Os processos filhos do Chromium (páginas, GPU, rede) são este mesmo
//! executável chamado com `--type=…`: `execute_process` cuida deles.
//!
//! Único lugar do projeto com `unsafe` (ver `docs/adr/0005-entrada-navegador.md`):
//! os ponteiros que o CEF entrega em `on_paint` e `on_audio_stream_packet`, e o
//! que os macros `wrap_*!` do cef-rs geram.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::os::raw::c_int;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::thread;

use cef::args::Args;
use cef::*;
use sintonia_core::navegador::{
    self as nav, AcaoMouse, AcaoTecla, Botao, Comando, Evento, MAIOR_LADO, Mouse, Tecla,
};

/// Mensagens de áudio/eventos esperando o Sintonia ler (~5 s de som).
const FILA_MAXIMA: usize = 500;
/// Maior linha de comando aceita.
const MAIOR_LINHA: u64 = 1 << 20;
/// Tecla Enter (código virtual do Windows).
const VK_ENTER: i32 = 0x0D;

// ---------------------------------------------------------------- opções

struct Opcoes {
    url: String,
    largura: i32,
    altura: i32,
    fps: i32,
    transparente: bool,
    /// Desenha com a GPU (mais leve com vídeo em 1080p; sem ela, desenha no
    /// processador, que funciona em qualquer máquina).
    gpu: bool,
    porta: u16,
    chave: String,
    perfil: PathBuf,
}

impl Opcoes {
    /// Lê a linha de comando (o que não é nosso é do Chromium e fica de fora).
    fn ler() -> Result<Self, String> {
        let mut o = Self {
            url: "about:blank".to_owned(),
            largura: 1920,
            altura: 1080,
            fps: 30,
            transparente: false,
            gpu: false,
            porta: 0,
            chave: String::new(),
            perfil: PathBuf::new(),
        };
        let mut it = std::env::args().skip(1);
        while let Some(a) = it.next() {
            let mut valor = || it.next().ok_or_else(|| format!("falta o valor de {a}"));
            match a.as_str() {
                "--url" => o.url = valor()?,
                "--largura" => o.largura = numero(&valor()?)?,
                "--altura" => o.altura = numero(&valor()?)?,
                "--fps" => o.fps = numero(&valor()?)?,
                "--porta" => o.porta = numero(&valor()?)?,
                "--chave" => o.chave = valor()?,
                "--perfil" => o.perfil = PathBuf::from(valor()?),
                "--transparente" => o.transparente = true,
                "--gpu" => o.gpu = true,
                _ => {}
            }
        }
        let lado = 16..=MAIOR_LADO as i32;
        if o.porta == 0 || o.chave.is_empty() || o.perfil.as_os_str().is_empty() {
            return Err("use: --porta P --chave K --perfil PASTA (quem chama é o Sintonia)".into());
        }
        if !lado.contains(&o.largura) || !lado.contains(&o.altura) {
            return Err(format!(
                "tamanho fora do limite: {}×{}",
                o.largura, o.altura
            ));
        }
        o.fps = o.fps.clamp(1, 60);
        Ok(o)
    }
}

fn numero<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    s.trim()
        .parse()
        .map_err(|_| format!("número inválido: {s}"))
}

// ---------------------------------------------------------------- saída

/// O que espera para ir ao Sintonia. Quadros não fazem fila: se o Sintonia
/// atrasar, fica só o mais novo.
#[derive(Default)]
struct Fila {
    quadro: Option<(u32, u32, Vec<u8>)>,
    mensagens: VecDeque<Vec<u8>>,
    fechada: bool,
}

#[derive(Default)]
struct Saida {
    fila: Mutex<Fila>,
    sinal: Condvar,
}

fn travar<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Saida {
    fn quadro(&self, largura: u32, altura: u32, bgra: Vec<u8>) {
        let mut f = travar(&self.fila);
        if !f.fechada {
            f.quadro = Some((largura, altura, bgra));
            self.sinal.notify_one();
        }
    }

    fn mensagem(&self, bytes: Vec<u8>) {
        let mut f = travar(&self.fila);
        if f.fechada {
            return;
        }
        if f.mensagens.len() >= FILA_MAXIMA {
            f.mensagens.pop_front();
        }
        f.mensagens.push_back(bytes);
        self.sinal.notify_one();
    }

    fn evento(&self, e: &Evento) {
        let mut v = Vec::new();
        if nav::escrever_evento(&mut v, e).is_ok() {
            self.mensagem(v);
        }
    }

    fn fechar(&self) {
        travar(&self.fila).fechada = true;
        self.sinal.notify_all();
    }

    /// Thread que escreve no socket até a conexão cair ou o auxiliar fechar.
    fn escrever(&self, sock: TcpStream) {
        let mut w = BufWriter::with_capacity(1 << 20, sock);
        loop {
            let (mensagens, quadro) = {
                let mut f = travar(&self.fila);
                while !f.fechada && f.quadro.is_none() && f.mensagens.is_empty() {
                    f = self
                        .sinal
                        .wait(f)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
                if f.fechada {
                    return;
                }
                (std::mem::take(&mut f.mensagens), f.quadro.take())
            };
            let mut ok = mensagens.iter().all(|m| w.write_all(m).is_ok());
            if let Some((l, a, bgra)) = quadro {
                ok = ok && nav::escrever_video(&mut w, l, a, &bgra).is_ok();
            }
            if !ok || w.flush().is_err() {
                eprintln!("sintonia-navegador: o Sintonia fechou a conexão");
                pedir(Comando::Sair);
                return;
            }
        }
    }
}

// ---------------------------------------------------------------- estado

/// O que é pintado: a página e, por cima, o menu suspenso aberto (`<select>`).
#[derive(Default)]
struct Pintura {
    vista: Vec<u8>,
    largura: i32,
    altura: i32,
    popup: Vec<u8>,
    popup_rect: Rect,
    popup_visivel: bool,
}

struct Contexto {
    op: Opcoes,
    saida: Saida,
    tamanho: Mutex<(i32, i32)>,
    canais: Mutex<usize>,
    pintura: Mutex<Pintura>,
}

static CONTEXTO: OnceLock<Contexto> = OnceLock::new();

thread_local! {
    /// A página (só existe na thread de interface do CEF).
    static NAVEGADOR: RefCell<Option<Browser>> = const { RefCell::new(None) };
}

fn navegador() -> Option<Browser> {
    NAVEGADOR.with_borrow(Clone::clone)
}

fn evento(e: &Evento) {
    if let Some(c) = CONTEXTO.get() {
        c.saida.evento(e);
    }
}

fn texto(s: Option<&CefString>) -> String {
    s.map(ToString::to_string).unwrap_or_default()
}

/// Junta a página e o menu suspenso e manda o quadro.
fn mandar_quadro(c: &Contexto, p: &Pintura) {
    if p.vista.is_empty() || p.largura <= 0 || p.altura <= 0 {
        return;
    }
    let mut quadro = p.vista.clone();
    let r = p.popup_rect.clone();
    if p.popup_visivel && p.popup.len() == (r.width.max(0) * r.height.max(0) * 4) as usize {
        for linha in 0..r.height {
            let y = r.y + linha;
            if y < 0 || y >= p.altura {
                continue;
            }
            let x0 = r.x.max(0);
            let x1 = (r.x + r.width).min(p.largura);
            if x1 <= x0 {
                continue;
            }
            let de = ((linha * r.width + (x0 - r.x)) * 4) as usize;
            let para = ((y * p.largura + x0) * 4) as usize;
            let n = ((x1 - x0) * 4) as usize;
            quadro[para..para + n].copy_from_slice(&p.popup[de..de + n]);
        }
    }
    if c.op.transparente {
        nav::despremultiplicar(&mut quadro);
    }
    c.saida.quadro(p.largura as u32, p.altura as u32, quadro);
}

// ---------------------------------------------------------------- comandos

wrap_task! {
    struct TarefaComando {
        comando: Comando,
    }

    impl Task {
        fn execute(&self) {
            executar(&self.comando);
        }
    }
}

/// Executa o comando na thread de interface do CEF.
fn pedir(comando: Comando) {
    let mut tarefa = TarefaComando::new(comando);
    post_task(ThreadId::UI, Some(&mut tarefa));
}

/// Lê os comandos do Sintonia (uma linha JSON cada) até a conexão cair.
fn ler_comandos(sock: TcpStream) {
    let mut r = BufReader::new(sock);
    loop {
        let mut linha = String::new();
        match r.by_ref().take(MAIOR_LINHA).read_line(&mut linha) {
            Ok(0) | Err(_) => break,
            Ok(_) => match serde_json::from_str::<Comando>(linha.trim()) {
                Ok(c) => pedir(c),
                Err(e) => eprintln!("sintonia-navegador: comando inválido: {e}"),
            },
        }
    }
    pedir(Comando::Sair);
}

fn botao(b: Botao) -> MouseButtonType {
    match b {
        Botao::Esquerdo => MouseButtonType::LEFT,
        Botao::Meio => MouseButtonType::MIDDLE,
        Botao::Direito => MouseButtonType::RIGHT,
    }
}

fn tecla(host: &BrowserHost, tipo: KeyEventType, codigo: i32, caractere: u16, mods: u32) {
    let ev = KeyEvent {
        type_: tipo,
        modifiers: mods,
        windows_key_code: codigo,
        character: caractere,
        unmodified_character: caractere,
        ..Default::default()
    };
    host.send_key_event(Some(&ev));
}

fn executar(comando: &Comando) {
    let Some(b) = navegador() else {
        if matches!(comando, Comando::Sair) {
            quit_message_loop();
        }
        return;
    };
    let Some(host) = b.host() else { return };
    match comando {
        Comando::Sair => host.close_browser(1),
        Comando::Navegar { url } => {
            if let Some(f) = b.main_frame() {
                f.load_url(Some(&CefString::from(nav::completar_url(url).as_str())));
            }
        }
        Comando::Voltar => b.go_back(),
        Comando::Avancar => b.go_forward(),
        Comando::Recarregar => b.reload(),
        Comando::Parar => b.stop_load(),
        Comando::Foco { ligado } => host.set_focus(c_int::from(*ligado)),
        Comando::Tamanho { largura, altura } => {
            let lado = 16..=MAIOR_LADO;
            if let Some(c) = CONTEXTO.get()
                && lado.contains(largura)
                && lado.contains(altura)
            {
                *travar(&c.tamanho) = (*largura as i32, *altura as i32);
                host.was_resized();
            }
        }
        Comando::Mouse(m) => mouse(&host, m),
        Comando::Tecla(Tecla { acao, codigo, mods }) => {
            let tipo = match acao {
                AcaoTecla::Apertar => KeyEventType::RAWKEYDOWN,
                AcaoTecla::Soltar => KeyEventType::KEYUP,
            };
            tecla(&host, tipo, *codigo, 0, *mods);
            // Formulários enviam com o caractere do Enter, não só com a tecla.
            if *acao == AcaoTecla::Apertar && *codigo == VK_ENTER {
                tecla(&host, KeyEventType::CHAR, VK_ENTER, 13, *mods);
            }
        }
        Comando::Texto { texto } => {
            for u in texto.encode_utf16() {
                tecla(&host, KeyEventType::CHAR, i32::from(u), u, 0);
            }
        }
    }
}

fn mouse(host: &BrowserHost, m: &Mouse) {
    let ev = MouseEvent {
        x: m.x,
        y: m.y,
        modifiers: m.mods,
    };
    match m.acao {
        AcaoMouse::Mover => host.send_mouse_move_event(Some(&ev), 0),
        AcaoMouse::Saiu => host.send_mouse_move_event(Some(&ev), 1),
        AcaoMouse::Apertar | AcaoMouse::Soltar => host.send_mouse_click_event(
            Some(&ev),
            botao(m.botao),
            c_int::from(m.acao == AcaoMouse::Soltar),
            m.cliques.max(1),
        ),
        AcaoMouse::Rolar => host.send_mouse_wheel_event(Some(&ev), m.dx, m.dy),
    }
}

// ---------------------------------------------------------------- CEF

wrap_render_handler! {
    struct Pintor;

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let (Some(r), Some(c)) = (rect, CONTEXTO.get()) {
                let (l, a) = *travar(&c.tamanho);
                *r = Rect { x: 0, y: 0, width: l, height: a };
            }
        }

        fn screen_info(
            &self,
            _browser: Option<&mut Browser>,
            screen_info: Option<&mut ScreenInfo>,
        ) -> c_int {
            match screen_info {
                Some(s) => {
                    s.device_scale_factor = 1.0;
                    1
                }
                None => 0,
            }
        }

        fn on_popup_show(&self, _browser: Option<&mut Browser>, show: c_int) {
            if let Some(c) = CONTEXTO.get() {
                let mut p = travar(&c.pintura);
                p.popup_visivel = show != 0;
                if show == 0 {
                    p.popup.clear();
                    mandar_quadro(c, &p);
                }
            }
        }

        fn on_popup_size(&self, _browser: Option<&mut Browser>, rect: Option<&Rect>) {
            if let (Some(r), Some(c)) = (rect, CONTEXTO.get()) {
                travar(&c.pintura).popup_rect = r.clone();
            }
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: c_int,
            height: c_int,
        ) {
            let Some(c) = CONTEXTO.get() else { return };
            if buffer.is_null() || width <= 0 || height <= 0 {
                return;
            }
            let bytes = width as usize * height as usize * 4;
            // SAFETY: o CEF entrega em `buffer` o quadro inteiro em BGRA
            // (largura × altura × 4 bytes), válido durante esta chamada.
            let px = unsafe { std::slice::from_raw_parts(buffer, bytes) };
            let mut p = travar(&c.pintura);
            if type_ == PaintElementType::POPUP {
                p.popup.clear();
                p.popup.extend_from_slice(px);
            } else {
                p.vista.clear();
                p.vista.extend_from_slice(px);
                p.largura = width;
                p.altura = height;
            }
            mandar_quadro(c, &p);
        }
    }
}

wrap_audio_handler! {
    struct Ouvido;

    impl AudioHandler {
        fn audio_parameters(
            &self,
            _browser: Option<&mut Browser>,
            params: Option<&mut AudioParameters>,
        ) -> c_int {
            if let Some(p) = params {
                p.sample_rate = nav::TAXA_AUDIO as c_int;
                p.channel_layout = ChannelLayout::LAYOUT_STEREO;
                p.frames_per_buffer = 480;
            }
            // 1 = o som vem para cá e não toca nas caixas do computador.
            1
        }

        fn on_audio_stream_started(
            &self,
            _browser: Option<&mut Browser>,
            _params: Option<&AudioParameters>,
            channels: c_int,
        ) {
            if let Some(c) = CONTEXTO.get() {
                *travar(&c.canais) = usize::try_from(channels).unwrap_or(1).max(1);
            }
        }

        fn on_audio_stream_packet(
            &self,
            _browser: Option<&mut Browser>,
            data: *mut *const f32,
            frames: c_int,
            _pts: i64,
        ) {
            let Some(c) = CONTEXTO.get() else { return };
            let canais = *travar(&c.canais);
            let Ok(n) = usize::try_from(frames) else { return };
            if data.is_null() || n == 0 {
                return;
            }
            // SAFETY: o CEF entrega `canais` ponteiros (um por canal, o número
            // de `on_audio_stream_started`), válidos durante esta chamada.
            let ponteiros = unsafe { std::slice::from_raw_parts(data, canais) };
            let canal = |i: usize| -> &[f32] {
                match ponteiros.get(i) {
                    // SAFETY: cada canal tem `frames` amostras.
                    Some(p) if !p.is_null() => unsafe { std::slice::from_raw_parts(*p, n) },
                    _ => &[],
                }
            };
            let esquerdo = canal(0);
            let direito = if canais > 1 { canal(1) } else { esquerdo };
            if esquerdo.len() != n || direito.len() != n {
                return;
            }
            let mut amostras = Vec::with_capacity(n * 2);
            for (l, r) in esquerdo.iter().zip(direito) {
                amostras.push(*l);
                amostras.push(*r);
            }
            let mut v = Vec::with_capacity(12 + amostras.len() * 4);
            if nav::escrever_audio(&mut v, &amostras).is_ok() {
                c.saida.mensagem(v);
            }
        }

        fn on_audio_stream_error(&self, _browser: Option<&mut Browser>, message: Option<&CefString>) {
            eprintln!("sintonia-navegador: erro no som: {}", texto(message));
        }
    }
}

wrap_life_span_handler! {
    struct Vida;

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            _user_gesture: c_int,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut c_int>,
        ) -> c_int {
            // Não há outra janela para mostrar: a nova página abre no lugar.
            if let (Some(b), Some(url)) = (browser, target_url)
                && let Some(f) = b.main_frame()
            {
                f.load_url(Some(url));
            }
            1
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(b) = browser {
                NAVEGADOR.with_borrow_mut(|n| *n = Some(b.clone()));
                if let Some(h) = b.host() {
                    h.set_focus(1);
                }
            }
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            NAVEGADOR.with_borrow_mut(|n| *n = None);
            quit_message_loop();
        }
    }
}

wrap_display_handler! {
    struct Tela;

    impl DisplayHandler {
        fn on_address_change(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if frame.is_some_and(|f| f.is_main() != 0) {
                evento(&Evento::Endereco { url: texto(url) });
            }
        }

        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            evento(&Evento::Titulo { titulo: texto(title) });
        }
    }
}

wrap_load_handler! {
    struct Carga;

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: c_int,
            can_go_back: c_int,
            can_go_forward: c_int,
        ) {
            evento(&Evento::Carregando {
                carregando: is_loading != 0,
                pode_voltar: can_go_back != 0,
                pode_avancar: can_go_forward != 0,
            });
        }

        fn on_load_error(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            error_code: Errorcode,
            error_text: Option<&CefString>,
            failed_url: Option<&CefString>,
        ) {
            // ABORTED = a pessoa navegou para outra página antes de terminar.
            if frame.is_some_and(|f| f.is_main() != 0) && error_code != Errorcode::ABORTED {
                evento(&Evento::Erro {
                    mensagem: format!("{} ({})", texto(error_text), texto(failed_url)),
                });
            }
        }
    }
}

wrap_jsdialog_handler! {
    struct Dialogos;

    impl JsdialogHandler {
        fn on_jsdialog(
            &self,
            _browser: Option<&mut Browser>,
            _origin_url: Option<&CefString>,
            _dialog_type: JsdialogType,
            _message_text: Option<&CefString>,
            _default_prompt_text: Option<&CefString>,
            _callback: Option<&mut JsdialogCallback>,
            suppress_message: Option<&mut c_int>,
        ) -> c_int {
            // alert/confirm/prompt não têm onde aparecer fora da tela: ignora
            // (a página segue como se a pessoa tivesse fechado o aviso).
            if let Some(s) = suppress_message {
                *s = 1;
            }
            0
        }

        fn on_before_unload_dialog(
            &self,
            _browser: Option<&mut Browser>,
            _message_text: Option<&CefString>,
            _is_reload: c_int,
            callback: Option<&mut JsdialogCallback>,
        ) -> c_int {
            // "Sair desta página?": sempre sai.
            if let Some(cb) = callback {
                cb.cont(1, None);
            }
            1
        }
    }
}

wrap_client! {
    struct Cliente {
        pintor: RenderHandler,
        ouvido: AudioHandler,
        vida: LifeSpanHandler,
        tela: DisplayHandler,
        carga: LoadHandler,
        dialogos: JsdialogHandler,
    }

    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.pintor.clone())
        }

        fn audio_handler(&self) -> Option<AudioHandler> {
            Some(self.ouvido.clone())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.vida.clone())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(self.tela.clone())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(self.carga.clone())
        }

        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(self.dialogos.clone())
        }
    }
}

fn cor_de_fundo(transparente: bool) -> u32 {
    if transparente { 0 } else { 0xFFFF_FFFF }
}

/// Abre a página (o CEF já está pronto).
fn criar_navegador() {
    let Some(c) = CONTEXTO.get() else { return };
    let janela = WindowInfo {
        windowless_rendering_enabled: 1,
        ..Default::default()
    };
    let ajustes = BrowserSettings {
        windowless_frame_rate: c.op.fps,
        background_color: cor_de_fundo(c.op.transparente),
        ..Default::default()
    };
    let mut cliente = Cliente::new(
        Pintor::new(),
        Ouvido::new(),
        Vida::new(),
        Tela::new(),
        Carga::new(),
        Dialogos::new(),
    );
    let url = nav::completar_url(&c.op.url);
    let ok = browser_host_create_browser(
        Some(&janela),
        Some(&mut cliente),
        Some(&CefString::from(url.as_str())),
        Some(&ajustes),
        None,
        None,
    );
    if ok != 1 {
        evento(&Evento::Erro {
            mensagem: "o Chromium não abriu a página".into(),
        });
        quit_message_loop();
    }
}

wrap_browser_process_handler! {
    struct Processo;

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            criar_navegador();
        }
    }
}

wrap_app! {
    struct Aplicativo;

    impl App {
        fn on_before_command_line_processing(
            &self,
            process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            // Só o processo principal (o dos filhos vem com o tipo preenchido).
            let Some(cl) = command_line else { return };
            if !texto(process_type).is_empty() {
                return;
            }
            let com_valor = [
                // Vídeo e som tocam sem a pessoa clicar antes.
                ("autoplay-policy", "no-user-gesture-required"),
                #[cfg(target_os = "linux")]
                ("password-store", "basic"),
                // Fora da tela não precisa de X11/Wayland: funciona até sem
                // monitor (servidor, CI) e não briga com a janela do Sintonia.
                #[cfg(target_os = "linux")]
                ("ozone-platform", "headless"),
            ];
            for (nome, valor) in com_valor {
                cl.append_switch_with_value(
                    Some(&CefString::from(nome)),
                    Some(&CefString::from(valor)),
                );
            }
            for nome in [
                // Fora da tela o Chromium acha que a aba está escondida e
                // desacelera vídeo e animações: aqui ela está sempre no ar.
                "disable-background-timer-throttling",
                "disable-renderer-backgrounding",
                "disable-backgrounding-occluded-windows",
                "noerrdialogs",
                "hide-crash-restore-bubble",
                "use-mock-keychain",
            ] {
                cl.append_switch(Some(&CefString::from(nome)));
            }
            // No Linux (sem X11) a GPU não sobe: sempre no processador.
            let gpu = cfg!(not(target_os = "linux")) && CONTEXTO.get().is_some_and(|c| c.op.gpu);
            if !gpu {
                for nome in ["disable-gpu", "disable-gpu-compositing"] {
                    cl.append_switch(Some(&CefString::from(nome)));
                }
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(Processo::new())
        }
    }
}

// ---------------------------------------------------------------- início

fn main() -> ExitCode {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let args = Args::new();
    let mut app = Aplicativo::new();

    // Processos filhos do Chromium (páginas, GPU, rede) terminam aqui.
    let codigo = execute_process(
        Some(args.as_main_args()),
        Some(&mut app),
        std::ptr::null_mut(),
    );
    if codigo >= 0 {
        return ExitCode::from(u8::try_from(codigo).unwrap_or(1));
    }

    let op = match Opcoes::ler() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("sintonia-navegador: {e}");
            return ExitCode::from(2);
        }
    };
    let sock = match TcpStream::connect((Ipv4Addr::LOCALHOST, op.porta)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("sintonia-navegador: não conectou ao Sintonia: {e}");
            return ExitCode::from(3);
        }
    };
    let _ = sock.set_nodelay(true);
    let Ok(leitura) = sock.try_clone() else {
        return ExitCode::from(3);
    };
    let tamanho = (op.largura, op.altura);
    let contexto = Contexto {
        op,
        saida: Saida::default(),
        tamanho: Mutex::new(tamanho),
        canais: Mutex::new(2),
        pintura: Mutex::new(Pintura::default()),
    };
    if CONTEXTO.set(contexto).is_err() {
        return ExitCode::from(1);
    }
    let Some(c) = CONTEXTO.get() else {
        return ExitCode::from(1);
    };
    c.saida.evento(&Evento::Ola {
        chave: c.op.chave.clone(),
    });
    let escritor = thread::Builder::new()
        .name("saida".into())
        .spawn(move || c.saida.escrever(sock));
    let leitor = thread::Builder::new()
        .name("comandos".into())
        .spawn(move || ler_comandos(leitura));
    if escritor.is_err() || leitor.is_err() {
        return ExitCode::from(1);
    }

    let perfil = c.op.perfil.to_string_lossy().into_owned();
    let log =
        c.op.perfil
            .join("chromium.log")
            .to_string_lossy()
            .into_owned();
    let settings = Settings {
        no_sandbox: 1,
        windowless_rendering_enabled: 1,
        root_cache_path: CefString::from(perfil.as_str()),
        cache_path: CefString::from(perfil.as_str()),
        persist_session_cookies: 1,
        log_file: CefString::from(log.as_str()),
        log_severity: LogSeverity::WARNING,
        background_color: cor_de_fundo(c.op.transparente),
        locale: CefString::from("pt-BR"),
        accept_language_list: CefString::from("pt-BR,pt,en-US,en"),
        ..Default::default()
    };
    if initialize(
        Some(args.as_main_args()),
        Some(&settings),
        Some(&mut app),
        std::ptr::null_mut(),
    ) != 1
    {
        eprintln!("sintonia-navegador: o Chromium não iniciou (veja {log})");
        c.saida.fechar();
        return ExitCode::from(4);
    }
    run_message_loop();
    c.saida.fechar();
    shutdown();
    ExitCode::SUCCESS
}

//! Placa de vídeo (ADR 0006): listar as placas, testar a escolhida e pôr o
//! mixer nela (fase 3), sempre numa thread própria — a interface e o mixer só
//! leem o estado.
//!
//! O mixer vai para a placa de Configurações → Placa de vídeo ao abrir o
//! programa e quando a escolha muda. Se ela não abre (ou cai no meio), o mixer
//! fica no processador, sem parar o ar.
//!
//! Fase 2: a janela abre a placa dela antes de aparecer
//! ([`Engine::open_screen_gpu`]) e o mixer passa a usar essa mesma placa;
//! aí a janela mostra o Preview e o Output direto dela ([`Engine::gpu_screen`]).

use std::sync::Arc;
use std::time::Duration;

use sintonia_mixer::Compositor;

use parking_lot::Mutex;
use sintonia_core::VideoFrame;
use sintonia_core::gpu::{GpuMode, GpuSettings};
use sintonia_gpu::{GpuAdapter, GpuContext, GpuScreen, ScreenDevice, SelfTestReport};

use super::{Engine, Inner};

/// Quadros medidos no teste da placa (fora o primeiro).
const TEST_FRAMES: u32 = 30;

/// Placa de vídeo, para a página Configurações → Placa de vídeo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GpuStatus {
    /// Listando as placas agora.
    pub scanning: bool,
    /// Placas encontradas, da mais forte para a mais fraca. `None` = ainda
    /// não listou.
    pub adapters: Option<Vec<GpuAdapter>>,
    /// Testando agora.
    pub testing: bool,
    /// Último teste: o relatório, ou o motivo de não ter testado.
    pub last_test: Option<Result<SelfTestReport, String>>,
    /// Abrindo a placa para o mixer agora.
    pub mixer_opening: bool,
    /// O mixer está desenhando na placa.
    pub mixer_on_gpu: bool,
    /// Quem desenha o mixer: "Processador" ou o nome da placa.
    pub mixer_label: String,
    /// Por que o mixer não está na placa escolhida (não abriu, ou caiu e
    /// voltou para o processador).
    pub mixer_error: Option<String>,
    /// Câmeras e vídeos (não imagem nem título) abertos agora.
    pub video_inputs: usize,
    /// Destes, os que chegam crus — no YUV de origem e/ou com os ajustes de
    /// imagem por aplicar: a placa converte, encaixa e ajusta.
    pub inputs_on_gpu: usize,
    /// Destes, os entrelaçados (1080i): a placa também desentrelaça.
    pub interlaced_on_gpu: usize,
    /// A saída vertical 9:16 sai desenhada da placa (`None` = vertical
    /// desligada; `false` = desenhada no processador).
    pub vertical_on_gpu: Option<bool>,
    /// A placa em que a janela desenha (`None` = a janela não abriu placa:
    /// OpenGL). Só muda ao reabrir o programa.
    pub interface_adapter: Option<String>,
    /// A janela mostra o Preview e o Output direto da placa do mixer.
    pub screen_shared: bool,
    /// Pedido de placa para o mixer mais recente (um pedido velho que termina
    /// depois de um novo é ignorado).
    mixer_request: u64,
}

pub(super) type GpuState = Arc<Mutex<GpuStatus>>;

/// A placa da janela e as imagens da tela do mixer, quando estão nela.
#[derive(Default)]
pub(super) struct ScreenLink {
    /// Aberta para a janela antes de ela aparecer (fica até fechar o programa).
    ctx: Option<GpuContext>,
    /// O Preview e o Output do mixer, se ele está nessa mesma placa.
    screen: Option<Arc<GpuScreen>>,
}

impl Engine {
    /// Estado da placa de vídeo (rápido: só copia).
    pub fn gpu_status(&self) -> GpuStatus {
        let mut status = self.inner.gpu.lock().clone();
        status.screen_shared = self.gpu_screen().is_some();
        let mixer = self.inner.mixer.compositor();
        status.mixer_on_gpu = mixer.on_gpu;
        status.mixer_label = mixer.label;
        status.vertical_on_gpu = self.vertical_on_gpu();
        // A placa caiu durante o ar: o mixer conta por quê.
        if mixer.failure.is_some() && !status.mixer_opening {
            status.mixer_error = mixer.failure;
        }
        // Olhar o quadro com `peek` não pede RGBA à entrada.
        for entry in self.inner.inputs.read().iter() {
            if entry.input.moving_video() {
                status.video_inputs += 1;
                let source = entry.input.source_handle();
                if source.delivers_raw() {
                    status.inputs_on_gpu += 1;
                    if source.delivers_fields() {
                        status.interlaced_on_gpu += 1;
                    }
                }
            }
        }
        status
    }

    /// Abre a placa da janela, para ela desenhar no mesmo lugar que o mixer
    /// (Configurações → Placa de vídeo → "Interface na placa de vídeo"), e
    /// põe o mixer nela. **Espera** o driver: chame uma vez, antes de abrir a
    /// janela. `None` = a janela fica no OpenGL (desligado, "Só o
    /// processador", nenhuma placa, ou ela não abriu).
    pub fn open_screen_gpu(&self) -> Option<ScreenDevice> {
        let settings = self.inner.settings.read().gpu.clone();
        if settings.mode == GpuMode::Processor || !settings.interface {
            return None;
        }
        let found = sintonia_gpu::scan();
        let index = sintonia_gpu::choose(found.adapters(), &settings).index?;
        let adapter = found.adapters().get(index)?;
        if !adapter.draws_window() {
            tracing::info!(
                "janela no OpenGL: a placa {} só fala OpenGL com o programa",
                adapter.name
            );
            return None;
        }
        let ctx = match found.open(index) {
            Ok(ctx) => ctx,
            Err(e) => {
                tracing::warn!("placa de vídeo para a janela: {e}; fica no OpenGL");
                return None;
            }
        };
        let device = ctx.screen_device();
        tracing::info!("janela na placa de vídeo: {}", device.label);
        {
            let mut s = self.inner.gpu.lock();
            s.adapters = Some(found.adapters().to_vec());
            s.interface_adapter = Some(device.label.clone());
        }
        self.inner.screen.lock().ctx = Some(ctx);
        // O mixer pode já ter aberto outra cópia da placa: passa para esta.
        self.inner.apply_gpu_mixer(settings);
        Some(device)
    }

    /// O Preview e o Output na placa da janela, se o mixer está desenhando
    /// nela agora (senão, a janela usa os quadros da memória). Rápido.
    pub fn gpu_screen(&self) -> Option<Arc<GpuScreen>> {
        let screen = self.inner.screen.lock().screen.clone()?;
        self.inner.mixer.compositor().on_gpu.then_some(screen)
    }

    /// O Output de agora, lido de verdade (com a janela mostrando da placa,
    /// o quadro da memória pode estar parado). **Espera** até `timeout`:
    /// nunca na thread da interface.
    pub fn program_snapshot(&self, timeout: Duration) -> Option<Arc<VideoFrame>> {
        self.inner.mixer.program_snapshot(timeout)
    }

    /// Lista as placas em segundo plano (se já não estiver listando). O
    /// resultado aparece em [`Engine::gpu_status`].
    pub fn gpu_scan(&self) {
        let state = Arc::clone(&self.inner.gpu);
        {
            let mut s = state.lock();
            if s.scanning || s.testing {
                return;
            }
            s.scanning = true;
        }
        let spawned = std::thread::Builder::new()
            .name("sintonia-placa".into())
            .spawn({
                let state = Arc::clone(&state);
                move || {
                    let found = sintonia_gpu::scan();
                    let mut s = state.lock();
                    s.adapters = Some(found.adapters().to_vec());
                    s.scanning = false;
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("placa de vídeo: não deu para listar ({e})");
            state.lock().scanning = false;
        }
    }

    /// Testa a placa de `settings` (a escolha na tela, mesmo antes de salvar)
    /// em segundo plano: tudo o que o mixer desenha, no tamanho do projeto, na
    /// placa e no processador, comparado ponto a ponto. Também atualiza a lista.
    pub fn gpu_self_test(&self, settings: GpuSettings) {
        let state = Arc::clone(&self.inner.gpu);
        {
            let mut s = state.lock();
            if s.testing {
                return;
            }
            s.testing = true;
        }
        let (width, height) = (self.inner.format.width, self.inner.format.height);
        let spawned = std::thread::Builder::new()
            .name("sintonia-placa-teste".into())
            .spawn({
                let state = Arc::clone(&state);
                move || {
                    let found = sintonia_gpu::scan();
                    let choice = sintonia_gpu::choose(found.adapters(), &settings);
                    let result = match choice.index {
                        // Não é falha: escolheu o processador ou não há placa.
                        None => {
                            let why = choice
                                .note
                                .unwrap_or_else(|| "Sem placa de vídeo.".to_owned());
                            tracing::info!("teste da placa de vídeo: {why}");
                            Err(why)
                        }
                        Some(i) => found
                            .open(i)
                            .and_then(|ctx| {
                                sintonia_gpu::self_test_mixer(ctx, width, height, TEST_FRAMES)
                            })
                            .map_err(|e| {
                                tracing::warn!("teste da placa de vídeo: {e}");
                                e.to_string()
                            }),
                    };
                    let mut s = state.lock();
                    s.adapters = Some(found.adapters().to_vec());
                    s.last_test = Some(result);
                    s.testing = false;
                }
            });
        if let Err(e) = spawned {
            let mut s = state.lock();
            s.testing = false;
            s.last_test = Some(Err(format!("não deu para testar ({e})")));
        }
    }
}

impl Inner {
    /// Põe o mixer na placa de `settings` (ou no processador) em segundo
    /// plano: abrir a placa espera o driver. Até ela abrir, o mixer continua
    /// como está.
    pub(super) fn apply_gpu_mixer(self: &Arc<Self>, settings: GpuSettings) {
        let request = {
            let mut s = self.gpu.lock();
            s.mixer_request += 1;
            s.mixer_opening = true;
            s.mixer_error = None;
            s.mixer_request
        };
        let weak = Arc::downgrade(self);
        let (width, height) = (self.format.width, self.format.height);
        // A placa da janela: se for a escolhida, o mixer usa a mesma.
        let window = self.screen.lock().ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("sintonia-placa-mixer".into())
            .spawn(move || {
                // "Processador": nem procura as placas (nenhum driver carregado).
                let found = (settings.mode != GpuMode::Processor).then(sintonia_gpu::scan);
                let opened = found.as_ref().and_then(|found| {
                    let i = sintonia_gpu::choose(found.adapters(), &settings).index?;
                    let ctx = match &window {
                        Some(w) if found.adapters().get(i) == Some(w.adapter()) => {
                            Ok((w.clone(), true))
                        }
                        _ => found.open(i).map(|ctx| (ctx, false)),
                    };
                    Some(ctx.and_then(|(ctx, shared)| {
                        Ok((ctx.into_compositor(width, height)?, shared))
                    }))
                });
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let mut s = inner.gpu.lock();
                if s.mixer_request != request {
                    // Outra escolha depois desta: vale a outra.
                    return;
                }
                if let Some(found) = &found {
                    s.adapters = Some(found.adapters().to_vec());
                }
                s.mixer_opening = false;
                match opened {
                    Some(Ok((compositor, shared))) => {
                        tracing::info!(
                            "mixer na placa de vídeo: {}{}",
                            compositor.label(),
                            if shared { " (a mesma da janela)" } else { "" }
                        );
                        inner.screen.lock().screen = shared.then(|| compositor.screen());
                        inner.mixer.set_compositor(Some(Box::new(compositor)));
                    }
                    Some(Err(e)) => {
                        tracing::warn!("placa de vídeo para o mixer: {e}; fica no processador");
                        s.mixer_error = Some(e.to_string());
                        inner.screen.lock().screen = None;
                        inner.mixer.set_compositor(None);
                    }
                    None => {
                        inner.screen.lock().screen = None;
                        inner.mixer.set_compositor(None);
                    }
                }
            });
        if let Err(e) = spawned {
            let mut s = self.gpu.lock();
            s.mixer_opening = false;
            s.mixer_error = Some(format!("não deu para abrir a placa ({e})"));
        }
    }
}

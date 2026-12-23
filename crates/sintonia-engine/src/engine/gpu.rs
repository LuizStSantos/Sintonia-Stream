//! Placa de vídeo (ADR 0006): listar as placas, testar a escolhida e pôr o
//! mixer nela (fase 3), sempre numa thread própria — a interface e o mixer só
//! leem o estado.
//!
//! O mixer vai para a placa de Configurações → Placa de vídeo ao abrir o
//! programa e quando a escolha muda. Se ela não abre (ou cai no meio), o mixer
//! fica no processador, sem parar o ar.

use std::sync::Arc;

use sintonia_mixer::Compositor;

use parking_lot::Mutex;
use sintonia_core::gpu::{GpuMode, GpuSettings};
use sintonia_gpu::{GpuAdapter, SelfTestReport};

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
    /// Pedido de placa para o mixer mais recente (um pedido velho que termina
    /// depois de um novo é ignorado).
    mixer_request: u64,
}

pub(super) type GpuState = Arc<Mutex<GpuStatus>>;

impl Engine {
    /// Estado da placa de vídeo (rápido: só copia).
    pub fn gpu_status(&self) -> GpuStatus {
        let mut status = self.inner.gpu.lock().clone();
        let mixer = self.inner.mixer.compositor();
        status.mixer_on_gpu = mixer.on_gpu;
        status.mixer_label = mixer.label;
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
        let spawned = std::thread::Builder::new()
            .name("sintonia-placa-mixer".into())
            .spawn(move || {
                // "Processador": nem procura as placas (nenhum driver carregado).
                let found = (settings.mode != GpuMode::Processor).then(sintonia_gpu::scan);
                let opened = found.as_ref().and_then(|found| {
                    let i = sintonia_gpu::choose(found.adapters(), &settings).index?;
                    Some(
                        found
                            .open(i)
                            .and_then(|ctx| ctx.into_compositor(width, height)),
                    )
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
                    Some(Ok(compositor)) => {
                        tracing::info!("mixer na placa de vídeo: {}", compositor.label());
                        inner.mixer.set_compositor(Some(Box::new(compositor)));
                    }
                    Some(Err(e)) => {
                        tracing::warn!("placa de vídeo para o mixer: {e}; fica no processador");
                        s.mixer_error = Some(e.to_string());
                        inner.mixer.set_compositor(None);
                    }
                    None => inner.mixer.set_compositor(None),
                }
            });
        if let Err(e) = spawned {
            let mut s = self.gpu.lock();
            s.mixer_opening = false;
            s.mixer_error = Some(format!("não deu para abrir a placa ({e})"));
        }
    }
}

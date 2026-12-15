//! Placa de vídeo (ADR 0006, fase 1): listar as placas e testar a escolhida,
//! sempre numa thread própria — a interface só lê o estado.
//!
//! Nada abre a placa enquanto ninguém pede (página Configurações → Placa de
//! vídeo, ou o teste): o programa não gasta memória da placa à toa.

use std::sync::Arc;

use parking_lot::Mutex;
use sintonia_core::gpu::GpuSettings;
use sintonia_gpu::{GpuAdapter, SelfTestReport};

use super::Engine;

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
}

pub(super) type GpuState = Arc<Mutex<GpuStatus>>;

impl Engine {
    /// Estado da placa de vídeo (rápido: só copia).
    pub fn gpu_status(&self) -> GpuStatus {
        self.inner.gpu.lock().clone()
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
    /// em segundo plano: o mesmo Fade no tamanho do projeto, na placa e no
    /// processador, comparado ponto a ponto. Também atualiza a lista.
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
                                sintonia_gpu::self_test(
                                    &ctx,
                                    width,
                                    height,
                                    TEST_FRAMES,
                                    sintonia_mixer::compose::blend,
                                )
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

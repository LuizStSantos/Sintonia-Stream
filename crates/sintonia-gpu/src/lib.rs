//! Placa de vídeo do Sintonia Stream (ADR 0006).
//!
//! Único lugar do programa que fala com a `wgpu` (Direct3D 12/Vulkan no
//! Windows, Metal no Mac, Vulkan/OpenGL no Linux). Fase 1:
//!
//! - [`scan`] lista as placas do computador, uma vez cada (a mesma placa
//!   aparece por vários drivers; fica o melhor do sistema);
//! - [`choose`] aplica a escolha de Configurações → Placa de vídeo
//!   ([`GpuSettings`]): automática, uma placa pelo nome ou só o processador;
//! - [`GpuScan::open`] abre a placa e [`GpuBlender`] faz o Fade nela;
//! - [`self_test`] compara a placa com o processador, ponto a ponto, e mede
//!   quanto cada um leva por quadro.
//!
//! Fase 3: [`GpuCompositor`] é o mixer na placa (transições, overlays 1–4 com
//! efeito, FTB e gravação limpa), entregue pela engine ao `sintonia-mixer`;
//! [`self_test_mixer`] é o teste dele.
//!
//! Fase 2: a janela desenha na mesma placa ([`GpuContext::screen_device`]
//! para o eframe) e mostra o Preview e o Output direto de [`GpuScreen`],
//! sem os ler de volta.
//!
//! Tudo aqui **espera a placa**: chame de uma thread própria, nunca da
//! interface nem do mixer.

mod adapter;
mod blend;
mod compositor;
mod screen;
mod selftest;

pub use adapter::{Choice, GpuAdapter, GpuKind, GpuScan, choose, scan};
pub use blend::{GpuBlender, GpuContext, ScreenDevice};
pub use compositor::GpuCompositor;
pub use screen::{GpuScreen, ScreenMonitor};
pub use selftest::{
    LOOK_TOLERANCE, SelfTestReport, TOLERANCE, self_test, self_test_mixer, test_pattern,
};
pub use sintonia_core::gpu::{GpuMode, GpuSettings};

/// Falhas da placa de vídeo. As mensagens vão para a tela.
#[derive(Debug, thiserror::Error)]
pub enum GpuError {
    #[error("a placa “{0}” não abriu: {1}")]
    Open(String, String),
    #[error("tamanho {0}×{1} maior que o aceito pela placa ({2})")]
    TooLarge(u32, u32, u32),
    #[error("quadro {0}×{1} diferente do esperado ({2}×{3})")]
    WrongSize(u32, u32, u32, u32),
    #[error("a placa não respondeu a tempo")]
    Timeout,
    #[error("a placa recusou o trabalho: {0}")]
    Rejected(String),
    #[error("a placa foi perdida (driver reiniciado ou placa removida): {0}")]
    Lost(String),
}

/// Resultado das funções da placa.
pub type GpuResult<T> = Result<T, GpuError>;

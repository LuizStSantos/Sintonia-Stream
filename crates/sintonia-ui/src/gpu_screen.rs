//! A janela na placa de vídeo (fase 2 do ADR 0006).
//!
//! Com a janela desenhando na mesma placa do mixer (eframe na `wgpu`), o
//! Preview e o Output são mostrados direto das imagens que o mixer deixa na
//! placa ([`GpuScreen`]): registradas uma vez como texturas da interface, sem
//! trazer cada quadro para a memória e mandar de volta.
//!
//! É o único arquivo da interface que mexe em tipos da `wgpu` (pelo
//! `eframe::wgpu`), e só para registrar e soltar essas duas imagens.

use std::sync::Arc;

use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use egui::load::SizedTexture;
use egui::{TextureId, vec2};
use sintonia_engine::Engine;
use sintonia_engine::gpu::{GpuScreen, ScreenMonitor};

/// A variável que põe a janela no OpenGL (`SINTONIA_INTERFACE=opengl`): a
/// reserva quando a janela não abre na placa.
pub const VAR_INTERFACE: &str = "SINTONIA_INTERFACE";

/// A janela foi forçada para o OpenGL pela variável [`VAR_INTERFACE`].
pub(crate) fn forced_opengl() -> bool {
    std::env::var(VAR_INTERFACE).is_ok_and(|v| {
        let v = v.trim().to_lowercase();
        v == "opengl" || v == "processador" || v == "glow"
    })
}

struct Linked {
    screen: Arc<GpuScreen>,
    preview: TextureId,
    program: TextureId,
}

/// As imagens da placa registradas na janela.
pub(crate) struct GpuMonitors {
    state: RenderState,
    linked: Option<Linked>,
}

impl GpuMonitors {
    /// Só com a janela na `wgpu` (senão, `None`: tudo como sempre).
    pub(crate) fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let state = cc.wgpu_render_state.clone()?;
        Some(Self {
            state,
            linked: None,
        })
    }

    /// Nome da placa em que a janela desenha.
    pub(crate) fn adapter_name(&self) -> String {
        self.state.adapter.get_info().name
    }

    /// Acompanha o mixer e diz, para este quadro, o Preview e o Output que
    /// já estão na placa (`None` = usar o quadro da memória). Rápido: chame a
    /// cada pintura.
    pub(crate) fn frame(
        &mut self,
        engine: &Engine,
    ) -> (Option<SizedTexture>, Option<SizedTexture>) {
        let current = engine
            .gpu_screen()
            .filter(|s| s.same_device(&self.state.device));
        let same = match (&self.linked, &current) {
            (Some(l), Some(c)) => Arc::ptr_eq(&l.screen, c),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.unlink();
            if let Some(screen) = current {
                self.link(screen);
            }
        }
        let Some(linked) = &self.linked else {
            return (None, None);
        };
        // A placa só copia para a tela enquanto a janela olha.
        linked.screen.watch();
        let (w, h) = linked.screen.size();
        let size = vec2(w as f32, h as f32);
        let pick = |monitor, id| {
            linked
                .screen
                .shows(monitor)
                .then(|| SizedTexture::new(id, size))
        };
        (
            pick(ScreenMonitor::Preview, linked.preview),
            pick(ScreenMonitor::Program, linked.program),
        )
    }

    fn link(&mut self, screen: Arc<GpuScreen>) {
        let mut renderer = self.state.renderer.write();
        let mut register = |monitor| {
            renderer.register_native_texture(
                &self.state.device,
                screen.view(monitor),
                wgpu::FilterMode::Linear,
            )
        };
        let preview = register(ScreenMonitor::Preview);
        let program = register(ScreenMonitor::Program);
        drop(renderer);
        tracing::info!("Preview e Output direto da placa de vídeo");
        self.linked = Some(Linked {
            screen,
            preview,
            program,
        });
    }

    fn unlink(&mut self) {
        if let Some(old) = self.linked.take() {
            let mut renderer = self.state.renderer.write();
            // Só solta o registro: as imagens são do mixer.
            renderer.free_texture(&old.preview);
            renderer.free_texture(&old.program);
            tracing::info!("Preview e Output de volta pela memória");
        }
    }
}

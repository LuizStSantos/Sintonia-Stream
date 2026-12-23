//! Placas de vídeo do computador e a escolha de qual usar.

use std::time::Instant;

use sintonia_core::gpu::{GpuMode, GpuSettings};

/// Tipo de placa, da mais forte para a mais fraca (a ordem conta na escolha
/// automática).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GpuKind {
    /// Placa à parte (NVIDIA GeForce/RTX, AMD Radeon, Intel Arc).
    Dedicated,
    /// Dentro do processador (Intel UHD/Iris, AMD Radeon Graphics, Apple).
    Integrated,
    /// Máquina virtual ou área de trabalho remota.
    Virtual,
    Other,
    /// Sem placa de verdade: o processador imita uma (WARP, llvmpipe). Serve
    /// para testes; no uso normal o caminho do processador é mais rápido.
    Software,
}

impl GpuKind {
    /// Nome na tela.
    pub fn label(self) -> &'static str {
        match self {
            Self::Dedicated => "Dedicada",
            Self::Integrated => "Integrada",
            Self::Virtual => "Virtual",
            Self::Other => "Outra",
            Self::Software => "Por software (sem placa)",
        }
    }

    fn from_wgpu(t: wgpu::DeviceType) -> Self {
        match t {
            wgpu::DeviceType::DiscreteGpu => Self::Dedicated,
            wgpu::DeviceType::IntegratedGpu => Self::Integrated,
            wgpu::DeviceType::VirtualGpu => Self::Virtual,
            wgpu::DeviceType::Cpu => Self::Software,
            wgpu::DeviceType::Other => Self::Other,
        }
    }
}

/// Uma placa de vídeo encontrada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuAdapter {
    /// Como o sistema chama a placa ("NVIDIA GeForce GTX 1660 SUPER"). É o
    /// que fica salvo na escolha.
    pub name: String,
    pub kind: GpuKind,
    /// Por onde o programa fala com ela: "Direct3D 12", "Vulkan", "Metal",
    /// "OpenGL".
    pub api: &'static str,
    /// Versão do driver, quando o sistema informa.
    pub driver: String,
}

impl GpuAdapter {
    /// A janela pode desenhar nesta placa junto com o mixer (fase 2): pelo
    /// Vulkan, Direct3D 12 ou Metal. Pelo OpenGL da `wgpu` não (no Linux o
    /// contexto dela não aguenta a janela e o mixer em threads diferentes): aí
    /// a janela fica no OpenGL de sempre.
    pub fn draws_window(&self) -> bool {
        self.api != "OpenGL"
    }

    /// Linha de detalhe na tela: "Dedicada · Direct3D 12 · driver 566.36".
    pub fn detail(&self) -> String {
        let mut s = format!("{} · {}", self.kind.label(), self.api);
        if !self.driver.is_empty() {
            s.push_str(" · driver ");
            s.push_str(&self.driver);
        }
        s
    }
}

/// Placas encontradas por [`scan`], prontas para abrir.
#[derive(Debug, Default)]
pub struct GpuScan {
    adapters: Vec<GpuAdapter>,
    /// A placa e a instância da `wgpu` que a achou (a janela cria a
    /// superfície dela pela mesma instância).
    handles: Vec<(wgpu::Instance, wgpu::Adapter)>,
    /// Quanto levou para listar (aparece no log).
    pub took_ms: u32,
}

impl GpuScan {
    /// As placas, da mais forte para a mais fraca.
    pub fn adapters(&self) -> &[GpuAdapter] {
        &self.adapters
    }

    pub(crate) fn handle(
        &self,
        index: usize,
    ) -> Option<(&GpuAdapter, &(wgpu::Instance, wgpu::Adapter))> {
        Some((self.adapters.get(index)?, self.handles.get(index)?))
    }
}

/// Lista as placas de vídeo do computador. **Espera o driver** (de dezenas a
/// centenas de milissegundos): nunca na thread da interface.
///
/// Primeiro as interfaces principais do sistema (Direct3D 12 e Vulkan no
/// Windows, Metal no Mac, Vulkan no Linux). Se elas só acharem placa por
/// software, tenta também o OpenGL (placas e drivers antigos). A mesma placa
/// vista por duas interfaces aparece uma vez só, pela melhor do sistema.
pub fn scan() -> GpuScan {
    let start = Instant::now();
    let mut found = enumerate(wgpu::Backends::PRIMARY);
    if found.iter().all(|(a, _)| a.kind == GpuKind::Software) {
        found.extend(enumerate(wgpu::Backends::GL));
    }
    found.sort_by_key(|(a, (_, h))| (a.kind, backend_rank(h.get_info().backend)));
    let mut scan = GpuScan::default();
    for (info, handle) in found {
        if scan.adapters.iter().any(|a| a.name == info.name) {
            continue;
        }
        scan.adapters.push(info);
        scan.handles.push(handle);
    }
    scan.took_ms = u32::try_from(start.elapsed().as_millis()).unwrap_or(u32::MAX);
    tracing::info!(
        "placas de vídeo ({} ms): {}",
        scan.took_ms,
        if scan.adapters.is_empty() {
            "nenhuma".to_owned()
        } else {
            scan.adapters
                .iter()
                .map(|a| format!("{} [{}]", a.name, a.detail()))
                .collect::<Vec<_>>()
                .join("; ")
        }
    );
    scan
}

fn enumerate(backends: wgpu::Backends) -> Vec<(GpuAdapter, (wgpu::Instance, wgpu::Adapter))> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends;
    let instance = wgpu::Instance::new(desc);
    pollster::block_on(instance.enumerate_adapters(backends))
        .into_iter()
        .map(|handle| {
            let info = handle.get_info();
            let driver = [info.driver_info.trim(), info.driver.trim()]
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap_or_default()
                .to_owned();
            let adapter = GpuAdapter {
                name: info.name.trim().to_owned(),
                kind: GpuKind::from_wgpu(info.device_type),
                api: backend_label(info.backend),
                driver,
            };
            (adapter, (instance.clone(), handle))
        })
        .collect()
}

fn backend_label(b: wgpu::Backend) -> &'static str {
    match b {
        wgpu::Backend::Dx12 => "Direct3D 12",
        wgpu::Backend::Vulkan => "Vulkan",
        wgpu::Backend::Metal => "Metal",
        wgpu::Backend::Gl => "OpenGL",
        _ => "outra",
    }
}

/// Interface preferida de cada sistema (menor = melhor).
fn backend_rank(b: wgpu::Backend) -> u8 {
    let order: &[wgpu::Backend] = if cfg!(windows) {
        &[
            wgpu::Backend::Dx12,
            wgpu::Backend::Vulkan,
            wgpu::Backend::Gl,
        ]
    } else if cfg!(target_os = "macos") {
        &[
            wgpu::Backend::Metal,
            wgpu::Backend::Vulkan,
            wgpu::Backend::Gl,
        ]
    } else {
        &[wgpu::Backend::Vulkan, wgpu::Backend::Gl]
    };
    order
        .iter()
        .position(|&o| o == b)
        .map_or(u8::MAX, |p| p as u8)
}

/// O que vale com a escolha de Configurações.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// Placa em uso (índice em [`GpuScan::adapters`]); `None` = processador.
    pub index: Option<usize>,
    /// Por que o processador, ou por que não a placa escolhida. Texto para a
    /// tela.
    pub note: Option<String>,
}

/// Aplica a escolha de Configurações → Placa de vídeo à lista de placas.
pub fn choose(adapters: &[GpuAdapter], settings: &GpuSettings) -> Choice {
    let automatic = || {
        // `adapters` já vem da mais forte para a mais fraca.
        adapters.iter().position(|a| a.kind != GpuKind::Software)
    };
    match settings.mode {
        GpuMode::Processor => Choice {
            index: None,
            note: Some("Escolhido: tudo no processador.".to_owned()),
        },
        GpuMode::Chosen => {
            if let Some(i) = adapters.iter().position(|a| a.name == settings.adapter) {
                return Choice {
                    index: Some(i),
                    note: None,
                };
            }
            let index = automatic();
            let instead = index.map_or("o processador".to_owned(), |i| {
                format!("a automática ({})", adapters[i].name)
            });
            Choice {
                index,
                note: Some(format!(
                    "A placa “{}” não foi encontrada; usando {instead}.",
                    settings.adapter
                )),
            }
        }
        GpuMode::Automatic => {
            let index = automatic();
            let note = match index {
                Some(_) => None,
                None if adapters.is_empty() => {
                    Some("Nenhuma placa de vídeo encontrada: usando o processador.".to_owned())
                }
                None => Some(
                    "Só há placa por software (sem placa de verdade): o processador é mais \
                     rápido."
                        .to_owned(),
                ),
            };
            Choice { index, note }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(name: &str, kind: GpuKind) -> GpuAdapter {
        GpuAdapter {
            name: name.to_owned(),
            kind,
            api: "Vulkan",
            driver: String::new(),
        }
    }

    #[test]
    fn automatic_prefers_the_first_real_adapter() {
        // `scan` já ordena; a automática pega a primeira que não é software.
        let list = [
            a("NVIDIA GeForce GTX 1660 SUPER", GpuKind::Dedicated),
            a("Intel(R) UHD Graphics 630", GpuKind::Integrated),
            a("Microsoft Basic Render Driver", GpuKind::Software),
        ];
        let c = choose(&list, &GpuSettings::default());
        assert_eq!(c.index, Some(0));
        assert_eq!(c.note, None);

        let soft = [a("llvmpipe", GpuKind::Software)];
        let c = choose(&soft, &GpuSettings::default());
        assert_eq!(c.index, None);
        assert!(c.note.is_some());

        let c = choose(&[], &GpuSettings::default());
        assert_eq!(c.index, None);
        assert!(c.note.is_some_and(|n| n.contains("Nenhuma")));
    }

    #[test]
    fn chosen_by_name_and_falls_back_when_missing() {
        let list = [
            a("NVIDIA GeForce GTX 1660 SUPER", GpuKind::Dedicated),
            a("Intel(R) UHD Graphics 630", GpuKind::Integrated),
        ];
        let c = choose(&list, &GpuSettings::chosen("Intel(R) UHD Graphics 630"));
        assert_eq!(c.index, Some(1));
        assert_eq!(c.note, None);

        // Software escolhida à mão vale (testes, máquinas sem placa).
        let soft = [a("llvmpipe", GpuKind::Software)];
        assert_eq!(
            choose(&soft, &GpuSettings::chosen("llvmpipe")).index,
            Some(0)
        );

        let c = choose(&list, &GpuSettings::chosen("Placa que saiu"));
        assert_eq!(c.index, Some(0));
        assert!(c.note.is_some_and(|n| n.contains("Placa que saiu")));

        let c = choose(&list, &GpuSettings::processor());
        assert_eq!(c.index, None);
    }

    #[test]
    fn kinds_sort_strongest_first() {
        let mut kinds = [
            GpuKind::Software,
            GpuKind::Integrated,
            GpuKind::Other,
            GpuKind::Dedicated,
            GpuKind::Virtual,
        ];
        kinds.sort();
        assert_eq!(kinds[0], GpuKind::Dedicated);
        assert_eq!(kinds[1], GpuKind::Integrated);
        assert_eq!(kinds[4], GpuKind::Software);
    }
}

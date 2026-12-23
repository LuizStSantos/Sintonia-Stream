//! Telas extras (como a "Fullscreen" do vMix): o Output, o Preview, o MultiView
//! ou uma entrada numa janela própria — em tela cheia num monitor escolhido
//! (projetor, TV, segundo monitor) ou em janela. E a janela MultiView: Preview,
//! Output e as entradas numa grade.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui, ViewportBuilder,
    ViewportCommand, ViewportId, pos2, vec2,
};
use sintonia_engine::ScreenRequest;
use sintonia_engine::core::InputId;
use sintonia_engine::core::automation::TelaCheiaMostra;
use sintonia_engine::core::settings::FullscreenSettings;

use crate::app::SintoniaApp;
use crate::theme::color;

/// O que uma tela mostra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScreenSource {
    Output,
    Preview,
    MultiView,
    Input(InputId),
    /// Saída vertical 9:16 (num monitor/TV em pé).
    Vertical,
}

/// A "Tela cheia" (uma por vez).
#[derive(Debug, Clone)]
pub(crate) struct FullScreen {
    pub open: bool,
    pub source: ScreenSource,
    pub place: Place,
}

/// Onde a Tela cheia abre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Place {
    /// Numa janela comum.
    Window,
    /// Em tela cheia neste monitor.
    Monitor(MonitorKey),
    /// Nada escolhido ainda: o primeiro monitor que não é o da janela principal.
    Auto,
}

/// Identidade de um monitor que não depende da numeração do sistema.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MonitorKey {
    /// Como o sistema o chama (`\\.\DISPLAY2`, `HDMI-1`).
    pub system: String,
    /// Nome do aparelho ("DELL P2419H", "LG TV"); vazio se o sistema não diz.
    pub name: String,
}

/// Um monitor ligado no computador.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MonitorChoice {
    /// Posição na lista do sistema (a que a janela usa para abrir lá).
    pub system_index: usize,
    pub key: MonitorKey,
    pub primary: bool,
    /// É o monitor onde está a janela principal (a do operador).
    pub operator: bool,
    /// Posição na área de trabalho, em pixels (esquerda/direita).
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// Escala do sistema (1,5 = 150%): o tamanho em pontos é o em pixels / escala.
    pub scale: f32,
}

impl MonitorChoice {
    /// Nome para mostrar: o do aparelho; sem ele, o do sistema sem o `\\.\`.
    pub(crate) fn label(&self) -> String {
        let name = self.key.name.trim();
        if !name.is_empty() {
            return name.to_owned();
        }
        self.key.system.trim_start_matches(['\\', '.']).to_owned()
    }

    /// Tamanho em pontos (o que a janela usa).
    fn logical_size(&self) -> [f32; 2] {
        let scale = self.scale.max(0.5);
        [self.width as f32 / scale, self.height as f32 / scale]
    }
}

#[derive(Debug)]
pub(crate) struct Screens {
    pub full: FullScreen,
    /// Janela MultiView aberta.
    pub multiview: bool,
    /// Monitores ligados, da esquerda para a direita ("Monitor 1" é o da
    /// esquerda), como estão na mesa — não na numeração do sistema.
    pub monitors: Vec<MonitorChoice>,
    monitors_at: Option<Instant>,
    /// Nomes dos aparelhos por nome do sistema, lidos numa thread.
    names: Arc<Mutex<Option<HashMap<String, String>>>>,
    /// Monitores (nomes do sistema) da última leitura dos nomes.
    names_for: Vec<String>,
    /// Quando o programa abriu (a abertura sozinha espera os nomes até 3 s).
    started_at: Instant,
    /// A abertura sozinha ao iniciar já foi decidida.
    start_done: bool,
    /// O que está salvo nas configurações (Interface → Tela cheia).
    pub saved: FullscreenSettings,
    /// Tela cheia aberta agora (para reforçar a tela cheia logo ao abrir).
    shown: Option<(ViewportId, Instant)>,
}

impl Screens {
    /// Estado inicial a partir das configurações salvas.
    pub(crate) fn new(saved: &FullscreenSettings) -> Self {
        Self {
            full: FullScreen {
                open: false,
                source: ScreenSource::Output,
                place: place_from(saved),
            },
            multiview: false,
            monitors: Vec::new(),
            monitors_at: None,
            names: Arc::new(Mutex::new(None)),
            names_for: Vec::new(),
            started_at: Instant::now(),
            start_done: false,
            saved: saved.clone(),
            shown: None,
        }
    }
}

/// Onde abrir, pelo que está salvo.
pub(crate) fn place_from(saved: &FullscreenSettings) -> Place {
    if saved.in_window {
        Place::Window
    } else if saved.monitor_system.is_empty() && saved.monitor_name.is_empty() {
        Place::Auto
    } else {
        Place::Monitor(MonitorKey {
            system: saved.monitor_system.clone(),
            name: saved.monitor_name.clone(),
        })
    }
}

/// Quanto a abertura sozinha espera os nomes dos aparelhos.
const NAMES_WAIT: Duration = Duration::from_secs(3);

/// Quanto tempo depois de abrir a tela cheia ainda vale insistir.
const ENFORCE_FOR: Duration = Duration::from_millis(1500);

impl Screens {
    /// Atualiza a lista de monitores (no máximo a cada 2 s; é uma consulta rápida ao sistema).
    pub(crate) fn refresh_monitors(&mut self, frame: &eframe::Frame) {
        if self
            .monitors_at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        self.monitors_at = Some(Instant::now());
        let Some(window) = frame.winit_window() else {
            return;
        };
        let primary = window.primary_monitor();
        let operator = window.current_monitor();
        let names = self
            .names
            .lock()
            .map(|n| n.clone().unwrap_or_default())
            .unwrap_or_default();
        let mut list: Vec<MonitorChoice> = window
            .available_monitors()
            .enumerate()
            .map(|(system_index, m)| {
                let size = m.size();
                let pos = m.position();
                let system = m.name().unwrap_or_default();
                MonitorChoice {
                    system_index,
                    key: MonitorKey {
                        name: names.get(&system).cloned().unwrap_or_default(),
                        system,
                    },
                    primary: primary.as_ref() == Some(&m),
                    operator: operator.as_ref() == Some(&m),
                    x: pos.x,
                    y: pos.y,
                    width: size.width,
                    height: size.height,
                    scale: m.scale_factor() as f32,
                }
            })
            .collect();
        // Da esquerda para a direita (e de cima para baixo), como na mesa.
        list.sort_by_key(|m| (m.x, m.y));
        self.ask_names(&list);
        self.monitors = list;
    }

    /// Lê os nomes dos aparelhos numa thread quando os monitores mudam (no
    /// Windows a consulta passa pelo driver de vídeo: nunca na thread da tela).
    fn ask_names(&mut self, list: &[MonitorChoice]) {
        let systems: Vec<String> = list.iter().map(|m| m.key.system.clone()).collect();
        if systems == self.names_for {
            return;
        }
        self.names_for = systems;
        let names = Arc::clone(&self.names);
        let spawned = std::thread::Builder::new()
            .name("sintonia-monitores".into())
            .spawn(move || {
                let found = crate::monitor_names::device_names();
                if let Ok(mut slot) = names.lock() {
                    *slot = Some(found);
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("não foi possível ler os nomes dos monitores: {e}");
        }
    }

    /// Os nomes dos aparelhos já foram lidos (pelo menos uma vez).
    fn names_ready(&self) -> bool {
        self.names.lock().map(|n| n.is_some()).unwrap_or(true)
    }

    /// Configurações → Tela cheia salvas: vale na hora (com a Tela cheia
    /// aberta, ela muda de monitor).
    pub(crate) fn apply_saved(&mut self, saved: &FullscreenSettings) {
        self.saved = saved.clone();
        self.full.place = place_from(saved);
    }

    /// Onde a Tela cheia abre, em palavras (menu do botão Tela cheia).
    pub(crate) fn place_label(&self) -> String {
        let named = |m: &MonitorChoice| {
            let n = self
                .monitors
                .iter()
                .position(|o| o.system_index == m.system_index)
                .map_or(1, |i| i + 1);
            format!("Monitor {n} · {}", m.label())
        };
        match &self.full.place {
            Place::Window => "Numa janela".into(),
            Place::Auto => self
                .resolve(&Place::Auto)
                .map_or_else(|| "Numa janela".into(), named),
            Place::Monitor(key) => self.find(key).map_or_else(
                || {
                    let name = if key.name.is_empty() {
                        key.system.trim_start_matches(['\\', '.'])
                    } else {
                        key.name.as_str()
                    };
                    format!("{name} (não está ligado)")
                },
                named,
            ),
        }
    }

    /// Põe nos monitores da lista os nomes dos aparelhos já lidos.
    fn apply_names(&mut self) {
        let Ok(names) = self.names.lock() else { return };
        let Some(names) = names.as_ref() else { return };
        for m in &mut self.monitors {
            if let Some(name) = names.get(&m.key.system) {
                m.key.name.clone_from(name);
            }
        }
    }

    /// O monitor com esta identidade: mesmo sistema e mesmo aparelho; senão o
    /// aparelho (se só um tiver esse nome: a numeração mudou); senão o nome
    /// do sistema.
    pub(crate) fn find(&self, key: &MonitorKey) -> Option<&MonitorChoice> {
        if let Some(m) = self.monitors.iter().find(|m| m.key == *key) {
            return Some(m);
        }
        if !key.name.is_empty() {
            let mut same = self.monitors.iter().filter(|m| m.key.name == key.name);
            if let (Some(m), None) = (same.next(), same.next()) {
                return Some(m);
            }
        }
        if key.system.is_empty() {
            return None;
        }
        self.monitors.iter().find(|m| m.key.system == key.system)
    }

    /// Monitor onde a Tela cheia abre agora (`None` = numa janela).
    pub(crate) fn resolve(&self, place: &Place) -> Option<&MonitorChoice> {
        match place {
            Place::Window => None,
            Place::Monitor(key) => self.find(key),
            Place::Auto => self.monitors.iter().find(|m| !m.operator),
        }
    }

    /// Entradas que precisam do quadro em tamanho cheio (não da miniatura).
    /// A tela cheia está mostrando a vertical (precisa do quadro inteiro).
    pub(crate) fn full_vertical(&self) -> bool {
        self.full.open && self.full.source == ScreenSource::Vertical
    }

    pub(crate) fn full_inputs(&self) -> Option<InputId> {
        match self.full.source {
            ScreenSource::Input(id) if self.full.open => Some(id),
            _ => None,
        }
    }
}

impl SintoniaApp {
    /// Pedido da automação para a Tela cheia: troca o que ela mostra (abrindo
    /// no monitor já escolhido) ou a fecha.
    pub(crate) fn collect_screen_request(&mut self) {
        let Some(request) = self.engine.take_screen_request() else {
            return;
        };
        let source = match request {
            ScreenRequest::Close => {
                self.screens.full.open = false;
                return;
            }
            ScreenRequest::Output => ScreenSource::Output,
            ScreenRequest::Preview => ScreenSource::Preview,
            ScreenRequest::MultiView => ScreenSource::MultiView,
            ScreenRequest::Vertical => ScreenSource::Vertical,
            ScreenRequest::Input(id) => ScreenSource::Input(id),
        };
        self.screens.full.source = source;
        self.screens.full.open = true;
    }

    /// Ao iniciar, com "abrir sempre ao iniciar" marcado: abre a Tela cheia
    /// sozinha no monitor escolhido. Não abre se ele não estiver ligado ou se
    /// for o da janela principal (cobriria a tela do operador).
    fn open_fullscreen_on_start(&mut self) {
        let screens = &mut self.screens;
        if screens.start_done {
            return;
        }
        let waited = screens.started_at.elapsed();
        if screens.monitors.is_empty() || (!screens.names_ready() && waited < NAMES_WAIT) {
            // Sem a lista de monitores por muito tempo: desiste em silêncio.
            screens.start_done = waited > Duration::from_secs(10);
            return;
        }
        screens.start_done = true;
        screens.apply_names();
        let saved = screens.saved.clone();
        if !saved.open_on_start || screens.full.open {
            return;
        }
        let place = place_from(&saved);
        let source = self.saved_source(&saved);
        if place == Place::Window {
            self.screens.full.place = Place::Window;
            self.screens.full.source = source;
            self.screens.full.open = true;
            return;
        }
        match self.screens.resolve(&place).cloned() {
            Some(m) if !m.operator => {
                tracing::info!(monitor = %m.label(), "tela cheia aberta ao iniciar");
                self.screens.full.place = Place::Monitor(m.key);
                self.screens.full.source = source;
                self.screens.full.open = true;
            }
            Some(m) => self.toasts.notice(format!(
                "A Tela cheia não abriu sozinha: o monitor escolhido ({}) é o desta janela.",
                m.label()
            )),
            None if place == Place::Auto => self.toasts.notice(
                "A Tela cheia não abriu sozinha: não há outro monitor ligado além do desta janela.",
            ),
            None => self.toasts.error(format!(
                "Monitor da Tela cheia não encontrado ({}): veja Configurações → Tela cheia.",
                if saved.monitor_name.is_empty() {
                    saved.monitor_system.trim_start_matches(['\\', '.'])
                } else {
                    saved.monitor_name.as_str()
                }
            )),
        }
    }

    /// O que a Tela cheia mostra ao abrir sozinha (o que foi escolhido por último).
    fn saved_source(&self, saved: &FullscreenSettings) -> ScreenSource {
        match saved.show {
            TelaCheiaMostra::Output | TelaCheiaMostra::Fechar => ScreenSource::Output,
            TelaCheiaMostra::Preview => ScreenSource::Preview,
            TelaCheiaMostra::MultiView => ScreenSource::MultiView,
            TelaCheiaMostra::Vertical if self.snapshot.vertical.is_some() => ScreenSource::Vertical,
            TelaCheiaMostra::Vertical => ScreenSource::Output,
            TelaCheiaMostra::Entrada => self
                .snapshot
                .inputs
                .iter()
                .find(|i| i.title == saved.input)
                .map_or(ScreenSource::Output, |i| ScreenSource::Input(i.id)),
        }
    }

    pub(crate) fn screen_windows(&mut self, ctx: &egui::Context) {
        self.open_fullscreen_on_start();
        if self.screens.full.open {
            let full = self.screens.full.clone();
            // Monitor escolhido que não está ligado: abre numa janela em vez de
            // cobrir a tela do operador (a escolha salva continua valendo).
            let chosen = self.screens.resolve(&full.place).cloned();
            if matches!(full.place, Place::Monitor(_))
                && chosen.is_none()
                && !self.screens.monitors.is_empty()
            {
                self.screens.full.place = Place::Window;
                self.toasts
                    .error("O monitor escolhido não está ligado: a Tela cheia abriu numa janela.");
            }
            let target = chosen.as_ref().map(|m| m.system_index);
            // Como no Sintonia Teleprompter: a janela já nasce do tamanho do
            // monitor (em pontos) e pede a tela cheia nele. No Windows a tela
            // cheia pedida ao criar pode se perder; aí sobrava o tamanho da
            // janela (960×540 = um quarto de uma tela 1080p).
            let size = chosen
                .as_ref()
                .map_or([960.0, 540.0], MonitorChoice::logical_size);
            let mut builder = ViewportBuilder::default()
                .with_title("Sintonia Stream — Tela cheia")
                .with_inner_size(size);
            if let Some(m) = target {
                builder = builder.with_fullscreen(true).with_monitor(m);
            }
            let id = ViewportId::from_hash_of(("sintonia-tela-cheia", target));
            if self.screens.shown.is_none_or(|(shown, _)| shown != id) {
                self.screens.shown = Some((id, Instant::now()));
            }
            let opened_at = self.screens.shown.map(|(_, t)| t);
            let keep = ctx.show_viewport_immediate(id, builder, |ui, _class| {
                // Reforço: alguns sistemas ignoram a tela cheia pedida ao criar a
                // janela. Logo depois de abrir, se ainda não estiver, pede de novo
                // (depois disso, o duplo clique/Esc do operador manda).
                if let (Some(m), Some(at)) = (target, opened_at)
                    && at.elapsed() < ENFORCE_FOR
                    && !ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false))
                {
                    ui.ctx().send_viewport_cmd(ViewportCommand::SetMonitor(m));
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                }
                self.screen_ui(ui, full.source)
            });
            self.screens.full.open = keep;
            if !keep {
                self.screens.shown = None;
            }
        } else {
            self.screens.shown = None;
        }
        if self.screens.multiview {
            let builder = ViewportBuilder::default()
                .with_title("Sintonia Stream — MultiView")
                .with_inner_size([1280.0, 720.0]);
            let keep = ctx.show_viewport_immediate(
                ViewportId::from_hash_of("sintonia-multiview"),
                builder,
                |ui, _class| self.screen_ui(ui, ScreenSource::MultiView),
            );
            self.screens.multiview = keep;
        }
    }

    /// Conteúdo de uma tela. Retorna `false` quando a janela foi fechada.
    fn screen_ui(&mut self, ui: &mut Ui, source: ScreenSource) -> bool {
        let ctx = ui.ctx().clone();
        let closing = ctx.input(|i| i.viewport().close_requested());
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(color::video_black()))
            .show(ui, |ui| {
                let rect = ui.max_rect();
                let resp = ui.interact(rect, ui.scope_id().with("tela"), Sense::click());
                match source {
                    ScreenSource::MultiView => self.paint_multiview(ui, rect),
                    ScreenSource::Output => paint_fit(ui, rect, self.textures.program()),
                    ScreenSource::Preview => paint_fit(ui, rect, self.textures.preview()),
                    ScreenSource::Input(id) => paint_fit(ui, rect, self.textures.monitor(id)),
                    ScreenSource::Vertical => paint_fit(ui, rect, self.textures.vertical()),
                }
                // Duplo clique: tela cheia no monitor onde a janela está (ou sai dela).
                if resp.double_clicked() {
                    let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!full));
                }
                if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                }
                resp.on_hover_text(
                    "Duplo clique: tela cheia neste monitor · Esc: sair da tela cheia",
                );
            });
        // Repinta no ritmo do vídeo também nesta janela.
        ctx.request_repaint_after(self.engine.format().frame_duration());
        !closing
    }

    /// Grade do MultiView: Preview e Output grandes em cima, entradas embaixo.
    fn paint_multiview(&self, ui: &Ui, rect: Rect) {
        let gap = 6.0;
        let inner = rect.shrink(gap);
        let top_h = (inner.height() * 0.55).min((inner.width() - gap) / 2.0 * 9.0 / 16.0 + 22.0);
        let half = (inner.width() - gap) / 2.0;
        let mixer = &self.snapshot.mixer;
        let preview_name = self.input_label(mixer.preview);
        let program_name = self.input_label(mixer.program);
        paint_cell(
            ui,
            Rect::from_min_size(inner.min, vec2(half, top_h)),
            self.textures.preview(),
            &format!("PREVIEW  {preview_name}"),
            Some(color::preview()),
        );
        paint_cell(
            ui,
            Rect::from_min_size(inner.min + vec2(half + gap, 0.0), vec2(half, top_h)),
            self.textures.program(),
            &format!("OUTPUT  {program_name}"),
            Some(color::program()),
        );
        let inputs = &self.snapshot.inputs;
        if inputs.is_empty() {
            return;
        }
        let area = Rect::from_min_max(pos2(inner.min.x, inner.min.y + top_h + gap), inner.max);
        // Colunas para caber todas as entradas com a proporção 16:9.
        let n = inputs.len();
        let mut cols = 4usize;
        while cols < n {
            let rows = n.div_ceil(cols);
            let w = (area.width() - gap * (cols - 1) as f32) / cols as f32;
            if rows as f32 * (w * 9.0 / 16.0 + 20.0 + gap) <= area.height() {
                break;
            }
            cols += 1;
        }
        let w = (area.width() - gap * (cols - 1) as f32) / cols as f32;
        let h = w * 9.0 / 16.0 + 20.0;
        for (i, info) in inputs.iter().enumerate() {
            let (c, r) = (i % cols, i / cols);
            let cell = Rect::from_min_size(
                area.min + vec2(c as f32 * (w + gap), r as f32 * (h + gap)),
                vec2(w, h),
            );
            if cell.min.y > area.max.y {
                break;
            }
            let tally = if mixer.program == Some(info.id) {
                Some(color::program())
            } else if mixer.preview == Some(info.id) {
                Some(color::preview())
            } else {
                None
            };
            paint_cell(
                ui,
                cell,
                self.textures.thumb(info.id),
                &format!("{}  {}", info.number, info.title),
                tally,
            );
        }
    }
}

/// Imagem inteira no retângulo (barras pretas se a proporção não bater).
fn paint_fit(ui: &Ui, rect: Rect, texture: Option<egui::load::SizedTexture>) {
    crate::widgets::paint_frame(ui, rect, texture);
}

/// Uma célula do MultiView: imagem, faixa com o nome embaixo e contorno de tally.
fn paint_cell(
    ui: &Ui,
    rect: Rect,
    texture: Option<egui::load::SizedTexture>,
    label: &str,
    tally: Option<Color32>,
) {
    let label_h = 20.0;
    let image = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.max.y - label_h));
    paint_fit(ui, image, texture);
    let painter = ui.painter_at(rect.expand(3.0));
    let strip = Rect::from_min_max(pos2(rect.min.x, rect.max.y - label_h), rect.max);
    painter.rect_filled(strip, CornerRadius::ZERO, tally.unwrap_or(color::well()));
    crate::widgets::paint_fit_text(
        &painter,
        strip.left_center() + vec2(6.0, 0.0),
        Align2::LEFT_CENTER,
        label.to_owned(),
        FontId::proportional(12.5),
        if tally.is_some() {
            color::on_color()
        } else {
            color::text()
        },
        strip.width() - 12.0,
    );
    let border = match tally {
        Some(c) => Stroke::new(3.0, c),
        None => Stroke::new(1.0, color::border()),
    };
    painter.rect_stroke(rect, CornerRadius::ZERO, border, StrokeKind::Inside);
}

//! Telas extras (como a "Fullscreen" do vMix): o Output, o Preview, o MultiView
//! ou uma entrada numa janela própria — em tela cheia num monitor escolhido
//! (projetor, TV, segundo monitor) ou em janela. E a janela MultiView: Preview,
//! Output e as entradas numa grade.

use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui, ViewportBuilder,
    ViewportCommand, ViewportId, pos2, vec2,
};
use sintonia_engine::ScreenRequest;
use sintonia_engine::core::InputId;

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
#[derive(Debug, Clone, Copy)]
pub(crate) struct FullScreen {
    pub open: bool,
    pub source: ScreenSource,
    /// Posição na lista de monitores (0 = "Monitor 1", o principal);
    /// `None` = numa janela comum.
    pub monitor: Option<usize>,
}

/// Um monitor ligado no computador.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MonitorChoice {
    /// Posição na lista do sistema (a que a janela usa para abrir lá).
    pub system_index: usize,
    pub primary: bool,
    pub width: u32,
    pub height: u32,
    /// Escala do sistema (1,5 = 150%): o tamanho em pontos é o em pixels / escala.
    pub scale: f32,
}

#[derive(Debug, Clone)]
pub(crate) struct Screens {
    pub full: FullScreen,
    /// Janela MultiView aberta.
    pub multiview: bool,
    /// Monitores ligados: o principal primeiro ("Monitor 1"), depois os outros.
    pub monitors: Vec<MonitorChoice>,
    monitors_at: Option<Instant>,
    /// Tela cheia aberta agora (para reforçar a tela cheia logo ao abrir).
    shown: Option<(ViewportId, Instant)>,
}

impl Default for Screens {
    fn default() -> Self {
        Self {
            full: FullScreen {
                open: false,
                source: ScreenSource::Output,
                // Normalmente o projetor/TV é o segundo monitor.
                monitor: Some(1),
            },
            multiview: false,
            monitors: Vec::new(),
            monitors_at: None,
            shown: None,
        }
    }
}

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
        let mut list: Vec<MonitorChoice> = window
            .available_monitors()
            .enumerate()
            .map(|(system_index, m)| {
                let size = m.size();
                MonitorChoice {
                    system_index,
                    primary: primary.as_ref() == Some(&m),
                    width: size.width,
                    height: size.height,
                    scale: m.scale_factor() as f32,
                }
            })
            .collect();
        // O principal é o "Monitor 1"; os outros seguem a ordem do sistema.
        list.sort_by_key(|m| !m.primary);
        self.monitors = list;
    }

    /// Índice do sistema para a posição `pos` da lista ("Monitor pos+1").
    /// Sem lista (ainda não lida), usa a própria posição.
    fn system_index(&self, pos: usize) -> Option<usize> {
        if self.monitors.is_empty() {
            return Some(pos);
        }
        self.monitors.get(pos).map(|m| m.system_index)
    }

    /// Tamanho do monitor em pontos (o que a janela usa), pelo índice do sistema.
    fn logical_size(&self, system_index: usize) -> Option<[f32; 2]> {
        self.monitors
            .iter()
            .find(|m| m.system_index == system_index)
            .map(|m| {
                let scale = m.scale.max(0.5);
                [m.width as f32 / scale, m.height as f32 / scale]
            })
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

    pub(crate) fn screen_windows(&mut self, ctx: &egui::Context) {
        if self.screens.full.open {
            let full = self.screens.full;
            // Monitor escolhido que não existe (ex.: "Monitor 2" com um monitor só):
            // abre numa janela em vez de cobrir a tela do operador.
            let target = full.monitor.and_then(|pos| self.screens.system_index(pos));
            if full.monitor.is_some() && target.is_none() {
                self.screens.full.monitor = None;
                self.toasts
                    .error("O monitor escolhido não está ligado: a Tela cheia abriu numa janela.");
            }
            // Como no Sintonia Teleprompter: a janela já nasce do tamanho do
            // monitor (em pontos) e pede a tela cheia nele. No Windows a tela
            // cheia pedida ao criar pode se perder; aí sobrava o tamanho da
            // janela (960×540 = um quarto de uma tela 1080p).
            let size = target
                .and_then(|m| self.screens.logical_size(m))
                .unwrap_or([960.0, 540.0]);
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
fn paint_fit(ui: &Ui, rect: Rect, texture: Option<&egui::TextureHandle>) {
    crate::widgets::paint_frame(ui, rect, texture);
}

/// Uma célula do MultiView: imagem, faixa com o nome embaixo e contorno de tally.
fn paint_cell(
    ui: &Ui,
    rect: Rect,
    texture: Option<&egui::TextureHandle>,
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

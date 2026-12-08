//! Janela "Interagir" da entrada Navegador: barra de endereço, voltar,
//! avançar, recarregar e a página ao vivo. Clicar na página repassa o mouse;
//! com a página em foco, o teclado (e o colar) vai para ela, e os atalhos do
//! Sintonia (números, espaço…) ficam parados até clicar fora.
//!
//! Tudo aqui só enfileira comandos (`Engine::browser_command`): quem fala com o
//! Chromium é a thread da entrada, nunca a da interface.

use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RichText, Sense, Vec2, vec2};
use sintonia_engine::core::InputId;
use sintonia_engine::core::navegador::{
    AcaoMouse, AcaoTecla, Botao, Comando, EstadoNavegador, Mouse, Tecla, completar_url, mods,
};

use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::theme::{self, color};
use crate::widgets::{icon_button, paint_frame};

/// Dois cliques mais próximos que isso (no tempo e na tela) viram duplo clique.
const DUPLO_CLIQUE: Duration = Duration::from_millis(450);
const DUPLO_CLIQUE_PX: f32 = 5.0;
/// Pixels da página por "linha" da roda do mouse (o Chromium usa 120 por
/// dente, o mesmo do Windows).
const PX_POR_LINHA: f32 = 120.0;

/// Estado da janela Interagir (uma por vez).
pub(crate) struct BrowserWindow {
    pub(crate) id: InputId,
    /// Endereço em edição (enquanto o campo não está em foco, segue a página).
    endereco: String,
    /// Botões do mouse apertados na página (máscara de [`mods`]).
    botoes: u32,
    /// Último aperto: quando, onde e quantos cliques seguidos.
    ultimo_clique: Option<(Instant, Pos2, i32)>,
    /// O ponteiro estava sobre a página no quadro anterior.
    dentro: bool,
    /// A página estava com o teclado no quadro anterior.
    teclado: bool,
    /// Quadros desde que a janela abriu: no primeiro, o clique que a abriu
    /// (no menu) ainda está nos eventos e não pode cair na página.
    quadros: u32,
}

impl BrowserWindow {
    pub(crate) fn new(id: InputId) -> Self {
        Self {
            id,
            endereco: String::new(),
            botoes: 0,
            ultimo_clique: None,
            dentro: false,
            teclado: false,
            quadros: 0,
        }
    }
}

impl SintoniaApp {
    /// Abre a janela Interagir da entrada (troca se outra estiver aberta).
    pub(crate) fn open_browser_window(&mut self, id: InputId) {
        if let Some(w) = &self.browser_window
            && w.id != id
        {
            let _ = self
                .engine
                .browser_command(w.id, Comando::Foco { ligado: false });
        }
        if self.browser_window.as_ref().is_none_or(|w| w.id != id) {
            self.browser_window = Some(BrowserWindow::new(id));
        }
    }

    pub(crate) fn browser_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.browser_window.take() else {
            return;
        };
        let Some(info) = self.snapshot.inputs.iter().find(|i| i.id == w.id) else {
            return;
        };
        let titulo = format!("Interagir · {} {}", info.number, info.title);
        let estado = self.engine.browser_state(w.id).unwrap_or_default();
        let mut open = true;
        egui::Window::new(RichText::new(titulo).font(theme::titulo(14.0)))
            .id(egui::Id::unique(("navegador-interagir", w.id.raw())))
            .default_size([960.0, 600.0])
            .min_size([420.0, 280.0])
            .resizable(true)
            .collapsible(false)
            .open(&mut open)
            .show(ctx, |ui| {
                // Painéis: a página ocupa exatamente o que sobra (a janela não
                // cresce sozinha a cada quadro).
                egui::Panel::top("navegador-barra")
                    .frame(egui::Frame::new().inner_margin(egui::Margin {
                        left: 0,
                        right: 0,
                        top: 0,
                        bottom: 6,
                    }))
                    .show(ui, |ui| self.browser_toolbar(ui, &mut w, &estado));
                egui::Panel::bottom("navegador-situacao")
                    .frame(egui::Frame::new().inner_margin(egui::Margin {
                        left: 0,
                        right: 0,
                        top: 4,
                        bottom: 0,
                    }))
                    .show(ui, |ui| browser_status(ui, &w, &estado));
                egui::CentralPanel::default()
                    .frame(egui::Frame::new())
                    .show(ui, |ui| {
                        let size = ui.available_size().max(vec2(320.0, 180.0));
                        self.browser_view(ui, &mut w, &estado, size);
                    });
            });
        w.quadros = w.quadros.saturating_add(1);
        if open {
            self.browser_window = Some(w);
        } else if w.teclado {
            let _ = self
                .engine
                .browser_command(w.id, Comando::Foco { ligado: false });
        }
    }

    fn browser_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        w: &mut BrowserWindow,
        estado: &EstadoNavegador,
    ) {
        let id = w.id;
        ui.horizontal(|ui| {
            let voltar = ui.add_enabled_ui(estado.pode_voltar, |ui| {
                icon_button(ui, Icon::ChevronLeft, "Voltar", None)
            });
            if voltar.inner.clicked() {
                let _ = self.engine.browser_command(id, Comando::Voltar);
            }
            let avancar = ui.add_enabled_ui(estado.pode_avancar, |ui| {
                icon_button(ui, Icon::ChevronRight, "Avançar", None)
            });
            if avancar.inner.clicked() {
                let _ = self.engine.browser_command(id, Comando::Avancar);
            }
            let (icone, dica, comando) = if estado.carregando {
                (Icon::Close, "Parar de carregar", Comando::Parar)
            } else {
                (Icon::Refresh, "Recarregar a página", Comando::Recarregar)
            };
            if icon_button(ui, icone, dica, None).clicked() {
                let _ = self.engine.browser_command(id, comando);
            }
            ui.add_space(4.0);
            let ir_w = 44.0;
            let campo = ui.add(
                egui::TextEdit::singleline(&mut w.endereco)
                    .id(egui::Id::unique(("navegador-endereco", id.raw())))
                    .hint_text("endereço da página")
                    .font(egui::FontId::monospace(12.5))
                    .desired_width((ui.available_width() - ir_w - 8.0).max(120.0)),
            );
            if !campo.has_focus() && !campo.lost_focus() {
                // Fora da edição, o campo mostra onde a página está.
                if w.endereco != estado.url {
                    w.endereco.clone_from(&estado.url);
                }
            }
            let enter = campo.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let ir = ui.add_sized(vec2(ir_w, 22.0), egui::Button::new("Ir"));
            if enter || ir.clicked() {
                let url = completar_url(&w.endereco);
                w.endereco.clone_from(&url);
                if let Err(e) = self.engine.browser_command(id, Comando::Navegar { url }) {
                    self.toasts.error(format!("Navegador: {e}"));
                }
            }
        });
    }

    /// A página ao vivo; repassa mouse, roda e teclado.
    fn browser_view(
        &mut self,
        ui: &mut egui::Ui,
        w: &mut BrowserWindow,
        estado: &EstadoNavegador,
        size: Vec2,
    ) {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let textura = self.textures.monitor(w.id);
        let pagina = match (estado.largura, estado.altura, textura) {
            (l, a, _) if l > 0 && a > 0 => vec2(l as f32, a as f32),
            (_, _, Some(t)) => {
                let [l, a] = t.resolution();
                vec2(l as f32, a as f32)
            }
            _ => vec2(16.0, 9.0),
        };
        let alvo = paint_frame(ui, rect, textura)
            .unwrap_or_else(|| crate::widgets::fit_aspect(rect, pagina.x / pagina.y.max(1.0)));
        let view_id = egui::Id::unique(("navegador-pagina", w.id.raw()));
        let resposta = ui.interact(alvo, view_id, Sense::click_and_drag());
        let focado = resposta.has_focus();
        // Borda de foco: a página está recebendo o teclado.
        if focado {
            ui.painter().rect_stroke(
                alvo,
                egui::CornerRadius::ZERO,
                egui::Stroke::new(2.0, color::info()),
                egui::StrokeKind::Inside,
            );
        }
        let para_pagina = |p: Pos2| -> (i32, i32) {
            let x =
                ((p.x - alvo.min.x) / alvo.width().max(1.0) * pagina.x).clamp(0.0, pagina.x - 1.0);
            let y =
                ((p.y - alvo.min.y) / alvo.height().max(1.0) * pagina.y).clamp(0.0, pagina.y - 1.0);
            (x.round() as i32, y.round() as i32)
        };
        let escala = pagina.x / alvo.width().max(1.0);
        // Só o que acontece com a janela por cima (nem menu, nem outra janela
        // sobre a página) e depois do quadro em que ela abriu.
        let camada = ui.layer_id();
        let ctx = ui.ctx().clone();
        let sobre = |p: Pos2| -> bool {
            w.quadros > 0 && alvo.contains(p) && ctx.layer_id_at(p) == Some(camada)
        };

        let eventos = ui.input(|i| i.events.clone());
        let mut comandos = Vec::new();
        let mut ultimo_movimento = None;
        for ev in &eventos {
            match ev {
                Event::PointerMoved(p) if sobre(*p) || w.botoes != 0 => {
                    ultimo_movimento = Some((*p, ui.input(|i| i.modifiers)));
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    let Some((botao, bit)) = botao_da_pagina(*button) else {
                        continue;
                    };
                    if *pressed && !sobre(*pos) {
                        continue;
                    }
                    if !*pressed && w.botoes & bit == 0 {
                        continue;
                    }
                    if *pressed {
                        ui.memory_mut(|m| m.request_focus(view_id));
                        let cliques = match w.ultimo_clique {
                            Some((t, p, n))
                                if t.elapsed() < DUPLO_CLIQUE
                                    && p.distance(*pos) < DUPLO_CLIQUE_PX =>
                            {
                                (n + 1).min(3)
                            }
                            _ => 1,
                        };
                        w.ultimo_clique = Some((Instant::now(), *pos, cliques));
                        w.botoes |= bit;
                    } else {
                        w.botoes &= !bit;
                    }
                    let cliques = w.ultimo_clique.map_or(1, |(_, _, n)| n);
                    let (x, y) = para_pagina(*pos);
                    comandos.push(Comando::Mouse(Mouse {
                        acao: if *pressed {
                            AcaoMouse::Apertar
                        } else {
                            AcaoMouse::Soltar
                        },
                        x,
                        y,
                        botao,
                        cliques,
                        dx: 0,
                        dy: 0,
                        mods: mods_de(*modifiers) | w.botoes,
                    }));
                }
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } => {
                    let Some(p) = ui.input(|i| i.pointer.hover_pos()) else {
                        continue;
                    };
                    if !sobre(p) {
                        continue;
                    }
                    let fator = match unit {
                        egui::MouseWheelUnit::Point => escala,
                        egui::MouseWheelUnit::Line => PX_POR_LINHA,
                        egui::MouseWheelUnit::Page => pagina.y,
                    };
                    let (x, y) = para_pagina(p);
                    comandos.push(Comando::Mouse(Mouse {
                        acao: AcaoMouse::Rolar,
                        x,
                        y,
                        botao: Botao::Esquerdo,
                        cliques: 0,
                        dx: (delta.x * fator).round() as i32,
                        dy: (delta.y * fator).round() as i32,
                        mods: mods_de(*modifiers),
                    }));
                }
                Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } if focado => {
                    if let Some(codigo) = codigo_virtual(*key) {
                        comandos.push(Comando::Tecla(Tecla {
                            acao: if *pressed {
                                AcaoTecla::Apertar
                            } else {
                                AcaoTecla::Soltar
                            },
                            codigo,
                            mods: mods_de(*modifiers),
                        }));
                    }
                }
                Event::Text(texto) if focado && !texto.is_empty() => {
                    comandos.push(Comando::Texto {
                        texto: texto.clone(),
                    });
                }
                Event::Ime(egui::ImeEvent::Commit(texto)) if focado && !texto.is_empty() => {
                    comandos.push(Comando::Texto {
                        texto: texto.clone(),
                    });
                }
                Event::Paste(texto) if focado => {
                    comandos.push(Comando::Texto {
                        texto: texto.clone(),
                    });
                }
                // Copiar e recortar: o egui troca Ctrl+C/X por estes eventos.
                Event::Copy if focado => comandos.extend(atalho(0x43)),
                Event::Cut if focado => comandos.extend(atalho(0x58)),
                _ => {}
            }
        }
        if let Some((p, m)) = ultimo_movimento {
            let (x, y) = para_pagina(p);
            // O movimento vai antes dos cliques do mesmo quadro.
            comandos.insert(
                0,
                Comando::Mouse(Mouse {
                    acao: AcaoMouse::Mover,
                    x,
                    y,
                    botao: Botao::Esquerdo,
                    cliques: 0,
                    dx: 0,
                    dy: 0,
                    mods: mods_de(m) | w.botoes,
                }),
            );
        }
        let dentro = resposta.hovered() || w.botoes != 0;
        if w.dentro && !dentro {
            comandos.push(Comando::Mouse(Mouse {
                acao: AcaoMouse::Saiu,
                x: 0,
                y: 0,
                botao: Botao::Esquerdo,
                cliques: 0,
                dx: 0,
                dy: 0,
                mods: 0,
            }));
        }
        w.dentro = dentro;

        if focado {
            // Tab, setas e Esc vão para a página (não mudam o foco do Sintonia).
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    view_id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
            if resposta.clicked_elsewhere() {
                resposta.surrender_focus();
            }
        }
        let com_teclado = resposta.has_focus() || ui.memory(|m| m.has_focus(view_id));
        if com_teclado != w.teclado {
            w.teclado = com_teclado;
            // Ganhar o foco vai antes do clique que o deu (no meio de um
            // clique, o Chromium descarta o clique).
            let foco = Comando::Foco {
                ligado: com_teclado,
            };
            if com_teclado {
                comandos.insert(0, foco);
            } else {
                comandos.push(foco);
            }
        }
        if dentro {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
        }
        for c in comandos {
            let _ = self.engine.browser_command(w.id, c);
        }
    }
}

fn browser_status(ui: &mut egui::Ui, w: &BrowserWindow, estado: &EstadoNavegador) {
    ui.horizontal(|ui| {
        if let Some(erro) = &estado.erro {
            let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            Icon::Warning.paint(ui.painter(), r, color::warning());
            ui.add(
                egui::Label::new(RichText::new(erro).small().color(color::warning())).truncate(),
            );
        } else if estado.carregando {
            ui.label(
                RichText::new("Carregando…")
                    .small()
                    .color(color::text_dim()),
            );
        } else if !estado.titulo.is_empty() {
            ui.add(
                egui::Label::new(RichText::new(&estado.titulo).small().color(color::text()))
                    .truncate(),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if estado.largura > 0 {
                ui.label(
                    RichText::new(format!("{}×{}", estado.largura, estado.altura))
                        .small()
                        .color(color::text_faint()),
                );
            }
            let dica = if w.teclado {
                "O teclado está na página. Clique fora dela para voltar aos atalhos."
            } else {
                "Clique na página para usar o teclado."
            };
            ui.label(RichText::new(dica).small().color(color::text_dim()));
        });
    });
}

fn botao_da_pagina(b: PointerButton) -> Option<(Botao, u32)> {
    match b {
        PointerButton::Primary => Some((Botao::Esquerdo, mods::BOTAO_ESQUERDO)),
        PointerButton::Middle => Some((Botao::Meio, mods::BOTAO_MEIO)),
        PointerButton::Secondary => Some((Botao::Direito, mods::BOTAO_DIREITO)),
        PointerButton::Extra1 | PointerButton::Extra2 => None,
    }
}

fn mods_de(m: Modifiers) -> u32 {
    let mut out = 0;
    if m.shift {
        out |= mods::SHIFT;
    }
    if m.ctrl {
        out |= mods::CTRL;
    }
    if m.alt {
        out |= mods::ALT;
    }
    if m.mac_cmd {
        out |= mods::COMANDO;
    }
    out
}

/// Ctrl+tecla (Cmd no Mac): aperta e solta.
fn atalho(codigo: i32) -> [Comando; 2] {
    let m = if cfg!(target_os = "macos") {
        mods::COMANDO
    } else {
        mods::CTRL
    };
    [
        Comando::Tecla(Tecla {
            acao: AcaoTecla::Apertar,
            codigo,
            mods: m,
        }),
        Comando::Tecla(Tecla {
            acao: AcaoTecla::Soltar,
            codigo,
            mods: m,
        }),
    ]
}

/// Código virtual do Windows (`VK_*`) de cada tecla. O texto em si (letras,
/// acentos) vai pelo evento de texto; isto serve para atalhos e teclas de
/// edição (Backspace, setas, Enter…).
fn codigo_virtual(k: Key) -> Option<i32> {
    use Key as K;
    let letra = |c: u8| Some(i32::from(c));
    Some(match k {
        K::ArrowDown => 0x28,
        K::ArrowLeft => 0x25,
        K::ArrowRight => 0x27,
        K::ArrowUp => 0x26,
        K::Escape => 0x1B,
        K::Tab => 0x09,
        K::Backspace => 0x08,
        K::Enter => 0x0D,
        K::Space => 0x20,
        K::Insert => 0x2D,
        K::Delete => 0x2E,
        K::Home => 0x24,
        K::End => 0x23,
        K::PageUp => 0x21,
        K::PageDown => 0x22,
        K::Minus => 0xBD,
        K::Plus | K::Equals => 0xBB,
        K::Comma => 0xBC,
        K::Period => 0xBE,
        K::Semicolon => 0xBA,
        K::Slash => 0xBF,
        K::Backslash => 0xDC,
        K::OpenBracket => 0xDB,
        K::CloseBracket => 0xDD,
        K::Quote => 0xDE,
        K::Backtick => 0xC0,
        K::Num0 => 0x30,
        K::Num1 => 0x31,
        K::Num2 => 0x32,
        K::Num3 => 0x33,
        K::Num4 => 0x34,
        K::Num5 => 0x35,
        K::Num6 => 0x36,
        K::Num7 => 0x37,
        K::Num8 => 0x38,
        K::Num9 => 0x39,
        K::F1 => 0x70,
        K::F2 => 0x71,
        K::F3 => 0x72,
        K::F4 => 0x73,
        K::F5 => 0x74,
        K::F6 => 0x75,
        K::F7 => 0x76,
        K::F8 => 0x77,
        K::F9 => 0x78,
        K::F10 => 0x79,
        K::F11 => 0x7A,
        K::F12 => 0x7B,
        _ => {
            let nome = k.name();
            let b = nome.as_bytes();
            return if b.len() == 1 && b[0].is_ascii_uppercase() {
                letra(b[0])
            } else {
                None
            };
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_editing_keys_have_windows_codes() {
        assert_eq!(codigo_virtual(Key::A), Some(0x41));
        assert_eq!(codigo_virtual(Key::Z), Some(0x5A));
        assert_eq!(codigo_virtual(Key::Enter), Some(0x0D));
        assert_eq!(codigo_virtual(Key::Backspace), Some(0x08));
        assert_eq!(codigo_virtual(Key::ArrowLeft), Some(0x25));
        assert_eq!(codigo_virtual(Key::Num5), Some(0x35));
        assert_eq!(codigo_virtual(Key::F5), Some(0x74));
    }

    #[test]
    fn modifiers_map_to_protocol_bits() {
        let m = Modifiers {
            shift: true,
            ctrl: true,
            ..Default::default()
        };
        assert_eq!(mods_de(m), mods::SHIFT | mods::CTRL);
    }
}

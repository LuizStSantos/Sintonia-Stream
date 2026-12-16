//! Itens de menu padronizados (barra de menus, menus de contexto e popups).
//!
//! Todo item tem a mesma geometria: uma coluna fixa à esquerda para o ícone
//! ou a marca de seleção, o texto e, opcionalmente, o atalho alinhado à
//! direita. Assim textos nunca ficam desalinhados nem encostam uns nos outros,
//! e a largura do menu acompanha o item mais largo.

use egui::{Align2, Color32, CornerRadius, FontId, Rect, Response, Sense, Ui, pos2, vec2};

use crate::icons::Icon;
use crate::theme::color;

const ITEM_H: f32 = 28.0;
const GUTTER: f32 = 30.0;
const PAD_R: f32 = 12.0;
const SHORTCUT_GAP: f32 = 28.0;
const MIN_W: f32 = 190.0;
const MAX_HEADER_W: f32 = 300.0;

/// O que aparece na coluna da esquerda.
#[derive(Clone, Copy)]
enum Mark {
    None,
    Icon(Icon),
    /// Caixa de seleção (liga/desliga).
    Toggle(bool),
    /// Marca de opção escolhida (lista de opções exclusivas).
    Selected(bool),
    /// Quadradinho de cor (categorias), com a marca quando escolhido.
    Swatch(Color32, bool),
}

/// Item de menu. Monte com os construtores e chame [`MenuItem::show`].
pub(crate) struct MenuItem<'a> {
    text: &'a str,
    mark: Mark,
    shortcut: Option<String>,
    danger: bool,
    enabled: bool,
}

impl<'a> MenuItem<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self {
            text,
            mark: Mark::None,
            shortcut: None,
            danger: false,
            enabled: true,
        }
    }

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        self.mark = Mark::Icon(icon);
        self
    }

    pub(crate) fn selected(mut self, selected: bool) -> Self {
        self.mark = Mark::Selected(selected);
        self
    }

    /// Quadradinho de cor na coluna da esquerda (escolhido = com a marca).
    pub(crate) fn swatch(mut self, fill: Color32, selected: bool) -> Self {
        self.mark = Mark::Swatch(fill, selected);
        self
    }

    /// Caixa de seleção na coluna da esquerda (o chamador inverte o valor no clique).
    pub(crate) fn toggle(mut self, on: bool) -> Self {
        self.mark = Mark::Toggle(on);
        self
    }

    pub(crate) fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    pub(crate) fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// Desabilitado: aparece apagado e não responde ao clique.
    pub(crate) fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub(crate) fn show(self, ui: &mut Ui) -> Response {
        let font = FontId::proportional(13.5);
        let text_color = if !self.enabled {
            color::text_faint()
        } else if self.danger {
            color::program()
        } else {
            color::text()
        };
        let galley = ui
            .painter()
            .layout_no_wrap(self.text.to_owned(), font, text_color);
        let shortcut = self.shortcut.as_ref().map(|s| {
            ui.painter()
                .layout_no_wrap(s.clone(), FontId::proportional(12.0), color::text_faint())
        });
        let shortcut_w = shortcut.as_ref().map_or(0.0, |g| SHORTCUT_GAP + g.size().x);
        let desired = (GUTTER + galley.size().x + shortcut_w + PAD_R).max(MIN_W);
        let sense = if self.enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        // Os menus do egui usam layout justificado: o retângulo ocupa a largura toda.
        let response = ui.allocate_response(vec2(desired, ITEM_H), sense);
        let rect = response.rect;
        if !ui.is_rect_visible(rect) {
            return response;
        }
        let painter = ui.painter();
        if self.enabled && (response.hovered() || response.has_focus()) {
            painter.rect_filled(rect, CornerRadius::same(5), color::button_hover());
        }
        let mark_rect = Rect::from_center_size(
            pos2(rect.min.x + GUTTER / 2.0, rect.center().y),
            vec2(15.0, 15.0),
        );
        let mark_color = if self.enabled {
            color::text_dim()
        } else {
            color::text_faint()
        };
        match self.mark {
            Mark::None => {}
            Mark::Icon(icon) => icon.paint(
                painter,
                mark_rect,
                if self.danger { text_color } else { mark_color },
            ),
            Mark::Selected(true) => Icon::Check.paint(painter, mark_rect, color::selected()),
            Mark::Selected(false) => {}
            Mark::Swatch(fill, selected) => {
                let r = mark_rect.shrink(1.0);
                painter.rect_filled(r, CornerRadius::same(3), fill);
                if selected {
                    Icon::Check.paint(painter, r.shrink(1.5), color::on_color());
                }
            }
            Mark::Toggle(on) => crate::widgets::paint_check_box(
                painter,
                mark_rect.shrink(0.5),
                on,
                response.hovered(),
            ),
        }
        let text_pos = pos2(rect.min.x + GUTTER, rect.center().y - galley.size().y / 2.0);
        painter.galley(text_pos, galley, text_color);
        if let Some(g) = shortcut {
            let pos = pos2(
                rect.max.x - PAD_R - g.size().x,
                rect.center().y - g.size().y / 2.0,
            );
            painter.galley(pos, g, color::text_faint());
        }
        response
    }
}

/// Item liga/desliga: inverte `value` no clique e mantém o menu aberto.
pub(crate) fn menu_toggle(ui: &mut Ui, value: &mut bool, text: &str) -> Response {
    let mut response = MenuItem::new(text).toggle(*value).show(ui);
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response
}

/// Cabeçalho de seção (não clicável), em caixa alta e cor fraca.
pub(crate) fn menu_header(ui: &mut Ui, text: &str) {
    let galley = ui.painter().layout_no_wrap(
        text.to_uppercase(),
        FontId::proportional(11.0),
        color::text_dim(),
    );
    let desired = (10.0 + galley.size().x + PAD_R).clamp(MIN_W, MAX_HEADER_W);
    let rect = ui
        .allocate_response(vec2(desired, 22.0), Sense::hover())
        .rect;
    crate::widgets::paint_fit_text(
        ui.painter(),
        pos2(rect.min.x + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        text.to_uppercase(),
        FontId::proportional(11.0),
        color::text_dim(),
        rect.width() - 10.0 - PAD_R,
    );
}

/// Atalho com Ctrl no Windows/Linux e Cmd no macOS (sem símbolos que a fonte não tenha).
pub(crate) fn command_shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("Cmd+{key}")
    } else {
        format!("Ctrl+{key}")
    }
}

/// Ajustes comuns a todos os menus: espaçamento entre itens.
pub(crate) fn menu_spacing(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 1.0;
}

/// Submenu ("Categoria ▸") com o texto na mesma coluna dos outros itens
/// (o botão do egui começaria o texto na borda, fora do alinhamento).
pub(crate) fn submenu<R>(
    ui: &mut Ui,
    text: &str,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let indent = (GUTTER - ui.spacing().button_padding.x - ui.spacing().icon_spacing).max(0.0);
    let gutter = egui::Atom::custom(egui::IdSalt::new("menu-recuo"), vec2(indent, 0.0));
    ui.menu_button(
        (
            gutter,
            egui::RichText::new(text).font(FontId::proportional(13.5)),
        ),
        add_contents,
    )
}

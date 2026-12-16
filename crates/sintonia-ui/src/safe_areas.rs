//! Áreas seguras sobre os monitores (como no vMix) e a guia da vertical 9:16:
//! o que do quadro deitado entra na vertical e onde os botões e textos das
//! redes sociais cobrem a imagem. As contas ficam em
//! `sintonia_core::safe_area`; aqui só o desenho e o menu.

use egui::{CornerRadius, FontId, Painter, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use sintonia_engine::core::safe_area::{
    FrameRect, SOCIAL_SAFE, SafeAreaMode, SafeAreaSettings, SocialZone, VerticalMapping,
};
use sintonia_engine::core::vertical::VerticalModel;

use crate::app::SintoniaApp;
use crate::menu::{MenuItem, menu_header, menu_spacing};
use crate::theme::color;

/// Um retângulo em frações do quadro, na tela.
fn on_screen(img: Rect, r: &FrameRect) -> Rect {
    Rect::from_min_size(
        pos2(
            img.min.x + r.x * img.width(),
            img.min.y + r.y * img.height(),
        ),
        vec2(r.w * img.width(), r.h * img.height()),
    )
}

/// Áreas de ação/títulos (com a cruz do centro) ou a grade, sobre `img`.
pub(crate) fn paint_guides(painter: &Painter, img: Rect, mode: SafeAreaMode) {
    if let Some((action, title)) = mode.areas() {
        for (fraction, line) in [(action, color::safe_action()), (title, color::safe_title())] {
            painter.rect_stroke(
                on_screen(img, &FrameRect::centered(fraction)),
                CornerRadius::ZERO,
                Stroke::new(1.0, line),
                StrokeKind::Middle,
            );
        }
        let c = img.center();
        let arm = (img.height() * 0.035).clamp(5.0, 14.0);
        let stroke = Stroke::new(1.0, color::safe_action());
        painter.line_segment([c - vec2(arm, 0.0), c + vec2(arm, 0.0)], stroke);
        painter.line_segment([c - vec2(0.0, arm), c + vec2(0.0, arm)], stroke);
    }
    if let Some(n) = mode.grid() {
        let stroke = Stroke::new(1.0, color::grid_line());
        for k in 1..n {
            let f = k as f32 / n as f32;
            let x = img.min.x + img.width() * f;
            let y = img.min.y + img.height() * f;
            painter.line_segment([pos2(x, img.min.y), pos2(x, img.max.y)], stroke);
            painter.line_segment([pos2(img.min.x, y), pos2(img.max.x, y)], stroke);
        }
    }
}

/// Parte coberta pelas redes sociais, com o nome quando couber.
fn paint_zone(painter: &Painter, r: Rect, label: &str) {
    painter.rect_filled(r, CornerRadius::ZERO, color::social_zone());
    painter.rect_stroke(
        r,
        CornerRadius::ZERO,
        Stroke::new(1.0, color::social_zone_line()),
        StrokeKind::Inside,
    );
    let font = FontId::proportional(10.5);
    let galley = painter.layout_no_wrap(label.to_owned(), font, color::on_color());
    if galley.size().x + 8.0 <= r.width() && galley.size().y + 4.0 <= r.height() {
        painter.galley(r.center() - galley.size() / 2.0, galley, color::on_color());
    }
}

/// Sobre o Preview/Output deitado: o que entra na vertical (o resto fica
/// escurecido no Recorte) e, se `social`, o que as redes cobrem.
pub(crate) fn paint_vertical_guide(
    painter: &Painter,
    img: Rect,
    mapping: &VerticalMapping,
    social: bool,
) {
    let inside = on_screen(img, &mapping.visible);
    if mapping.visible != FrameRect::WHOLE {
        // Escurece o que fica de fora (até 4 faixas em volta do recorte).
        for r in [
            Rect::from_min_max(img.min, pos2(inside.min.x, img.max.y)),
            Rect::from_min_max(pos2(inside.max.x, img.min.y), img.max),
            Rect::from_min_max(
                pos2(inside.min.x, img.min.y),
                pos2(inside.max.x, inside.min.y),
            ),
            Rect::from_min_max(
                pos2(inside.min.x, inside.max.y),
                pos2(inside.max.x, img.max.y),
            ),
        ] {
            if r.width() > 0.5 && r.height() > 0.5 {
                painter.rect_filled(r, CornerRadius::ZERO, color::outside_dim());
            }
        }
        painter.rect_stroke(
            inside,
            CornerRadius::ZERO,
            Stroke::new(1.5, color::vertical_guide()),
            StrokeKind::Middle,
        );
    }
    if social {
        for zone in SocialZone::ALL {
            if let Some(r) = mapping.to_source(&zone.rect()) {
                paint_zone(painter, on_screen(img, &r), zone.label());
            }
        }
    }
    // Etiqueta "9:16" no canto de baixo do que entra na vertical.
    let galley = painter.layout_no_wrap(
        "9:16".to_owned(),
        crate::theme::forte(10.5),
        color::on_color(),
    );
    let tag = Rect::from_min_size(
        pos2(inside.min.x + 4.0, inside.max.y - galley.size().y - 8.0),
        galley.size() + vec2(8.0, 4.0),
    );
    painter.rect_filled(tag, CornerRadius::same(3), color::vertical_guide());
    painter.galley(tag.min + vec2(4.0, 2.0), galley, color::on_color());
}

/// Sobre a imagem em pé (monitor e prévia da vertical): as partes cobertas
/// pelas redes e o contorno do miolo livre.
pub(crate) fn paint_social_zones(painter: &Painter, img: Rect) {
    for zone in SocialZone::ALL {
        paint_zone(painter, on_screen(img, &zone.rect()), zone.label());
    }
    painter.rect_stroke(
        on_screen(img, &SOCIAL_SAFE),
        CornerRadius::ZERO,
        Stroke::new(1.0, color::safe_action()),
        StrokeKind::Inside,
    );
}

impl SintoniaApp {
    /// Guias sobre um monitor deitado (`img` = onde a imagem aparece).
    pub(crate) fn paint_safe_areas(&self, ui: &Ui, img: Rect, output: bool) {
        let s = self.safe_areas;
        if output && !s.on_output {
            return;
        }
        let painter = ui.painter_at(img);
        if s.vertical_guide {
            let mapping = VerticalMapping::new(&self.engine.format(), &self.engine.vertical());
            paint_vertical_guide(&painter, img, &mapping, s.social_zones);
        }
        paint_guides(&painter, img, s.mode);
    }

    /// Menu do botão de áreas seguras (cabeçalho do Preview).
    pub(crate) fn safe_area_menu(&mut self, ui: &mut Ui) {
        menu_spacing(ui);
        let mut s: SafeAreaSettings = self.safe_areas;
        menu_header(ui, "Áreas seguras");
        for mode in SafeAreaMode::ALL {
            if MenuItem::new(mode.label())
                .selected(mode == s.mode)
                .show(ui)
                .on_hover_text(mode.hint())
                .clicked()
            {
                s.mode = mode;
            }
        }
        ui.separator();
        if MenuItem::new("Também no Output")
            .toggle(s.on_output)
            .show(ui)
            .on_hover_text(
                "Mostra as guias também sobre o Output (só na tela, nunca no ar). \
                 O padrão é só no Preview.",
            )
            .clicked()
        {
            s.on_output = !s.on_output;
        }
        ui.separator();
        menu_header(ui, "Vertical 9:16");
        let model = self.engine.vertical().model;
        let hint = match model {
            VerticalModel::Recorte => {
                "Marca o recorte que vai para a vertical e escurece o que fica de fora. \
                 Mova o recorte em Configurações → Saída vertical."
            }
            _ => {
                "No modelo com faixa o quadro entra inteiro; a guia mostra o que os botões \
                 das redes cobrem."
            }
        };
        if MenuItem::new("Mostrar o que entra na vertical")
            .toggle(s.vertical_guide)
            .show(ui)
            .on_hover_text(hint)
            .clicked()
        {
            s.vertical_guide = !s.vertical_guide;
        }
        if MenuItem::new("Marcar botões e textos das redes")
            .toggle(s.social_zones)
            .enabled(s.vertical_guide)
            .show(ui)
            .on_hover_text(
                "Instagram, TikTok, Shorts e Kwai cobrem o alto (abas e perfil), a base \
                 (legenda e música) e a direita (curtir, comentar). Deixe textos e logos \
                 fora das partes em vermelho.",
            )
            .clicked()
        {
            s.social_zones = !s.social_zones;
        }
        if s != self.safe_areas {
            self.safe_areas = s;
            self.save_safe_areas();
        }
    }

    fn save_safe_areas(&mut self) {
        let s = self.safe_areas;
        if let Err(e) = self.engine.update_settings(|c| c.interface.safe_areas = s) {
            self.toasts
                .error(format!("Falha ao salvar as áreas seguras: {e}"));
        }
    }
}

/// Texto curto para a dica do botão no cabeçalho.
pub(crate) fn button_tip(s: &SafeAreaSettings) -> String {
    let mut parts = Vec::new();
    if s.mode != SafeAreaMode::Desligada {
        parts.push(s.mode.label().to_owned());
    }
    if s.vertical_guide {
        parts.push("guia da vertical".to_owned());
    }
    if parts.is_empty() {
        "Áreas seguras e guia da vertical 9:16".to_owned()
    } else {
        format!("Áreas seguras: {}", parts.join(" · "))
    }
}

/// Posição do botão no cabeçalho do monitor (canto direito).
pub(crate) fn header_button_rect(header: Rect) -> Rect {
    let w = crate::widgets::MENU_ICON_BUTTON_W;
    Rect::from_center_size(
        pos2(header.max.x - 5.0 - w / 2.0, header.center().y - 1.5),
        vec2(w, 22.0),
    )
}

/// Largura reservada à direita do cabeçalho para o botão.
pub(crate) const HEADER_BUTTON_ROOM: f32 = crate::widgets::MENU_ICON_BUTTON_W + 8.0;

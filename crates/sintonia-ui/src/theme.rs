//! Identidade visual do Sintonia aplicada ao Sintonia Stream.
//!
//! Mesmas cores do site do Sintonia (`client/src/styles/index.css`) e do
//! Sintonia Teleprompter: tema escuro padrão e tema claro opcional. Fontes
//! também iguais — Space Grotesk (títulos/marca), IBM Plex Sans (texto) e
//! IBM Plex Mono (relógios e timecodes) — embutidas no executável
//! (licença SIL OFL, ver `assets/fonts`).
//!
//! Convenção de cores de produção (tally):
//! - **vermelho** = no ar (Output/Program, gravando, transmitindo);
//! - **verde** = Preview (próximo a entrar);
//! - **âmbar** = transição em andamento / atenção.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::epaint::text::VariationCoords;
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Stroke,
    TextStyle,
};

/// Paleta de cores do Sintonia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paleta {
    pub bg: Color32,
    pub panel: Color32,
    pub panel_2: Color32,
    pub borda: Color32,
    pub texto: Color32,
    pub texto_fraco: Color32,
    pub texto_mais_fraco: Color32,
    pub vermelho: Color32,
    pub ambar: Color32,
    pub verde: Color32,
    pub azul: Color32,
}

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// `:root` do Sintonia (tema escuro).
pub const ESCURO: Paleta = Paleta {
    bg: hex(0x14161A),
    panel: hex(0x1B1E24),
    panel_2: hex(0x21252C),
    borda: hex(0x2A2E37),
    texto: hex(0xF0F1F3),
    texto_fraco: hex(0x9096A1),
    texto_mais_fraco: hex(0x5D636F),
    vermelho: hex(0xE4372B),
    ambar: hex(0xE8A93A),
    verde: hex(0x4CAF6D),
    azul: hex(0x4C8BE8),
};

/// `:root[data-theme="claro"]` do Sintonia.
pub const CLARO: Paleta = Paleta {
    bg: hex(0xF4F5F7),
    panel: hex(0xFFFFFF),
    panel_2: hex(0xECEEF1),
    borda: hex(0xC7CBD1),
    texto: hex(0x15171B),
    texto_fraco: hex(0x464B54),
    texto_mais_fraco: hex(0x6B7078),
    vermelho: hex(0xC22A1F),
    ambar: hex(0x96650E),
    verde: hex(0x1E7A45),
    azul: hex(0x1D5FC2),
};

static TEMA_CLARO: AtomicBool = AtomicBool::new(false);

/// Paleta do tema ativo.
pub fn paleta() -> Paleta {
    if tema_claro() { CLARO } else { ESCURO }
}

pub fn tema_claro() -> bool {
    TEMA_CLARO.load(Ordering::Relaxed)
}

/// Cores semânticas usadas pela interface (sempre do tema ativo).
pub mod color {
    use egui::Color32;

    use super::paleta;

    /// Fundo geral (área de trabalho).
    pub fn bg() -> Color32 {
        paleta().bg
    }
    /// Barras e painéis.
    pub fn panel() -> Color32 {
        paleta().panel
    }
    /// Cartões, botões e campos.
    pub fn panel_2() -> Color32 {
        paleta().panel_2
    }
    pub fn border() -> Color32 {
        paleta().borda
    }
    pub fn button() -> Color32 {
        paleta().panel_2
    }
    pub fn button_hover() -> Color32 {
        paleta().borda
    }
    pub fn text() -> Color32 {
        paleta().texto
    }
    pub fn text_dim() -> Color32 {
        paleta().texto_fraco
    }
    pub fn text_faint() -> Color32 {
        paleta().texto_mais_fraco
    }
    /// Tally de Preview.
    pub fn preview() -> Color32 {
        paleta().verde
    }
    /// Tally de Program / no ar.
    pub fn program() -> Color32 {
        paleta().vermelho
    }
    /// Transição em andamento.
    /// Marca de seleção (caixas, opções, item escolhido): o vermelho do Sintonia.
    pub fn selected() -> Color32 {
        paleta().vermelho
    }
    pub fn accent() -> Color32 {
        paleta().ambar
    }
    pub fn warning() -> Color32 {
        paleta().ambar
    }
    pub fn info() -> Color32 {
        paleta().azul
    }
    /// Cor de cada categoria de entradas (vermelho, verde, laranja, roxo,
    /// ciano, azul — as do vMix), um pouco mais escuras no tema claro.
    pub fn category(index: usize) -> Color32 {
        const ESCURO: [Color32; 6] = [
            Color32::from_rgb(0xE5, 0x48, 0x4D),
            Color32::from_rgb(0x3D, 0xB8, 0x6B),
            Color32::from_rgb(0xF0, 0x8C, 0x2A),
            Color32::from_rgb(0xA0, 0x6B, 0xE8),
            Color32::from_rgb(0x2C, 0xC4, 0xD6),
            Color32::from_rgb(0x3E, 0x8B, 0xF0),
        ];
        const CLARO: [Color32; 6] = [
            Color32::from_rgb(0xC8, 0x2E, 0x33),
            Color32::from_rgb(0x1F, 0x8A, 0x4C),
            Color32::from_rgb(0xC2, 0x66, 0x0E),
            Color32::from_rgb(0x7C, 0x48, 0xC9),
            Color32::from_rgb(0x0E, 0x8E, 0x9E),
            Color32::from_rgb(0x1F, 0x63, 0xC9),
        ];
        let set = if super::tema_claro() { CLARO } else { ESCURO };
        set[index % set.len()]
    }
    /// Texto sobre fundos coloridos (vermelho/verde/âmbar): sempre claro.
    pub fn on_color() -> Color32 {
        Color32::from_rgb(0xF0, 0xF1, 0xF3)
    }
    pub fn meter_green() -> Color32 {
        paleta().verde
    }
    pub fn meter_yellow() -> Color32 {
        paleta().ambar
    }
    pub fn meter_red() -> Color32 {
        paleta().vermelho
    }
    /// Fundo de medidores, trilhos e monitores (escuro nos dois temas).
    pub fn well() -> Color32 {
        Color32::from_rgb(0x0E, 0x0F, 0x12)
    }
    /// Preto do vídeo (telas cheias e monitores): igual nos dois temas.
    pub fn video_black() -> Color32 {
        Color32::BLACK
    }
    /// "Vídeo de mentira" atrás do desenho do Composer (igual nos dois temas).
    pub fn stage() -> Color32 {
        Color32::from_rgb(0x2B, 0x33, 0x40)
    }
    /// Guias do Composer (linhas de ajuda que o operador puxa da régua).
    pub fn composer_guide() -> Color32 {
        Color32::from_rgb(0x2E, 0xC4, 0xE8)
    }
    /// Linha do ímã: a camada grudou aqui (centro, borda, guia, outra camada).
    pub fn snap_line() -> Color32 {
        Color32::from_rgb(0xF0, 0x3C, 0xC8)
    }
    /// Contorno das camadas não selecionadas no Composer.
    pub fn guide() -> Color32 {
        Color32::from_white_alpha(70)
    }
    /// Área de ação (safe area) sobre o vídeo — igual nos dois temas.
    pub fn safe_action() -> Color32 {
        Color32::from_white_alpha(150)
    }
    /// Área de títulos (safe area) sobre o vídeo.
    pub fn safe_title() -> Color32 {
        Color32::from_rgba_unmultiplied(0xF2, 0xB2, 0x3A, 210)
    }
    /// Linhas da grade (terços, 4×4, 8×8) sobre o vídeo.
    pub fn grid_line() -> Color32 {
        Color32::from_white_alpha(80)
    }
    /// Contorno do que entra na vertical 9:16, sobre o vídeo deitado.
    pub fn vertical_guide() -> Color32 {
        Color32::from_rgb(0x2C, 0xC4, 0xD6)
    }
    /// Escurece o que fica fora da vertical.
    pub fn outside_dim() -> Color32 {
        Color32::from_black_alpha(130)
    }
    /// Partes da vertical cobertas pelos botões e textos das redes sociais.
    pub fn social_zone() -> Color32 {
        Color32::from_rgba_unmultiplied(0xE5, 0x48, 0x4D, 70)
    }
    /// Contorno das partes cobertas pelas redes sociais.
    pub fn social_zone_line() -> Color32 {
        Color32::from_rgba_unmultiplied(0xE5, 0x48, 0x4D, 210)
    }
    /// Alça da T-bar (parada e com o mouse em cima) e o risco no meio dela.
    pub fn tbar_handle() -> Color32 {
        Color32::from_rgb(0xC4, 0xC8, 0xCF)
    }
    pub fn tbar_handle_hover() -> Color32 {
        Color32::from_rgb(0xF0, 0xF1, 0xF3)
    }
    pub fn tbar_grip() -> Color32 {
        Color32::from_rgb(0x50, 0x50, 0x56)
    }
    /// Fundo da miniatura de uma entrada só de som (no lugar do vídeo).
    pub fn audio_only_thumb() -> Color32 {
        Color32::from_rgb(0x10, 0x14, 0x1c)
    }
    /// Chip "FTB" no título do Output (cinza: preto sumiria no fundo).
    pub fn ftb_chip() -> Color32 {
        Color32::from_rgb(0x55, 0x55, 0x5c)
    }
    /// Xadrez atrás da prévia da entrada e da tela do Composer (mostra o que
    /// ficou transparente).
    pub fn checker_dark() -> Color32 {
        Color32::from_rgb(0x3A, 0x3D, 0x42)
    }
    pub fn checker_light() -> Color32 {
        Color32::from_rgb(0x5A, 0x5E, 0x64)
    }
}

/// Fonte de títulos (Space Grotesk 600), como o `.brand-title`/`h1` do site.
pub fn titulo(tamanho: f32) -> FontId {
    FontId::new(tamanho, FontFamily::Name("sintonia-titulo".into()))
}

/// Peso forte do IBM Plex Sans (botões principais, rótulos).
pub fn forte(tamanho: f32) -> FontId {
    FontId::new(tamanho, FontFamily::Name("sintonia-forte".into()))
}

const PLEX_SANS: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans-Variable.ttf");
const PLEX_MONO: &[u8] = include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf");
const SPACE_GROTESK: &[u8] = include_bytes!("../assets/fonts/SpaceGrotesk-Variable.ttf");

/// Ícone do Sintonia (torre de rádio no quadrado vermelho), igual ao do site.
pub const ICONE_PNG: &[u8] = include_bytes!("../../../assets/icons/icone-256.png");

fn variavel(bytes: &'static [u8], peso: f32) -> FontData {
    FontData::from_static(bytes).tweak(FontTweak {
        coords: VariationCoords::new([(b"wght", peso)]),
        ..Default::default()
    })
}

/// Fontes da interface: as do Sintonia primeiro, as padrão do egui como reserva.
pub fn fontes() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let mut insere = |nome: &str, dados: FontData| {
        defs.font_data.insert(nome.to_owned(), Arc::new(dados));
    };
    insere("IBM Plex Sans", variavel(PLEX_SANS, 400.0));
    insere("IBM Plex Sans SemiBold", variavel(PLEX_SANS, 600.0));
    insere("IBM Plex Mono", FontData::from_static(PLEX_MONO));
    insere("Space Grotesk", variavel(SPACE_GROTESK, 600.0));

    // Reserva: as do egui e, no fim, a Hack (tem ▲ ▼ ▬ ■, comuns em planilhas
    // de cotação, que as outras não têm).
    let mut reserva = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if defs.font_data.contains_key("Hack") && !reserva.iter().any(|f| f == "Hack") {
        reserva.push("Hack".to_owned());
    }
    let com_reserva = |primeira: &str| {
        let mut v = vec![primeira.to_owned()];
        v.extend(reserva.iter().cloned());
        v
    };
    defs.families
        .insert(FontFamily::Proportional, com_reserva("IBM Plex Sans"));
    defs.families.insert(
        FontFamily::Name("sintonia-forte".into()),
        com_reserva("IBM Plex Sans SemiBold"),
    );
    defs.families.insert(
        FontFamily::Name("sintonia-titulo".into()),
        com_reserva("Space Grotesk"),
    );
    if let Some(mono) = defs.families.get_mut(&FontFamily::Monospace) {
        mono.insert(0, "IBM Plex Mono".into());
    }
    defs
}

/// Aplica cores, cantos e tamanhos de texto do Sintonia no egui.
pub fn aplicar(ctx: &egui::Context, claro: bool) {
    TEMA_CLARO.store(claro, Ordering::Relaxed);
    let p = paleta();
    ctx.set_theme(if claro {
        egui::ThemePreference::Light
    } else {
        egui::ThemePreference::Dark
    });
    let mut v = if claro {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    let raio = CornerRadius::same(7);

    v.panel_fill = p.bg;
    v.window_fill = p.panel;
    v.window_stroke = Stroke::new(1.0, p.borda);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.extreme_bg_color = p.bg;
    v.text_edit_bg_color = Some(if claro { p.panel } else { p.bg });
    v.faint_bg_color = p.panel_2;
    v.code.bg_color = p.panel_2;
    v.hyperlink_color = p.azul;
    v.warn_fg_color = p.ambar;
    v.error_fg_color = p.vermelho;
    v.selection.bg_fill = p.vermelho.gamma_multiply(if claro { 0.85 } else { 0.75 });
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.panel;
    w.noninteractive.weak_bg_fill = p.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.borda);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.texto_fraco);
    w.noninteractive.corner_radius = raio;

    w.inactive.bg_fill = p.panel_2;
    w.inactive.weak_bg_fill = p.panel_2;
    w.inactive.bg_stroke = Stroke::new(1.0, p.borda);
    w.inactive.fg_stroke = Stroke::new(1.0, p.texto);
    w.inactive.corner_radius = raio;

    w.hovered.bg_fill = p.borda;
    w.hovered.weak_bg_fill = p.borda;
    w.hovered.bg_stroke = Stroke::new(1.0, p.texto_mais_fraco);
    w.hovered.fg_stroke = Stroke::new(1.5, p.texto);
    w.hovered.corner_radius = raio;

    w.active.bg_fill = p.borda;
    w.active.weak_bg_fill = p.borda;
    w.active.bg_stroke = Stroke::new(1.0, p.vermelho);
    w.active.fg_stroke = Stroke::new(1.5, p.texto);
    w.active.corner_radius = raio;

    w.open.bg_fill = p.panel_2;
    w.open.weak_bg_fill = p.panel_2;
    w.open.bg_stroke = Stroke::new(1.0, p.borda);
    w.open.fg_stroke = Stroke::new(1.0, p.texto);
    w.open.corner_radius = raio;

    ctx.all_styles_mut(|s| {
        s.visuals = v.clone();
        s.text_styles.insert(TextStyle::Heading, titulo(19.0));
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(13.5));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(13.0));
        s.text_styles
            .insert(TextStyle::Small, FontId::proportional(11.0));
        s.text_styles
            .insert(TextStyle::Monospace, FontId::monospace(12.5));
        s.spacing.item_spacing = egui::vec2(6.0, 5.0);
        s.spacing.button_padding = egui::vec2(9.0, 4.0);
        s.spacing.interact_size.y = 24.0;
        // Respiro entre a borda das janelas e o conteúdo (o padrão, 6 px, deixava
        // textos e linhas encostados na borda).
        s.spacing.window_margin = egui::Margin::same(14);
    });
}

/// Carrega o ícone do Sintonia como textura (para a marca no topo).
pub fn textura_marca(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let icone = eframe::icon_data::from_png_bytes(ICONE_PNG).ok()?;
    let img = egui::ColorImage::from_rgba_unmultiplied(
        [icone.width as usize, icone.height as usize],
        &icone.rgba,
    );
    Some(ctx.load_texture("sintonia-marca", img, egui::TextureOptions::LINEAR))
}

/// Ícone da janela (barra de tarefas / dock).
pub fn icone_janela() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(ICONE_PNG).ok()
}

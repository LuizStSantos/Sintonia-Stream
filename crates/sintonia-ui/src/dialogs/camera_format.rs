//! Tamanho, quadros por segundo e formato de uma câmera: os três menus usados
//! em Adicionar Entrada → Câmera e nas configurações da entrada (aba Geral).
//!
//! As opções vêm dos modos que a própria câmera anuncia; cada menu tem
//! "Automático" e só mostra o que combina com o que já foi escolhido nos
//! anteriores. A linha de baixo diz o modo que vai ser usado de fato.

use egui::{ComboBox, RichText, Ui, vec2};
use sintonia_engine::core::VideoFormat;
use sintonia_engine::core::camera::{
    self, CameraCodec, CameraMode, CameraSetting, fps_label, size_label,
};

use crate::theme::color;

/// Largura do rótulo à esquerda (cabe "Quadros por segundo").
const ROTULO: f32 = 132.0;
/// Largura dos menus (cabe a coluna de 330 px das configurações da entrada).
const MENU: f32 = 160.0;
const AUTO: &str = "Automático";

/// Uma linha "rótulo + menu" com "Automático" e as opções. `pick` recebe a
/// opção clicada (`None` = Automático).
fn row<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: String,
    label: &str,
    current: Option<T>,
    options: &[T],
    text: impl Fn(T) -> String,
    pick: &mut Option<Option<T>>,
) -> egui::Response {
    ui.horizontal(|ui| {
        ui.add_sized(
            vec2(ROTULO, 22.0),
            egui::Label::new(RichText::new(label).color(color::text_dim())),
        );
        ComboBox::from_id_salt(id)
            .width(MENU)
            .selected_text(current.map_or_else(|| AUTO.to_owned(), &text))
            .show_ui(ui, |ui| {
                if ui.selectable_label(current.is_none(), AUTO).clicked() {
                    *pick = Some(None);
                }
                for &o in options {
                    if ui.selectable_label(current == Some(o), text(o)).clicked() {
                        *pick = Some(Some(o));
                    }
                }
            })
            .response
    })
    .inner
}

/// Desenha os três menus e o modo resultante. Devolve `true` se a escolha mudou.
pub(crate) fn picker(
    ui: &mut Ui,
    salt: &str,
    modes: &[CameraMode],
    setting: &mut CameraSetting,
    project: &VideoFormat,
) -> bool {
    if modes.is_empty() {
        ui.label(
            RichText::new("Esta câmera não informa os formatos: ela abre no padrão do sistema.")
                .color(color::text_dim()),
        );
        return false;
    }
    let before = *setting;

    let size = (setting.width != 0).then_some((setting.width, setting.height));
    let mut pick = None;
    row(
        ui,
        format!("{salt}-tamanho"),
        "Tamanho",
        size,
        &camera::sizes(modes),
        |(w, h)| size_label(w, h),
        &mut pick,
    );
    if let Some(p) = pick {
        (setting.width, setting.height) = p.unwrap_or((0, 0));
    }

    let fps = (setting.fps_num != 0).then_some((setting.fps_num, setting.fps_den));
    let mut pick = None;
    row(
        ui,
        format!("{salt}-fps"),
        "Quadros por segundo",
        fps,
        &camera::rates(modes, setting.width, setting.height),
        |(n, d)| fps_label(n, d),
        &mut pick,
    );
    if let Some(p) = pick {
        (setting.fps_num, setting.fps_den) = p.unwrap_or((0, 1));
    }

    let mut pick = None;
    row(
        ui,
        format!("{salt}-formato"),
        "Formato",
        setting.codec,
        &camera::codecs(
            modes,
            setting.width,
            setting.height,
            (setting.fps_num, setting.fps_den),
        ),
        |c: CameraCodec| c.label().to_owned(),
        &mut pick,
    )
    .on_hover_text(
        "Cru: sem compressão, pesado para o cabo USB (muitas webcams só dão 30 fps \
         em tamanhos pequenos). MJPEG: o jeito usual de ter 1080p a 30 fps.",
    );
    if let Some(p) = pick {
        setting.codec = p;
    }

    // Uma escolha anterior pode não combinar mais (ex.: trocou o tamanho e o
    // fps escolhido não existe nele): solta primeiro o que o operador não
    // acabou de mexer, até achar um modo.
    if *setting != before && camera::resolve(modes, setting, project).is_none() {
        let fps_mudou = (setting.fps_num, setting.fps_den) != (before.fps_num, before.fps_den);
        if setting.codec == before.codec {
            setting.codec = None;
        }
        if !fps_mudou && camera::resolve(modes, setting, project).is_none() {
            setting.fps_num = 0;
            setting.fps_den = 1;
        }
        if camera::resolve(modes, setting, project).is_none() {
            setting.fps_num = 0;
            setting.fps_den = 1;
            setting.codec = None;
        }
    }

    let (text, c) = match camera::resolve(modes, setting, project) {
        Some(m) => (format!("Vai abrir em {}", m.label()), color::text_dim()),
        None => (
            "A câmera não oferece essa combinação".to_owned(),
            color::warning(),
        ),
    };
    ui.label(RichText::new(text).size(12.0).color(c));
    *setting != before
}

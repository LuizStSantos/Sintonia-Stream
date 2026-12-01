//! Atalhos de teclado (ativos quando nenhum campo de texto tem o foco).
//!
//! | Tecla      | Ação                               |
//! |------------|------------------------------------|
//! | 1 … 9      | Coloca a entrada N no Preview      |
//! | Espaço     | Quick Play (transição padrão)      |
//! | Enter      | Cut                                |
//! | F          | Fade To Black                      |
//! | P          | Play/Pause da entrada no Preview   |

use egui::Key;

use crate::app::SintoniaApp;

const NUMBER_KEYS: [Key; 9] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

impl SintoniaApp {
    pub(crate) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (numbers, space, enter, ftb, play) = ctx.input(|i| {
            let numbers: Vec<usize> = NUMBER_KEYS
                .iter()
                .enumerate()
                .filter(|(_, k)| i.key_pressed(**k))
                .map(|(n, _)| n + 1)
                .collect();
            (
                numbers,
                i.key_pressed(Key::Space),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::F),
                i.key_pressed(Key::P),
            )
        });
        for n in numbers {
            if let Some(id) = self.engine.input_by_number(n) {
                self.engine.set_preview(Some(id));
            }
        }
        if space {
            self.engine.quick_play();
        }
        if enter {
            self.engine.cut();
        }
        if ftb {
            self.engine.toggle_fade_to_black();
        }
        if play && let Some(id) = self.snapshot.mixer.preview {
            let _ = self.engine.toggle_play(id);
        }
    }
}

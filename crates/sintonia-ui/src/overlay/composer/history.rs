//! Desfazer e refazer no Composer (Ctrl+Z; Ctrl+Shift+Z ou Ctrl+Y).
//!
//! Guarda os modelos como estavam antes de cada alteração. Um gesto contínuo
//! (arrastar uma camada, uma alça ou um controle; digitar num campo) vira um
//! passo só. As fontes de dados ficam de fora: são da janela delas.

use sintonia_engine::core::overlay::OverlayModel;

/// Passos guardados (os mais antigos saem).
const MAX_STEPS: usize = 100;

/// O que junta alterações seguidas num passo só.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gesture {
    /// Botão do mouse apertado (arrastar camada, alça, controle deslizante).
    Pointer,
    /// Digitando num campo de texto (o id dele).
    Typing(egui::Id),
}

#[derive(Debug, Default)]
pub(super) struct History {
    undo: Vec<Vec<OverlayModel>>,
    redo: Vec<Vec<OverlayModel>>,
    /// Gesto do passo ainda aberto (as próximas alterações dele somam nele).
    open: Option<Gesture>,
}

impl History {
    /// Fim de um quadro: `before` são os modelos no começo dele, `now` os de
    /// agora e `gesture` o que o operador está fazendo.
    pub(super) fn record(
        &mut self,
        before: &[OverlayModel],
        now: &[OverlayModel],
        gesture: Option<Gesture>,
    ) {
        if before == now {
            // Soltou o mouse ou saiu do campo: o próximo é outro passo.
            if self.open != gesture {
                self.open = None;
            }
            return;
        }
        // O quadro em que o mouse é solto ainda é do arrasto (ex.: ímã).
        let same = self.open.is_some()
            && (self.open == gesture || gesture.is_none() && self.open == Some(Gesture::Pointer));
        if !same {
            self.undo.push(before.to_vec());
            if self.undo.len() > MAX_STEPS {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        self.open = gesture;
    }

    /// Volta um passo; `false` se não havia nada para desfazer.
    pub(super) fn undo(&mut self, models: &mut Vec<OverlayModel>) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(models, previous));
        self.open = None;
        true
    }

    /// Refaz o último passo desfeito; `false` se não havia nenhum.
    pub(super) fn redo(&mut self, models: &mut Vec<OverlayModel>) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(models, next));
        self.open = None;
        true
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(super) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Rascunho descartado ou salvo ao fechar: começa do zero.
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Modelo que um desfazer/refazer mudou (para mostrá-lo na tela).
pub(super) fn changed_model(old: &[OverlayModel], new: &[OverlayModel]) -> Option<u32> {
    new.iter()
        .find(|m| old.iter().find(|o| o.id == m.id) != Some(*m))
        .map(|m| m.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: u32, name: &str) -> OverlayModel {
        OverlayModel {
            id,
            name: name.to_owned(),
            ..OverlayModel::default()
        }
    }

    #[test]
    fn each_click_is_a_step_and_undo_redo_walk_them() {
        let mut h = History::default();
        let a = vec![model(1, "A")];
        let b = vec![model(1, "B")];
        let c = vec![model(1, "C")];
        h.record(&a, &b, None);
        h.record(&b, &c, None);
        let mut now = c.clone();
        assert!(h.undo(&mut now));
        assert_eq!(now, b);
        assert!(h.undo(&mut now));
        assert_eq!(now, a);
        assert!(!h.undo(&mut now));
        assert!(h.redo(&mut now));
        assert!(h.redo(&mut now));
        assert_eq!(now, c);
        assert!(!h.can_redo());
    }

    #[test]
    fn a_drag_or_typing_is_one_step() {
        let mut h = History::default();
        let frames: Vec<_> = (0..6).map(|i| vec![model(1, &i.to_string())]).collect();
        // Arrasto: 3 quadros com o mouse apertado e o de soltar, com mudança.
        h.record(&frames[0], &frames[1], Some(Gesture::Pointer));
        h.record(&frames[1], &frames[2], Some(Gesture::Pointer));
        h.record(&frames[2], &frames[3], None);
        // Digitando num campo: outro passo.
        let field = egui::Id::unique("nome");
        h.record(&frames[3], &frames[4], Some(Gesture::Typing(field)));
        h.record(&frames[4], &frames[5], Some(Gesture::Typing(field)));
        let mut now = frames[5].clone();
        assert!(h.undo(&mut now));
        assert_eq!(now, frames[3]);
        assert!(h.undo(&mut now));
        assert_eq!(now, frames[0]);
        assert!(!h.can_undo());
    }

    #[test]
    fn new_change_drops_redo_and_old_steps_fall_off() {
        let mut h = History::default();
        let a = vec![model(1, "A")];
        let b = vec![model(1, "B")];
        h.record(&a, &b, None);
        let mut now = b.clone();
        h.undo(&mut now);
        h.record(&a, &b, None);
        assert!(!h.can_redo());
        for i in 0..(MAX_STEPS + 20) {
            h.record(&a, &[model(1, &i.to_string())], None);
        }
        assert_eq!(h.undo.len(), MAX_STEPS);
    }

    #[test]
    fn changed_model_finds_the_edited_one() {
        let old = vec![model(1, "A"), model(2, "B")];
        let new = vec![model(1, "A"), model(2, "B2")];
        assert_eq!(changed_model(&old, &new), Some(2));
        assert_eq!(changed_model(&old, &old), None);
    }
}

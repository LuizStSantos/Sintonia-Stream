//! PlayList (como no vMix): entradas que vão ao Output uma depois da outra, cada
//! uma com seu tempo e sua transição. O operador cria quantas listas quiser, com
//! os nomes que quiser (ex.: abertura, intervalo, encerramento), escolhe uma e a
//! executa.

use std::time::{Duration, Instant};

use sintonia_core::{InputId, TransitionConfig, TransitionKind};

/// Tempo de um item sem duração própria (imagem, câmera, título) e com "0".
pub const DEFAULT_ITEM_SECS: f32 = 10.0;

/// Um item da PlayList.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaylistItem {
    pub input: InputId,
    /// Segundos no ar (0 = a duração do vídeo; sem duração, 10 s).
    pub duration_secs: f32,
    /// Transição para entrar.
    pub transition: TransitionConfig,
    /// Vídeo volta ao início ao entrar (senão continua de onde parou).
    pub from_start: bool,
}

impl PlaylistItem {
    pub fn new(input: InputId) -> Self {
        Self {
            input,
            duration_secs: 0.0,
            transition: TransitionConfig::new(TransitionKind::Fade, 500),
            from_start: true,
        }
    }
}

/// Opções da PlayList.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlaylistOptions {
    /// Ao acabar, recomeça do primeiro item.
    pub looping: bool,
    /// Tira todos os overlays do ar ao iniciar.
    pub clear_overlays: bool,
    /// Não avança sozinha: espera o "Próximo".
    pub manual: bool,
}

/// Uma PlayList com nome (o operador escolhe o nome).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Playlist {
    pub name: String,
    pub items: Vec<PlaylistItem>,
    pub options: PlaylistOptions,
}

impl Playlist {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// Próximo índice depois de `from` (`None` = acabou e não repete).
    pub(crate) fn next_index(&self, from: usize) -> Option<usize> {
        let n = self.items.len();
        if n == 0 {
            None
        } else if from + 1 < n {
            Some(from + 1)
        } else if self.options.looping {
            Some(0)
        } else {
            None
        }
    }

    pub(crate) fn prev_index(&self, from: usize) -> Option<usize> {
        let n = self.items.len();
        if n == 0 {
            None
        } else if from > 0 {
            Some(from - 1)
        } else {
            Some(n - 1)
        }
    }
}

/// Estado das PlayLists para a interface. `items`, `options`, `current` e
/// `remaining` são da lista **escolhida**.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlaylistStatus {
    pub items: Vec<PlaylistItem>,
    pub options: PlaylistOptions,
    /// Item no ar da lista escolhida (`None` = ela não está tocando).
    pub current: Option<usize>,
    /// Quanto falta para o próximo item (modo automático).
    pub remaining: Option<Duration>,
    /// Nomes de todas as listas, na ordem.
    pub lists: Vec<String>,
    /// Lista escolhida (a que a janela mostra e o Iniciar executa).
    pub selected: usize,
    /// Lista tocando agora (pode ser outra que não a escolhida).
    pub playing: Option<usize>,
}

#[derive(Debug)]
pub(crate) struct PlaylistState {
    /// Sempre pelo menos uma.
    pub lists: Vec<Playlist>,
    pub selected: usize,
    /// Lista do item no ar (vale quando `current` é `Some`).
    pub playing: usize,
    pub current: Option<usize>,
    pub ends_at: Option<Instant>,
}

impl Default for PlaylistState {
    fn default() -> Self {
        Self {
            lists: vec![Playlist::new("PlayList 1")],
            selected: 0,
            playing: 0,
            current: None,
            ends_at: None,
        }
    }
}

impl PlaylistState {
    pub(crate) fn status(&self) -> PlaylistStatus {
        let sel = self.selected();
        let playing_here = self.current.is_some() && self.playing == self.selected;
        PlaylistStatus {
            items: sel.items.clone(),
            options: sel.options,
            current: self.current.filter(|_| playing_here),
            remaining: match (self.current, self.ends_at) {
                (Some(_), Some(at)) if playing_here && !sel.options.manual => {
                    Some(at.saturating_duration_since(Instant::now()))
                }
                _ => None,
            },
            lists: self.lists.iter().map(|l| l.name.clone()).collect(),
            selected: self.selected,
            playing: self.current.map(|_| self.playing),
        }
    }

    pub(crate) fn selected(&self) -> &Playlist {
        &self.lists[self.selected.min(self.lists.len() - 1)]
    }

    pub(crate) fn selected_mut(&mut self) -> &mut Playlist {
        let i = self.selected.min(self.lists.len() - 1);
        &mut self.lists[i]
    }

    /// Lista que está tocando (ou a escolhida, se nenhuma toca).
    pub(crate) fn playing(&self) -> &Playlist {
        let i = if self.current.is_some() {
            self.playing
        } else {
            self.selected
        };
        &self.lists[i.min(self.lists.len() - 1)]
    }

    /// Nome novo que não repete ("PlayList 2", "PlayList 3"...).
    pub(crate) fn fresh_name(&self, base: &str) -> String {
        let taken = |n: &str| self.lists.iter().any(|l| l.name == n);
        if !taken(base) {
            return base.to_owned();
        }
        (2..)
            .map(|i| format!("{base} {i}"))
            .find(|n| !taken(n))
            .unwrap_or_else(|| base.to_owned())
    }

    /// Índice da lista pelo nome (sem diferenciar maiúsculas e espaços nas pontas).
    pub(crate) fn find(&self, name: &str) -> Option<usize> {
        let wanted = name.trim().to_lowercase();
        self.lists
            .iter()
            .position(|l| l.name.trim().to_lowercase() == wanted)
    }
}

/// Quanto tempo um item fica no ar: o que foi definido, ou o que falta do
/// vídeo, ou 10 s para o que não tem duração.
pub(crate) fn item_time(
    item: &PlaylistItem,
    media_end: Option<Duration>,
    mark_in: Duration,
    position: Option<Duration>,
) -> Duration {
    if item.duration_secs > 0.0 {
        return Duration::from_secs_f32(item.duration_secs);
    }
    match media_end {
        Some(d) if !d.is_zero() => {
            let start = if item.from_start {
                mark_in
            } else {
                position.unwrap_or_default()
            };
            d.saturating_sub(start).max(Duration::from_millis(500))
        }
        _ => Duration::from_secs_f32(DEFAULT_ITEM_SECS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(n: u64, looping: bool) -> Playlist {
        Playlist {
            name: "Teste".into(),
            items: (1..=n)
                .map(|i| PlaylistItem::new(InputId::from_raw(i)))
                .collect(),
            options: PlaylistOptions {
                looping,
                ..PlaylistOptions::default()
            },
        }
    }

    #[test]
    fn names_do_not_repeat_and_are_found_ignoring_case() {
        let mut st = PlaylistState::default();
        assert_eq!(st.fresh_name("PlayList"), "PlayList");
        st.lists.push(Playlist::new("Intervalo"));
        assert_eq!(st.fresh_name("Intervalo"), "Intervalo 2");
        assert_eq!(st.find(" intervalo "), Some(1));
        assert_eq!(st.find("Encerramento"), None);
    }

    #[test]
    fn next_and_previous_wrap_as_expected() {
        let s = state(3, false);
        assert_eq!(s.next_index(0), Some(1));
        assert_eq!(s.next_index(2), None);
        assert_eq!(s.prev_index(0), Some(2));
        let s = state(3, true);
        assert_eq!(s.next_index(2), Some(0));
        assert_eq!(state(0, true).next_index(0), None);
    }

    #[test]
    fn item_time_rules() {
        let mut item = PlaylistItem::new(InputId::from_raw(1));
        let d = Some(Duration::from_secs(20));
        assert_eq!(
            item_time(&item, d, Duration::ZERO, Some(Duration::from_secs(5))),
            Duration::from_secs(20)
        );
        item.from_start = false;
        assert_eq!(
            item_time(&item, d, Duration::ZERO, Some(Duration::from_secs(5))),
            Duration::from_secs(15)
        );
        assert_eq!(
            item_time(&item, None, Duration::ZERO, None),
            Duration::from_secs(10)
        );
        item.duration_secs = 3.0;
        assert_eq!(
            item_time(&item, d, Duration::ZERO, None),
            Duration::from_secs(3)
        );
    }
}

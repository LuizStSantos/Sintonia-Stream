//! Atualiza as fontes de dados numa thread própria (nunca na UI) e guarda os
//! registros mais recentes de cada uma.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use parking_lot::Mutex;
use sintonia_core::overlay::{
    DataSourceConfig, DataSourceKind, DataSourceStatus, Records, SheetTabs, google_sheet_id,
};

use crate::data;

#[derive(Debug, Clone, Default)]
struct SourceState {
    records: Arc<Records>,
    /// Linha selecionada (os títulos ligados mostram esta).
    selected: usize,
    /// Último avanço automático de linha.
    last_auto: Option<Instant>,
    updated: Option<Instant>,
    attempted: Option<Instant>,
    error: Option<String>,
    loading: bool,
    /// Tipo/endereço da última busca (mudou → busca de novo).
    fetched: Option<DataSourceKind>,
    /// Abas da planilha do Google (buscadas uma vez por planilha).
    tabs: Option<SheetTabs>,
}

#[derive(Default)]
struct HubShared {
    sources: Mutex<Vec<DataSourceConfig>>,
    states: Mutex<HashMap<u32, SourceState>>,
    version: AtomicU64,
}

impl HubShared {
    fn bump(&self) {
        self.version.fetch_add(1, Ordering::AcqRel);
    }
}

/// As fontes de dados configuradas e seus registros.
pub struct DataHub {
    shared: Arc<HubShared>,
    tx: Sender<u32>,
    _thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for DataHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DataHub")
            .field("version", &self.version())
            .finish_non_exhaustive()
    }
}

impl DataHub {
    pub fn start() -> Self {
        let shared = Arc::new(HubShared::default());
        let (tx, rx) = crossbeam_channel::unbounded();
        let thread_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("sintonia-dados".into())
            .spawn(move || run(&thread_shared, &rx))
            .map_err(|e| tracing::warn!("fontes de dados sem thread: {e}"))
            .ok();
        Self {
            shared,
            tx,
            _thread: thread,
        }
    }

    /// Troca a lista de fontes; as novas ou com endereço diferente são buscadas.
    pub fn set_sources(&self, sources: Vec<DataSourceConfig>) {
        let mut to_fetch = Vec::new();
        {
            let mut states = self.shared.states.lock();
            states.retain(|id, _| sources.iter().any(|s| s.id == *id));
            for s in &sources {
                let st = states.entry(s.id).or_default();
                if st.fetched.as_ref() != Some(&s.kind) {
                    to_fetch.push(s.id);
                }
            }
        }
        *self.shared.sources.lock() = sources;
        self.shared.bump();
        for id in to_fetch {
            let _ = self.tx.send(id);
        }
    }

    /// Busca agora (botão "Atualizar agora").
    pub fn refresh(&self, id: u32) {
        let _ = self.tx.send(id);
    }

    /// Muda sempre que algum registro ou estado muda (a UI só relê quando muda).
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Acquire)
    }

    pub fn status(&self, id: u32) -> Option<DataSourceStatus> {
        let states = self.shared.states.lock();
        let st = states.get(&id)?;
        Some(DataSourceStatus {
            records: Arc::clone(&st.records),
            selected_row: st.selected.min(st.records.rows.len().saturating_sub(1)),
            updated_ago_secs: st.updated.map(|t| t.elapsed().as_secs()),
            error: st.error.clone(),
            loading: st.loading,
            sheet_tabs: st.tabs.clone(),
        })
    }

    pub fn records(&self, id: u32) -> Option<Arc<Records>> {
        self.shared
            .states
            .lock()
            .get(&id)
            .map(|s| Arc::clone(&s.records))
    }

    /// Registros e a linha selecionada (para preencher os títulos).
    pub fn selected(&self, id: u32) -> Option<(Arc<Records>, usize)> {
        let states = self.shared.states.lock();
        let st = states.get(&id)?;
        let row = st.selected.min(st.records.rows.len().saturating_sub(1));
        Some((Arc::clone(&st.records), row))
    }

    /// Seleciona a linha `row` (clique na tabela).
    pub fn select_row(&self, id: u32, row: usize) {
        self.move_row(id, |_, _| row);
    }

    /// Próxima linha (volta à primeira depois da última).
    pub fn next_row(&self, id: u32) {
        self.move_row(id, |row, n| (row + 1) % n);
    }

    /// Linha anterior (vai para a última antes da primeira).
    pub fn prev_row(&self, id: u32) {
        self.move_row(id, |row, n| (row + n - 1) % n);
    }

    fn move_row(&self, id: u32, f: impl FnOnce(usize, usize) -> usize) {
        {
            let mut states = self.shared.states.lock();
            let Some(st) = states.get_mut(&id) else {
                return;
            };
            let n = st.records.rows.len();
            if n == 0 {
                return;
            }
            st.selected = f(st.selected.min(n - 1), n).min(n - 1);
            st.last_auto = Some(Instant::now());
        }
        self.shared.bump();
    }
}

fn run(shared: &HubShared, rx: &Receiver<u32>) {
    loop {
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(id) => fetch_one(shared, id),
            Err(RecvTimeoutError::Timeout) => {
                for id in due(shared) {
                    fetch_one(shared, id);
                }
                auto_next(shared);
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Fontes com atualização automática cujo prazo venceu (com erro, tenta a cada 30 s).
fn due(shared: &HubShared) -> Vec<u32> {
    let sources = shared.sources.lock().clone();
    let states = shared.states.lock();
    sources
        .iter()
        .filter(|s| s.refresh_secs > 0)
        .filter(|s| {
            let Some(st) = states.get(&s.id) else {
                return true;
            };
            let every = if st.error.is_some() {
                Duration::from_secs(u64::from(s.refresh_secs).max(30))
            } else {
                Duration::from_secs(u64::from(s.refresh_secs))
            };
            !st.loading && st.attempted.is_none_or(|t| t.elapsed() >= every)
        })
        .map(|s| s.id)
        .collect()
}

/// Fontes com "ir para a próxima linha a cada N s" ligado.
fn auto_next(shared: &HubShared) {
    let sources = shared.sources.lock().clone();
    let mut changed = false;
    {
        let mut states = shared.states.lock();
        for s in sources.iter().filter(|s| s.auto_next_secs > 0) {
            let Some(st) = states.get_mut(&s.id) else {
                continue;
            };
            let n = st.records.rows.len();
            let every = Duration::from_secs(u64::from(s.auto_next_secs));
            if n > 1 && st.last_auto.is_none_or(|t| t.elapsed() >= every) {
                if st.last_auto.is_some() {
                    st.selected = (st.selected + 1) % n;
                    changed = true;
                }
                st.last_auto = Some(Instant::now());
            }
        }
    }
    if changed {
        shared.bump();
    }
}

fn fetch_one(shared: &HubShared, id: u32) {
    let Some(config) = shared.sources.lock().iter().find(|s| s.id == id).cloned() else {
        return;
    };
    {
        let mut states = shared.states.lock();
        let st = states.entry(id).or_default();
        st.loading = true;
        st.attempted = Some(Instant::now());
    }
    shared.bump();
    let result = data::fetch(&config.kind);
    // Abas da planilha: só quando muda de planilha (a lista quase nunca muda).
    let sheet = match &config.kind {
        DataSourceKind::Csv { url, text, .. } if text.trim().is_empty() => google_sheet_id(url),
        _ => None,
    };
    let known = shared
        .states
        .lock()
        .get(&id)
        .and_then(|st| st.tabs.as_ref().map(|t| t.sheet.clone()));
    let tabs = match &sheet {
        Some(sheet) if known.as_ref() != Some(sheet) => {
            let url = match &config.kind {
                DataSourceKind::Csv { url, .. } => url.as_str(),
                _ => "",
            };
            let tabs = data::google_sheet_tabs(url).unwrap_or_else(|e| {
                tracing::info!(fonte = %config.name, "abas da planilha: {e}");
                Vec::new()
            });
            Some(Some(SheetTabs {
                sheet: sheet.clone(),
                tabs,
            }))
        }
        Some(_) => None,
        // Não é mais planilha do Google: esquece as abas.
        None => Some(None),
    };
    {
        let mut states = shared.states.lock();
        let st = states.entry(id).or_default();
        st.loading = false;
        st.fetched = Some(config.kind.clone());
        if let Some(tabs) = tabs {
            st.tabs = tabs;
        }
        match result {
            Ok(records) => {
                st.records = Arc::new(records);
                st.updated = Some(Instant::now());
                st.error = None;
            }
            Err(e) => {
                tracing::warn!(fonte = %config.name, "fonte de dados: {e}");
                st.error = Some(e);
            }
        }
    }
    shared.bump();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_csv_is_loaded_in_background() {
        let hub = DataHub::start();
        hub.set_sources(vec![DataSourceConfig {
            id: 7,
            name: "Entrevistados".into(),
            kind: DataSourceKind::Csv {
                url: String::new(),
                text: "nome,cargo\nAna,Secretária\n".into(),
                header: Default::default(),
            },
            refresh_secs: 0,
            auto_next_secs: 0,
        }]);
        let end = Instant::now() + Duration::from_secs(5);
        while hub.records(7).is_none_or(|r| r.rows.is_empty()) && Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
        let status = hub.status(7).expect("estado");
        assert_eq!(status.records.value(0, "nome"), Some("Ana"));
        assert!(status.error.is_none());
        assert!(status.updated_ago_secs.is_some());
        // Linha selecionada: anda e dá a volta.
        assert_eq!(hub.selected(7).map(|(_, r)| r), Some(0));
        hub.next_row(7);
        assert_eq!(hub.selected(7).map(|(_, r)| r), Some(0), "só uma linha");
        // Removida da lista: some.
        hub.set_sources(Vec::new());
        assert!(hub.status(7).is_none());
    }

    #[test]
    fn rows_move_and_auto_advance() {
        let hub = DataHub::start();
        hub.set_sources(vec![DataSourceConfig {
            id: 3,
            name: "Manchetes".into(),
            kind: DataSourceKind::Csv {
                url: String::new(),
                text: "titulo\nUm\nDois\nTres\n".into(),
                header: Default::default(),
            },
            refresh_secs: 0,
            auto_next_secs: 1,
        }]);
        let end = Instant::now() + Duration::from_secs(5);
        while hub.records(3).is_none_or(|r| r.rows.len() < 3) && Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
        hub.prev_row(3);
        assert_eq!(hub.selected(3).map(|(_, r)| r), Some(2));
        hub.select_row(3, 1);
        assert_eq!(hub.status(3).map(|s| s.selected_row), Some(1));
        // Avança sozinho em até ~2 s.
        let v = hub.version();
        let end = Instant::now() + Duration::from_secs(4);
        while hub.selected(3).map(|(_, r)| r) == Some(1) && Instant::now() < end {
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(hub.selected(3).map(|(_, r)| r), Some(2));
        assert!(hub.version() > v);
    }

    #[test]
    fn bad_source_reports_error() {
        let hub = DataHub::start();
        hub.set_sources(vec![DataSourceConfig {
            id: 1,
            name: "Quebrada".into(),
            kind: DataSourceKind::Json {
                url: "/nao/existe.json".into(),
                pointer: String::new(),
            },
            refresh_secs: 0,
            auto_next_secs: 0,
        }]);
        let end = Instant::now() + Duration::from_secs(5);
        while hub.status(1).and_then(|s| s.error).is_none() && Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            hub.status(1).and_then(|s| s.error).as_deref(),
            Some("arquivo não encontrado")
        );
    }
}

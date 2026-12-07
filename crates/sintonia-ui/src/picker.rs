//! Janelas de escolha de arquivos/pastas do sistema, fora da thread da interface.
//!
//! O diálogo do sistema é modal: aberto na thread da UI, ele congelava o Preview,
//! o Output e os medidores enquanto o operador escolhia o arquivo. Aqui ele roda
//! numa thread própria e a interface recolhe o resultado a cada quadro.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use sintonia_engine::core::preset::PRESET_EXTENSION;
use sintonia_engine::model_package::MODEL_EXTENSION;

/// Garante a extensão no fim do nome escolhido ("Culto" → "Culto.sintonia").
fn with_extension(path: PathBuf, ext: &str) -> PathBuf {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    {
        return path;
    }
    let mut s = path.into_os_string();
    s.push(format!(".{ext}"));
    PathBuf::from(s)
}

/// Um pedido de escolha em andamento (no máximo um por vez).
#[derive(Default)]
pub(crate) struct Picker {
    rx: Option<Receiver<Vec<PathBuf>>>,
}

impl Picker {
    /// Já existe uma janela de escolha aberta.
    pub(crate) fn busy(&self) -> bool {
        self.rx.is_some()
    }

    /// Escolha de vídeos, imagens e áudios.
    pub(crate) fn pick_media_files(&mut self, ctx: &egui::Context) {
        self.spawn(ctx, || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title("Adicionar Entrada")
                .add_filter("Vídeo, imagem e áudio", crate::platform::MEDIA_EXTENSIONS)
                .add_filter("Todos os arquivos", &["*"]);
            pollster::block_on(dialog.pick_files())
                .map(|files| files.iter().map(|f| f.path().to_path_buf()).collect())
                .unwrap_or_default()
        });
    }

    /// Escolha de uma imagem (camadas de imagem do Composer).
    pub(crate) fn pick_image(&mut self, ctx: &egui::Context) {
        self.spawn(ctx, || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title("Escolher imagem")
                .add_filter("Imagem", &["png", "jpg", "jpeg"])
                .add_filter("Todos os arquivos", &["*"]);
            pollster::block_on(dialog.pick_file())
                .map(|f| vec![f.path().to_path_buf()])
                .unwrap_or_default()
        });
    }

    /// Escolha de um preset para abrir.
    pub(crate) fn pick_preset(&mut self, ctx: &egui::Context, start: Option<PathBuf>) {
        self.spawn(ctx, move || {
            let mut dialog = rfd::AsyncFileDialog::new()
                .set_title("Abrir preset")
                .add_filter("Preset do Sintonia", &[PRESET_EXTENSION])
                .add_filter("Todos os arquivos", &["*"]);
            if let Some(dir) = start {
                dialog = dialog.set_directory(dir);
            }
            pollster::block_on(dialog.pick_file())
                .map(|f| vec![f.path().to_path_buf()])
                .unwrap_or_default()
        });
    }

    /// Onde salvar um preset (sempre com a extensão `.sintonia`).
    pub(crate) fn save_preset(&mut self, ctx: &egui::Context, start: PathBuf, name: String) {
        self.spawn(ctx, move || {
            // A pasta padrão (Documentos/Sintonia Stream/Presets) nasce aqui,
            // fora da thread da interface.
            let _ = std::fs::create_dir_all(&start);
            let dialog = rfd::AsyncFileDialog::new()
                .set_title("Salvar preset")
                .add_filter("Preset do Sintonia", &[PRESET_EXTENSION])
                .set_directory(start)
                .set_file_name(format!("{name}.{PRESET_EXTENSION}"));
            pollster::block_on(dialog.save_file())
                .map(|f| vec![with_extension(f.path().to_path_buf(), PRESET_EXTENSION)])
                .unwrap_or_default()
        });
    }

    /// Escolha de um arquivo de modelo do Composer para importar.
    pub(crate) fn pick_model(&mut self, ctx: &egui::Context) {
        self.spawn(ctx, || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title("Importar modelo do Composer")
                .add_filter("Modelo do Sintonia", &[MODEL_EXTENSION])
                .add_filter("Todos os arquivos", &["*"]);
            pollster::block_on(dialog.pick_file())
                .map(|f| vec![f.path().to_path_buf()])
                .unwrap_or_default()
        });
    }

    /// Onde salvar um modelo exportado (sempre com a extensão `.sintonia-modelo`).
    pub(crate) fn save_model(&mut self, ctx: &egui::Context, name: String) {
        self.spawn(ctx, move || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title("Exportar modelo do Composer")
                .add_filter("Modelo do Sintonia", &[MODEL_EXTENSION])
                .set_file_name(format!("{name}.{MODEL_EXTENSION}"));
            pollster::block_on(dialog.save_file())
                .map(|f| vec![with_extension(f.path().to_path_buf(), MODEL_EXTENSION)])
                .unwrap_or_default()
        });
    }

    /// Escolha de uma pasta.
    pub(crate) fn pick_folder(&mut self, ctx: &egui::Context, title: &str, start: &Path) {
        let title = title.to_owned();
        let start = start.to_path_buf();
        self.spawn(ctx, move || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title(title)
                .set_directory(start);
            pollster::block_on(dialog.pick_folder())
                .map(|f| vec![f.path().to_path_buf()])
                .unwrap_or_default()
        });
    }

    fn spawn(&mut self, ctx: &egui::Context, job: impl FnOnce() -> Vec<PathBuf> + Send + 'static) {
        if self.busy() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("sintonia-escolher-arquivo".into())
            .spawn(move || {
                let _ = tx.send(job());
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.rx = Some(rx),
            Err(e) => tracing::warn!("não foi possível abrir a janela de arquivos: {e}"),
        }
    }

    /// Resultado, quando a janela fechar (lista vazia = cancelado).
    pub(crate) fn take(&mut self) -> Option<Vec<PathBuf>> {
        let rx = self.rx.as_ref()?;
        match rx.try_recv() {
            Ok(paths) => {
                self.rx = None;
                Some(paths)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.rx = None;
                Some(Vec::new())
            }
        }
    }
}

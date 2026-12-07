//! Levar modelos do Composer para outro computador: um arquivo
//! `.sintonia-modelo` (TOML) com os modelos e as imagens que eles usam
//! embutidas, para o modelo abrir igual lá sem precisar copiar pastas.
//!
//! Faz E/S de disco: chame fora da thread da interface.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use sintonia_core::overlay::{OverlayModel, fields_in};

/// Extensão do arquivo de modelo.
pub const MODEL_EXTENSION: &str = "sintonia-modelo";

/// Versão do formato; um arquivo mais novo é recusado com uma mensagem clara.
const FORMAT_VERSION: u32 = 1;

/// Marca, no caminho da camada de imagem, de uma imagem que vai dentro do arquivo.
const PACKED: &str = "embutida:";

/// Imagem maior que isso não é embutida (protege contra arquivos gigantes).
const MAX_IMAGE_BYTES: u64 = 40 * 1024 * 1024;

/// O que deu errado ao exportar ou importar.
#[derive(Debug, thiserror::Error)]
pub enum PackageError {
    #[error("não foi possível ler \"{path}\": {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("não foi possível gravar \"{path}\": {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("o arquivo não é um modelo do Sintonia Stream ({0})")]
    Invalid(String),
    #[error(
        "o modelo foi feito numa versão mais nova do Sintonia Stream; atualize este computador"
    )]
    TooNew,
    #[error("o arquivo não tem nenhum modelo")]
    Empty,
}

#[derive(Debug, Serialize, Deserialize)]
struct Package {
    versao: u32,
    #[serde(default)]
    programa: String,
    #[serde(default)]
    modelos: Vec<OverlayModel>,
    #[serde(default)]
    imagens: Vec<PackedImage>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PackedImage {
    nome: String,
    /// Bytes do arquivo (PNG/JPG) em base64.
    dados: String,
}

/// Resultado de uma exportação.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Exported {
    pub models: usize,
    pub images: usize,
    /// Imagens que não estavam no disco (ou grandes demais): ficaram de fora e,
    /// no outro computador, a camada fica sem imagem até escolher outra.
    pub missing: Vec<PathBuf>,
}

/// Camada de imagem com um campo `{logo}` (o arquivo vem do título, não do modelo).
fn is_field(path: &Path) -> bool {
    path.to_str().is_some_and(|s| !fields_in(s).is_empty())
}

/// Nome que ainda não foi usado: "logo.png", "logo-2.png"…
fn unique_name(wanted: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(wanted) {
        return wanted.to_owned();
    }
    let path = Path::new(wanted);
    let stem = path
        .file_stem()
        .map_or_else(|| "imagem".to_owned(), |s| s.to_string_lossy().into_owned());
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| format!("{stem}-{n}{ext}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| wanted.to_owned())
}

/// Grava `models` num arquivo só, com as imagens das camadas dentro.
pub fn export_models(models: &[OverlayModel], path: &Path) -> Result<Exported, PackageError> {
    let mut out = models.to_vec();
    let mut packed: HashMap<PathBuf, String> = HashMap::new();
    let mut images: Vec<PackedImage> = Vec::new();
    let mut missing: Vec<PathBuf> = Vec::new();
    for layer in out.iter_mut().flat_map(|m| m.layers.iter_mut()) {
        let Some(image) = layer.image.clone() else {
            continue;
        };
        if is_field(&image) {
            continue;
        }
        if let Some(name) = packed.get(&image) {
            layer.image = Some(PathBuf::from(format!("{PACKED}{name}")));
            continue;
        }
        let bytes = fs::metadata(&image)
            .ok()
            .filter(|m| m.is_file() && m.len() <= MAX_IMAGE_BYTES)
            .and_then(|_| fs::read(&image).ok());
        let Some(bytes) = bytes else {
            if !missing.contains(&image) {
                missing.push(image);
            }
            continue;
        };
        let wanted = image.file_name().map_or_else(
            || "imagem.png".to_owned(),
            |n| n.to_string_lossy().into_owned(),
        );
        let name = unique_name(&wanted, |n| images.iter().any(|i| i.nome == n));
        images.push(PackedImage {
            nome: name.clone(),
            dados: STANDARD.encode(bytes),
        });
        layer.image = Some(PathBuf::from(format!("{PACKED}{name}")));
        packed.insert(image, name);
    }
    let package = Package {
        versao: FORMAT_VERSION,
        programa: format!("Sintonia Stream {}", env!("CARGO_PKG_VERSION")),
        modelos: out,
        imagens: images,
    };
    let text =
        toml::to_string_pretty(&package).map_err(|e| PackageError::Invalid(e.to_string()))?;
    fs::write(path, text).map_err(|source| PackageError::Write {
        path: path.to_owned(),
        source,
    })?;
    Ok(Exported {
        models: package.modelos.len(),
        images: package.imagens.len(),
        missing,
    })
}

/// Lê um arquivo de modelo. As imagens embutidas são gravadas em `images_dir`
/// (uma igual que já esteja lá é reaproveitada) e as camadas passam a apontar
/// para elas. Os ids dos modelos devolvidos são os do outro computador: quem
/// chama dá ids novos.
pub fn import_models(path: &Path, images_dir: &Path) -> Result<Vec<OverlayModel>, PackageError> {
    let text = fs::read_to_string(path).map_err(|source| PackageError::Read {
        path: path.to_owned(),
        source,
    })?;
    let package: Package =
        toml::from_str(&text).map_err(|e| PackageError::Invalid(e.message().to_owned()))?;
    if package.versao > FORMAT_VERSION {
        return Err(PackageError::TooNew);
    }
    if package.modelos.is_empty() {
        return Err(PackageError::Empty);
    }

    let mut saved: HashMap<String, PathBuf> = HashMap::new();
    if !package.imagens.is_empty() {
        fs::create_dir_all(images_dir).map_err(|source| PackageError::Write {
            path: images_dir.to_owned(),
            source,
        })?;
    }
    for image in &package.imagens {
        // Só o nome do arquivo: um "../../algo" no arquivo não sai da pasta.
        let Some(safe) = Path::new(&image.nome)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty() && n != "." && n != "..")
        else {
            continue;
        };
        let bytes = STANDARD
            .decode(image.dados.trim())
            .map_err(|e| PackageError::Invalid(format!("imagem \"{safe}\": {e}")))?;
        let same = |p: &Path| fs::read(p).is_ok_and(|b| b == bytes);
        let name = unique_name(&safe, |n| {
            let p = images_dir.join(n);
            p.exists() && !same(&p)
        });
        let target = images_dir.join(&name);
        if !target.exists() {
            fs::write(&target, &bytes).map_err(|source| PackageError::Write {
                path: target.clone(),
                source,
            })?;
        }
        saved.insert(image.nome.clone(), target);
    }

    let mut models = package.modelos;
    for layer in models.iter_mut().flat_map(|m| m.layers.iter_mut()) {
        let packed = layer
            .image
            .as_ref()
            .and_then(|p| p.to_str())
            .and_then(|s| s.strip_prefix(PACKED))
            .map(str::to_owned);
        if let Some(name) = packed {
            layer.image = saved.get(&name).cloned();
        }
    }
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sintonia_core::overlay::{LayerKind, OverlayLayer};

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sintonia-modelo-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("pasta");
        dir
    }

    fn model(id: u32, name: &str, images: &[Option<PathBuf>]) -> OverlayModel {
        OverlayModel {
            id,
            name: name.into(),
            group: "Jornal".into(),
            layers: images
                .iter()
                .enumerate()
                .map(|(i, img)| OverlayLayer {
                    image: img.clone(),
                    ..OverlayLayer::new(i as u32 + 1, LayerKind::Image)
                })
                .collect(),
            ..OverlayModel::default()
        }
    }

    #[test]
    fn a_model_with_images_opens_the_same_on_another_computer() {
        let here = temp_dir("aqui");
        let logo = here.join("logo.png");
        fs::write(&logo, b"png-de-mentira").expect("logo");
        let other = here.join("outra").join("logo.png");
        fs::create_dir_all(other.parent().expect("pasta")).expect("pasta");
        fs::write(&other, b"outro-png").expect("logo 2");
        let models = vec![
            model(
                3,
                "Terço inferior",
                &[
                    Some(logo.clone()),
                    Some(PathBuf::from("{foto}")),
                    Some(here.join("sumiu.png")),
                    None,
                ],
            ),
            model(7, "Placar", &[Some(logo.clone()), Some(other)]),
        ];
        let file = here.join(format!("Modelos.{MODEL_EXTENSION}"));
        let report = export_models(&models, &file).expect("exportar");
        assert_eq!((report.models, report.images), (2, 2));
        assert_eq!(report.missing, vec![here.join("sumiu.png")]);
        // O arquivo não carrega os caminhos deste computador.
        let text = fs::read_to_string(&file).expect("ler");
        assert!(!text.contains(logo.to_string_lossy().as_ref()), "{text}");

        // "Outro computador": outra pasta de imagens.
        let there = temp_dir("la");
        let imported = import_models(&file, &there).expect("importar");
        assert_eq!(imported.len(), 2);
        assert_eq!(imported[0].name, "Terço inferior");
        assert_eq!(imported[0].group, "Jornal");
        let l = &imported[0].layers;
        assert_eq!(l[0].image, Some(there.join("logo.png")));
        assert_eq!(
            fs::read(there.join("logo.png")).expect("logo"),
            b"png-de-mentira"
        );
        assert_eq!(l[1].image, Some(PathBuf::from("{foto}")));
        assert_eq!(l[2].image, Some(here.join("sumiu.png")));
        assert_eq!(l[3].image, None);
        // Mesmo nome, conteúdo diferente: não sobrescreve.
        let l = &imported[1].layers;
        assert_eq!(l[0].image, Some(there.join("logo.png")));
        assert_eq!(l[1].image, Some(there.join("logo-2.png")));
        assert_eq!(
            fs::read(there.join("logo-2.png")).expect("logo 2"),
            b"outro-png"
        );

        // Importar de novo reaproveita as imagens iguais.
        let again = import_models(&file, &there).expect("de novo");
        assert_eq!(again[1].layers[1].image, Some(there.join("logo-2.png")));
        assert!(!there.join("logo-3.png").exists());
        let _ = fs::remove_dir_all(here);
        let _ = fs::remove_dir_all(there);
    }

    #[test]
    fn bad_files_are_refused_with_a_clear_message() {
        let dir = temp_dir("ruim");
        let file = dir.join("x.sintonia-modelo");
        fs::write(&file, "isto não é toml = = =").expect("arquivo");
        assert!(matches!(
            import_models(&file, &dir),
            Err(PackageError::Invalid(_))
        ));
        fs::write(&file, "versao = 99\n[[modelos]]\nname = \"x\"\n").expect("arquivo");
        assert!(matches!(
            import_models(&file, &dir),
            Err(PackageError::TooNew)
        ));
        fs::write(&file, "versao = 1\n").expect("arquivo");
        assert!(matches!(
            import_models(&file, &dir),
            Err(PackageError::Empty)
        ));
        // Nome de imagem tentando sair da pasta: fica dentro dela.
        fs::write(
            &file,
            format!(
                "versao = 1\n[[modelos]]\nname = \"x\"\n[[modelos.layers]]\nimage = \"{PACKED}../../fora.png\"\n[[imagens]]\nnome = \"../../fora.png\"\ndados = \"{}\"\n",
                STANDARD.encode(b"x")
            ),
        )
        .expect("arquivo");
        let inside = dir.join("imagens");
        let models = import_models(&file, &inside).expect("importar");
        assert_eq!(models[0].layers[0].image, Some(inside.join("fora.png")));
        assert!(!dir.join("fora.png").exists());
        let _ = fs::remove_dir_all(dir);
    }
}

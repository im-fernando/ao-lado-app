//! A marca da empresa que cuida deste computador, para a janela de quem recebe.
//!
//! Vem da API pelo registro daqui. Quem entra não escolhe: senão serviria para se passar por outra
//! empresa. Fica guardada para aparecer também sem internet.

use crate::device;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brand {
    pub version: String,
    pub name: String,
    /// `#0024a8`
    pub color: String,
    /// PNG em base64.
    #[serde(default)]
    pub logo: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    computer: String,
    brand: Brand,
}

/// Fora da pasta do registro, que é fechada: a janela roda como a pessoa que está sentada lá.
pub fn default_path() -> PathBuf {
    let registry = device::default_path();
    let folder = registry.parent().unwrap_or(Path::new("."));
    folder.with_file_name("AoLadoMarca").join("marca.json")
}

fn read(path: &Path) -> Option<Stored> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

pub fn load(path: &Path) -> Option<Brand> {
    read(path).map(|stored| stored.brand)
}

/// Guarda a marca e lembra de qual computador ela é.
pub struct Shelf {
    path: PathBuf,
    held: Option<(String, String)>,
}

impl Shelf {
    pub fn new(path: PathBuf) -> Self {
        let held = read(&path).map(|s| (s.computer, s.brand.version));
        Self { path, held }
    }

    /// A versão que já está aqui; vazia, nenhuma. A de outro registro sai: é de outra empresa.
    pub fn version(&mut self, computer: &str) -> String {
        match &self.held {
            Some((owner, version)) if owner == computer => version.clone(),
            Some(_) => {
                if fs::remove_file(&self.path).is_ok() {
                    self.held = None;
                }
                String::new()
            }
            None => String::new(),
        }
    }

    pub fn keep(&mut self, computer: &str, brand: Brand) -> io::Result<()> {
        let version = brand.version.clone();
        let stored = Stored {
            computer: computer.to_owned(),
            brand,
        };
        device::replace(
            &self.path,
            &serde_json::to_vec(&stored)?,
            device::Readers::Everyone,
        )?;
        self.held = Some((computer.to_owned(), version));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brand(version: &str) -> Brand {
        Brand {
            version: version.into(),
            name: "JS System".into(),
            color: "#0024a8".into(),
            logo: None,
        }
    }

    #[test]
    fn guarda_e_esquece_quando_o_computador_muda_de_empresa() {
        let dir = std::env::temp_dir().join(format!("ao-lado-marca-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        let path = dir.join("marca.json");
        let mut shelf = Shelf::new(path.clone());
        assert_eq!(shelf.version("pc-1"), "");
        shelf.keep("pc-1", brand("v1")).unwrap();
        shelf.keep("pc-1", brand("v2")).unwrap();
        // O programa abriu de novo.
        let mut shelf = Shelf::new(path.clone());
        assert_eq!(shelf.version("pc-1"), "v2");
        assert_eq!(load(&path), Some(brand("v2")));
        assert_eq!(shelf.version("pc-2"), "");
        assert_eq!(load(&path), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn arquivo_estragado_e_o_mesmo_que_nao_ter() {
        let dir = std::env::temp_dir().join(format!("ao-lado-marca-ruim-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("marca.json");
        fs::write(&path, "{").unwrap();
        assert_eq!(load(&path), None);
        assert_eq!(Shelf::new(path).version("pc-1"), "");
        fs::remove_dir_all(dir).unwrap();
    }
}

//! Qual arquivo de registro está vivo. O mesmo programa grava num arquivo só ou em pastas de ano, mês
//! e dia, conforme a versão, e o que sobra do outro jeito fica no disco: vale o escrito por último.
//!
//! O número no nome do arquivo não serve: sem zero à esquerda, `20271111` é 1/1 às 11h, 11/1 à 1h ou
//! 1/11 à 1h.

use std::{
    cmp::Reverse,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Ano, mês e dia.
pub const LEVELS: usize = 3;
/// Relógio ou fuso corrigido para trás volta a escrever na pasta do dia anterior.
const DAYS: usize = 2;

/// Pergunta ao arquivo: a lista da pasta atrasa enquanto o programa o mantém aberto.
pub fn modified(path: &Path) -> Option<SystemTime> {
    let data = std::fs::metadata(path).ok().filter(|d| d.is_file())?;
    data.modified().ok()
}

pub fn latest(paths: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    paths
        .into_iter()
        .filter_map(|path| Some((modified(&path)?, path)))
        .max()
        .map(|(_, path)| path)
}

/// O arquivo vivo de uma pasta separada por ano, mês e dia.
pub fn newest(folder: &Path) -> Option<PathBuf> {
    let mut found = vec![];
    collect(folder, LEVELS, &mut found);
    latest(found)
}

fn collect(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let entries = entries.flatten();
    if depth == 0 {
        let mut files: Vec<_> = entries
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        files.sort_by(|a, b| b.cmp(a));
        // Na virada da hora a lista pode trocar a ordem dos dois últimos, e só deles.
        found.extend(latest(files.into_iter().take(2).map(|(_, path)| path)));
        return;
    }
    let mut folders: Vec<_> = entries
        .filter_map(|e| Some((e.file_name().to_str()?.parse::<u32>().ok()?, e.path())))
        .filter(|(_, path)| path.is_dir())
        .collect();
    folders.sort_by_key(|(number, _)| Reverse(*number));
    for (_, path) in folders {
        if found.len() >= DAYS {
            return;
        }
        collect(&path, depth - 1, found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn put(root: &Path, name: &str, at: u64) -> PathBuf {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create(&path).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(at))
            .unwrap();
        path
    }

    #[test]
    fn vale_o_escrito_por_ultimo_e_nao_o_nome() {
        let root = std::env::temp_dir().join(format!("ao-lado-vivo-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(newest(&root), None);
        // 1/1 às 9h e às 10h: em ordem alfabética o das 9h ganharia.
        put(&root, "2027/01/01/x_2027119.txt", 100);
        let ten = put(&root, "2027/01/01/x_20271110.txt", 200);
        put(&root, "2026/12/31/x_2026123123.txt", 50);
        put(&root, "antigo/01/01/x.txt", 900);
        // A pasta nasce antes do arquivo.
        std::fs::create_dir_all(root.join("2027/01/02")).unwrap();
        assert_eq!(newest(&root), Some(ten.clone()));
        // O fuso estava adiantado: o dia 2 tem um arquivo, e quem escreve agora é o dia 1.
        put(&root, "2027/01/02/x_2027120.txt", 150);
        assert_eq!(newest(&root), Some(ten));
        let eleventh = put(&root, "2027/01/11/x_20271111.txt", 300);
        assert_eq!(newest(&root), Some(eleventh.clone()));
        // 1/11 à 1h tem o mesmo nome que 11/1 à 1h.
        let november = put(&root, "2027/11/01/x_20271111.txt", 400);
        assert_eq!(newest(&root), Some(november.clone()));
        assert_eq!(latest([eleventh, november.clone()]), Some(november));
        std::fs::remove_dir_all(&root).ok();
    }
}

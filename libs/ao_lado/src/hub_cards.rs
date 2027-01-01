//! Os cartões de frentista que a EZTech deixou escritos neste computador. Só lê o arquivo: nada aqui
//! conversa com a automação nem abre programa do fabricante.
//!
//! O mesmo arquivo tem a senha de cada frentista. Por isso a ordem de lá não escolhe o arquivo nem o
//! campo: o que sai é só o que está em [`Card`].

use crate::files;
use serde::Serialize;
use std::{io::ErrorKind, path::Path, time::UNIX_EPOCH};

/// A cópia da configuração que o EZConfig e o EZExtract gravam. Pode ser antiga.
pub const FILE: &str = r"C:\EZForecourt\config.ini";
/// O de um posto tem uns 10 mil bytes.
const MAX_BYTES: u64 = 4 << 20;
const MAX_CARDS: usize = 500;
const UNREADABLE: &str = "Não deu para ler a cópia da configuração da automação.";

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Card {
    pub name: String,
    /// Nulo: sem cartão, ou um número que não é de cartão.
    pub tag: Option<String>,
    /// Nulo: o arquivo não diz. Os antigos não têm este campo.
    pub active: Option<bool>,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HubCards {
    /// Falso: este computador não tem o arquivo.
    pub found: bool,
    /// Milissegundos desde 1970.
    pub changed_at: Option<u64>,
    pub cards: Vec<Card>,
    /// Quantos tinham algo escrito que não é número de cartão.
    pub unread: usize,
}

pub fn look(file: &Path) -> Result<HubCards, String> {
    let failed = |_| UNREADABLE.to_owned();
    let data = match std::fs::metadata(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(HubCards::default()),
        data => data.map_err(failed)?,
    };
    if !data.is_file() || data.len() > MAX_BYTES {
        return Err(UNREADABLE.to_owned());
    }
    let text = files::plain(&std::fs::read(file).map_err(failed)?)?;
    let (cards, unread) = cards(&text);
    Ok(HubCards {
        found: true,
        changed_at: data
            .modified()
            .ok()
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
            .map(|since| since.as_millis() as u64),
        cards,
        unread,
    })
}

fn cards(text: &str) -> (Vec<Card>, usize) {
    let mut found: Vec<Card> = vec![];
    let mut unread = 0;
    let mut inside = false;
    for line in text.split(['\r', '\n']).map(str::trim) {
        if line.starts_with('[') {
            inside = is_attendant(line) && found.len() < MAX_CARDS;
            if inside {
                found.push(Card::default());
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| inside) else {
            continue;
        };
        let Some(card) = found.last_mut() else {
            continue;
        };
        let value = value.trim().trim_matches('"').trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "name" => {
                card.name = value.chars().filter(|c| !c.is_control()).take(60).collect();
            }
            "tag" => {
                card.tag = tag(value);
                unread += usize::from(card.tag.is_none() && !is_blank(value));
            }
            "enabled" => card.active = switch(value),
            _ => {}
        }
    }
    found.retain(|card| !card.name.is_empty() || card.tag.is_some());
    (found, unread)
}

/// `[Attendant01]`, e não outra seção que comece parecido.
fn is_attendant(line: &str) -> bool {
    line.strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .map(|name| name.trim().to_ascii_lowercase())
        .and_then(|name| name.strip_prefix("attendant").map(str::to_owned))
        .map_or(false, |number| {
            !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())
        })
}

fn is_blank(value: &str) -> bool {
    value.chars().all(|c| c == '0') || value.chars().all(|c| c.eq_ignore_ascii_case(&'f'))
}

fn tag(value: &str) -> Option<String> {
    let valid = value.len() == 8 && value.chars().all(|c| c.is_ascii_hexdigit());
    (valid && !is_blank(value)).then(|| value.to_ascii_uppercase())
}

fn switch(value: &str) -> Option<bool> {
    match value.to_lowercase().as_str() {
        "1" | "true" | "yes" | "sim" => Some(true),
        "0" | "false" | "no" | "não" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No molde do exemplo público da EZTech, com nomes inventados e acento do Windows antigo.
    const SAMPLE: &[u8] = b"[Server]\r\nName=Posto\r\nLicense=SEGREDO-0\r\n\r\n\
        [Attendant01]\r\nNumber=1\r\nName=Jo\xE3o Reis\r\nShortName=SEGREDO-1\r\n\
        Password=SEGREDO-2\r\nTag=3afe5700\r\nEnabled=1\r\n\r\n\
        [attendant02]\rName = Ana Lima\rPASSWORD = Tag=5E62ED02\rTag = 8A545400\rEnabled = 0\r\
        [Attendant03]\r\nName=Sem Cart\xE3o\r\nPassword=SEGREDO-3\r\nTag=00000000\r\n\
        [Attendant04]\r\nName=Torto\r\nPassword=\r\nTag=SEGREDO-4\r\nEnabled=7\r\n\
        [Attendant05]\r\nName=\r\nPassword=SEGREDO-5\r\nTag=\r\n\
        [AttendantGroup]\r\nName=SEGREDO-6\r\nTag=5E62ED07\r\n\
        [Pump01]\r\nName=SEGREDO-8\r\nTag=5E62ED09\r\nPassword=SEGREDO-9\r\n";

    fn save(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("ao-lado-hub-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(name);
        std::fs::write(&file, bytes).unwrap();
        file
    }

    #[test]
    fn so_nome_cartao_e_ligado_saem_e_a_senha_fica() {
        let found = look(&save("config.ini", SAMPLE)).unwrap();
        let card = |name: &str, tag: Option<&str>, active| Card {
            name: name.to_owned(),
            tag: tag.map(str::to_owned),
            active,
        };
        assert_eq!(
            found.cards,
            [
                card("João Reis", Some("3AFE5700"), Some(true)),
                card("Ana Lima", Some("8A545400"), Some(false)),
                card("Sem Cartão", None, None),
                card("Torto", None, None),
            ]
        );
        assert_eq!(found.unread, 1);
        assert!(found.found && found.changed_at.is_some());
        let sent = serde_json::to_value(&found).unwrap();
        let text = sent.to_string();
        // Nem a senha, nem o que se disfarça dela, nem o resto do arquivo.
        for secret in ["SEGREDO", "5E62ED", "assword", "icense", "ShortName"] {
            assert!(!text.contains(secret), "{secret}: {text}");
        }
        for card in sent["cards"].as_array().unwrap() {
            let keys: Vec<_> = card.as_object().unwrap().keys().collect();
            assert_eq!(keys, ["active", "name", "tag"]);
        }
    }

    #[test]
    fn sem_o_arquivo_nao_e_erro_e_ilegivel_nao_conta_o_que_tem_dentro() {
        let none = look(Path::new("/nao/existe/config.ini")).unwrap();
        assert_eq!(none, HubCards::default());
        let binary = look(&save("binario.ini", b"Password=SEGREDO\0")).unwrap_err();
        assert!(!binary.contains("SEGREDO"));
        let folder = save("x.ini", b"").parent().unwrap().to_owned();
        assert_eq!(look(&folder).unwrap_err(), UNREADABLE);
    }
}

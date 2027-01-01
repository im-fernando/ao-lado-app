//! Os arquivos de texto do posto: ver, mudar e guardar o de antes. Quem lê e grava é o serviço, que
//! alcança pastas que a pessoa sentada lá não alcança.

use serde::Serialize;
use std::{
    fmt::Write as _,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Maior que isto não é configuração, é registro, e para isso há o "Registro ao vivo".
const MAX_BYTES: u64 = 300_000;
/// Há pasta no webPosto com um arquivo por erro: listar tudo prenderia o computador.
const MAX_ENTRIES: usize = 1_000;
const LIST_LIMIT: Duration = Duration::from_secs(4);
const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
const BOM_16: &[u8] = &[0xFF, 0xFE];
/// O que o Windows-1252 põe de 0x80 a 0x9F. Zero: não usado.
const HIGH: [u16; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC,
    0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Group {
    pub title: String,
    pub paths: Vec<String>,
}

/// O que mais se abre num posto, para não precisar lembrar o endereço.
#[derive(Debug, Default, Serialize)]
pub struct Shortcuts {
    pub groups: Vec<Group>,
    pub folders: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub folder: bool,
    pub bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct Folder {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<Entry>,
    /// Tem mais do que coube.
    pub more: bool,
}

#[derive(Debug, Serialize)]
pub struct Text {
    pub path: String,
    pub text: String,
    /// Diz se alguém mudou o arquivo no meio.
    pub version: String,
    /// Dá para aplicar no banco sem reiniciar.
    pub database: bool,
}

#[derive(Debug, Serialize)]
pub struct Saved {
    pub version: String,
    pub backup: String,
    /// Gravou, mas o banco não releu.
    #[serde(rename = "applyError")]
    pub apply_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Utf8 { bom: bool },
    Utf16,
    Windows,
}

/// `C:\pasta\arquivo`. Endereço de rede fica de fora: o serviço se apresentaria ao outro
/// computador. Dois-pontos no meio é um arquivo escondido dentro de outro.
pub fn is_windows_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
        && !path[2..].contains([':', '*', '?', '"', '<', '>', '|', '\0'])
}

pub(crate) fn shown(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

/// O endereço de verdade, sem atalho no caminho. `private` é a pasta com a chave deste computador.
fn real(path: &str, private: &Path) -> Result<PathBuf, String> {
    let path = path.trim();
    let valid = if cfg!(windows) {
        is_windows_path(path)
    } else {
        path.starts_with('/')
    };
    if !valid {
        return Err(r"Escreva o endereço inteiro, como C:\Quality\Conf\PDV.ini.".to_owned());
    }
    let path = std::fs::canonicalize(path).map_err(|e| explain(&e))?;
    let private = std::fs::canonicalize(private).unwrap_or_else(|_| private.to_owned());
    if path.starts_with(private) {
        return Err("Esta pasta é do Ao Lado e não abre por aqui.".to_owned());
    }
    // Uma pasta ligada a outro computador.
    if cfg!(windows) && !is_windows_path(&shown(&path)) {
        return Err("Este endereço fica em outro computador.".to_owned());
    }
    Ok(path)
}

fn explain(error: &std::io::Error) -> String {
    // 32 e 33: outro programa está com o arquivo.
    if matches!(error.raw_os_error(), Some(32 | 33)) && cfg!(windows) {
        return "Outro programa está usando este arquivo.".to_owned();
    }
    match error.kind() {
        ErrorKind::NotFound => "Não achei este endereço no computador.".to_owned(),
        ErrorKind::PermissionDenied => "O Windows não deixa mexer neste arquivo.".to_owned(),
        _ => format!("O Windows recusou: {error}"),
    }
}

pub fn list(path: &str, private: &Path) -> Result<Folder, String> {
    let folder = real(path, private)?;
    let start = Instant::now();
    let mut entries = vec![];
    let mut more = false;
    for entry in std::fs::read_dir(&folder)
        .map_err(|e| explain(&e))?
        .flatten()
    {
        if entries.len() >= MAX_ENTRIES || start.elapsed() > LIST_LIMIT {
            more = true;
            break;
        }
        let Ok(data) = entry.metadata() else { continue };
        entries.push(Entry {
            name: entry.file_name().to_string_lossy().into_owned(),
            path: shown(&entry.path()),
            folder: data.is_dir(),
            bytes: if data.is_dir() { 0 } else { data.len() },
        });
    }
    entries.sort_by_key(|e| (!e.folder, e.name.to_lowercase()));
    Ok(Folder {
        path: shown(&folder),
        parent: folder.parent().map(shown),
        entries,
        more,
    })
}

fn load(path: &Path) -> Result<Vec<u8>, String> {
    let data = std::fs::metadata(path).map_err(|e| explain(&e))?;
    if !data.is_file() {
        return Err("Isto é uma pasta, não um arquivo.".to_owned());
    }
    if data.len() > MAX_BYTES {
        return Err("Este arquivo é grande demais para editar aqui.".to_owned());
    }
    std::fs::read(path).map_err(|e| explain(&e))
}

fn decode(bytes: &[u8]) -> Result<(String, Encoding), String> {
    let not_text = || "Este arquivo não é de texto.".to_owned();
    if let Some(rest) = bytes.strip_prefix(BOM_16) {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let text = String::from_utf16(&units).map_err(|_| not_text())?;
        return if rest.len() % 2 == 0 {
            Ok((text, Encoding::Utf16))
        } else {
            Err(not_text())
        };
    }
    if bytes.contains(&0) {
        return Err(not_text());
    }
    let (rest, bom) = bytes
        .strip_prefix(BOM)
        .map_or((bytes, false), |rest| (rest, true));
    if let Ok(text) = std::str::from_utf8(rest) {
        return Ok((text.to_owned(), Encoding::Utf8 { bom }));
    }
    let text = bytes
        .iter()
        .map(|byte| match byte {
            0x80..=0x9F => match HIGH[usize::from(byte - 0x80)] {
                // Sem letra nesta posição: volta igual, pelo mesmo número.
                0 => char::from(*byte),
                code => char::from_u32(u32::from(code)).unwrap_or('?'),
            },
            _ => char::from(*byte),
        })
        .collect();
    Ok((text, Encoding::Windows))
}

/// Só o texto, para quem lê e nunca grava.
pub(crate) fn plain(bytes: &[u8]) -> Result<String, String> {
    decode(bytes).map(|(text, _)| text)
}

fn encode(text: &str, encoding: Encoding) -> Result<Vec<u8>, String> {
    match encoding {
        Encoding::Utf8 { bom } => {
            let mut out = if bom { BOM.to_vec() } else { vec![] };
            out.extend_from_slice(text.as_bytes());
            Ok(out)
        }
        Encoding::Utf16 => Ok(BOM_16
            .iter()
            .copied()
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect()),
        Encoding::Windows => text
            .chars()
            .map(|c| {
                let code = c as u32;
                HIGH.iter()
                    .position(|high| *high != 0 && u32::from(*high) == code)
                    .map(|at| at as u8 + 0x80)
                    .or_else(|| u8::try_from(code).ok())
                    .ok_or_else(|| {
                        format!("Este arquivo não aceita o caractere {c}. Nada foi mudado.")
                    })
            })
            .collect(),
    }
}

/// Programa antigo lê `.ini` como Windows-1252: sem acento nenhum hoje, não há como saber pelo texto.
fn encoding_to_save(path: &Path, bytes: &[u8], found: Encoding) -> Encoding {
    let old = path.extension().map_or(false, |e| {
        ["ini", "bat", "cmd"]
            .iter()
            .any(|k| e.eq_ignore_ascii_case(k))
    });
    if old && found == (Encoding::Utf8 { bom: false }) && bytes.is_ascii() {
        Encoding::Windows
    } else {
        found
    }
}

/// Cada linha que já existia fica com o fim que tinha; a nova usa o da maioria.
fn with_line_ends(before: &str, after: &str) -> String {
    let after = after.replace("\r\n", "\n");
    let crlf = before.matches("\r\n").count();
    let lone = before.matches('\n').count() - crlf;
    if crlf == 0 {
        return after;
    }
    if lone == 0 {
        return after.replace('\n', "\r\n");
    }
    let usual = if crlf >= lone { "\r\n" } else { "\n" };
    // Arquivo misturado: casa as linhas iguais do começo e do fim.
    let old: Vec<&str> = before.split_inclusive('\n').collect();
    let new: Vec<&str> = after.split_inclusive('\n').collect();
    let bare = |line: &str| line.trim_end_matches(['\r', '\n']).to_owned();
    let same = |a: &&str, b: &&str| bare(a) == bare(b);
    let head = old.iter().zip(&new).take_while(|(a, b)| same(a, b)).count();
    let room = old.len().min(new.len()) - head;
    let tail = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(room)
        .take_while(|(a, b)| same(a, b))
        .count();
    new.iter()
        .enumerate()
        .map(|(i, line)| {
            let twin = if i < head {
                Some(old[i])
            } else if i >= new.len() - tail {
                Some(old[old.len() - (new.len() - i)])
            } else {
                None
            };
            let end = match twin {
                _ if !line.ends_with('\n') => "",
                Some(old) if old.ends_with("\r\n") => "\r\n",
                Some(old) if old.ends_with('\n') => "\n",
                _ => usual,
            };
            bare(line) + end
        })
        .collect()
}

fn version(bytes: &[u8]) -> String {
    let hash = ring::digest::digest(&ring::digest::SHA256, bytes);
    hash.as_ref()
        .iter()
        .take(16)
        .fold(String::new(), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

pub fn read(path: &str, private: &Path) -> Result<Text, String> {
    let file = real(path, private)?;
    let bytes = load(&file)?;
    let (text, _) = decode(&bytes)?;
    Ok(Text {
        path: shown(&file),
        text: text.replace("\r\n", "\n"),
        version: version(&bytes),
        database: false,
    })
}

/// Grava por cima, e não troca o arquivo: um arquivo novo perderia as permissões do antigo.
/// `stamp` entra no nome da cópia. `Err`: o arquivo está como era.
pub fn write(
    path: &str,
    text: &str,
    read_version: &str,
    stamp: &str,
    private: &Path,
) -> Result<Saved, String> {
    if stamp.is_empty() || !stamp.chars().all(|c| c.is_ascii_digit() || c == '-') {
        return Err("Data da cópia inválida.".to_owned());
    }
    let file = real(path, private)?;
    let bytes = load(&file)?;
    if version(&bytes) != read_version {
        return Err(
            "O arquivo mudou no computador depois que você abriu. Leia de novo antes de salvar."
                .to_owned(),
        );
    }
    let (before, found) = decode(&bytes)?;
    let new = encode(
        &with_line_ends(&before, text),
        encoding_to_save(&file, &bytes, found),
    )?;
    if new.len() as u64 > MAX_BYTES {
        return Err("O texto ficou grande demais. Nada foi mudado.".to_owned());
    }
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(format!(".antes-{stamp}"));
    let backup = file.with_file_name(name);
    std::fs::write(&backup, &bytes)
        .map_err(|e| format!("Não deu para guardar a cópia. {}", explain(&e)))?;
    if let Err(error) = std::fs::write(&file, &new) {
        // Parou no meio: volta o que era. Se nem abriu, não havia o que voltar.
        let intact = std::fs::read(&file).map_or(false, |now| now == bytes)
            || std::fs::write(&file, &bytes).is_ok();
        return Err(if intact {
            std::fs::remove_file(&backup).ok();
            format!("Nada foi mudado. {}", explain(&error))
        } else {
            format!(
                "O arquivo pode ter ficado pela metade. O de antes está em {}.",
                shown(&backup)
            )
        });
    }
    Ok(Saved {
        version: version(&new),
        backup: shown(&backup),
        apply_error: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("ao-lado-files-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(folder.join("chave")).unwrap();
        std::fs::canonicalize(folder).unwrap()
    }

    fn save(file: &Path, text: &str) -> Result<Saved, String> {
        let private = file.with_file_name("chave");
        let path = file.to_str().unwrap();
        let now = read(path, &private).unwrap().version;
        write(path, text, &now, "20261231-1500", &private)
    }

    #[test]
    fn muda_so_o_que_foi_mudado_e_guarda_o_de_antes() {
        let file = folder("igual").join("PDV.ini");
        // "Posto São José" em Windows-1252, com o fim de linha do Windows.
        let old = b"[PDV]\r\nNOME=Posto S\xE3o Jos\xE9 \x96 1\r\nIP=10.0.0.1\r\n";
        std::fs::write(&file, old).unwrap();
        let private = file.with_file_name("chave");
        let text = read(file.to_str().unwrap(), &private).unwrap().text;
        assert_eq!(text, "[PDV]\nNOME=Posto São José – 1\nIP=10.0.0.1\n");
        let saved = save(&file, &text.replace("10.0.0.1", "10.0.0.2")).unwrap();
        assert_eq!(
            std::fs::read(&file).unwrap(),
            b"[PDV]\r\nNOME=Posto S\xE3o Jos\xE9 \x96 1\r\nIP=10.0.0.2\r\n"
        );
        assert_eq!(std::fs::read(&saved.backup).unwrap(), old);
        assert!(saved.backup.ends_with("PDV.ini.antes-20261231-1500"));
        assert!(save(&file, "NOME=日本").unwrap_err().contains("não aceita"));
    }

    #[test]
    fn salvar_sem_mudar_devolve_os_mesmos_bytes() {
        let every: Vec<u8> = (1..=255).collect();
        for (name, bytes) in [
            ("a.conf", every),
            ("b.conf", "ação\nfim".as_bytes().to_vec()),
            ("c.txt", [BOM, "ação\r\n".as_bytes()].concat()),
            ("d.txt", encode("ação\r\n", Encoding::Utf16).unwrap()),
            ("e.conf", b"um\r\ndois\ntres\r\n\r\nfim".to_vec()),
            ("f.conf", vec![]),
        ] {
            let file = folder("bytes").join(name);
            std::fs::write(&file, &bytes).unwrap();
            let private = file.with_file_name("chave");
            let text = read(file.to_str().unwrap(), &private).unwrap().text;
            save(&file, &text).unwrap();
            assert_eq!(std::fs::read(&file).unwrap(), bytes, "{name}");
        }
    }

    #[test]
    fn arquivo_misturado_so_muda_a_linha_mexida() {
        let before = "a\r\nb\nc\r\nd\n";
        assert_eq!(
            with_line_ends(before, "a\nX\nY\nc\nd\n"),
            "a\r\nX\r\nY\r\nc\r\nd\n"
        );
    }

    #[test]
    fn acento_novo_em_ini_sai_como_o_windows_antigo_le() {
        let file = folder("ini").join("PDV.ini");
        std::fs::write(&file, "NOME=X\r\n").unwrap();
        save(&file, "NOME=São\n").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"NOME=S\xE3o\r\n");
    }

    #[test]
    fn quem_mexeu_no_meio_nao_perde_nada() {
        let file = folder("meio").join("pg_hba.conf");
        std::fs::write(&file, "host all\n").unwrap();
        let private = file.with_file_name("chave");
        let path = file.to_str().unwrap();
        let old = read(path, &private).unwrap().version;
        std::fs::write(&file, "outro\n").unwrap();
        let error = write(path, "meu\n", &old, "20261231-1500", &private).unwrap_err();
        assert!(error.contains("Leia de novo"));
        assert_eq!(std::fs::read(&file).unwrap(), b"outro\n");
        assert!(write(path, "x", &old, r"..\x", &private).is_err());
    }

    #[test]
    fn recusa_o_que_nao_e_texto_e_a_pasta_da_chave() {
        let root = folder("recusa");
        let private = root.join("chave");
        let open = |path: &Path| read(path.to_str().unwrap(), &private).unwrap_err();
        std::fs::write(root.join("a.exe"), b"MZ\0\0").unwrap();
        assert!(open(&root.join("a.exe")).contains("não é de texto"));
        std::fs::write(root.join("g.log"), vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        assert!(open(&root.join("g.log")).contains("grande demais"));
        assert!(open(&root).contains("pasta"));
        assert!(open(&root.join("nada")).contains("Não achei"));
        std::fs::write(private.join("device.json"), "{}").unwrap();
        assert!(open(&private.join("device.json")).contains("do Ao Lado"));
        assert!(open(&private.join("../chave/device.json")).contains("do Ao Lado"));
        assert!(list(private.to_str().unwrap(), &private).is_err());
        assert!(read("PDV.ini", &private).unwrap_err().contains("inteiro"));
    }

    #[test]
    fn lista_pastas_antes_e_diz_quando_nao_coube() {
        let root = folder("lista");
        std::fs::write(root.join("Zeta.ini"), "x").unwrap();
        std::fs::write(root.join("alfa.ini"), "xy").unwrap();
        let found = list(root.to_str().unwrap(), Path::new("/nada")).unwrap();
        let names: Vec<_> = found.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["chave", "alfa.ini", "Zeta.ini"]);
        assert_eq!((found.entries[1].bytes, found.more), (2, false));
        for i in 0..=MAX_ENTRIES {
            std::fs::write(root.join(format!("{i}.txt")), "").unwrap();
        }
        assert!(
            list(root.to_str().unwrap(), Path::new("/nada"))
                .unwrap()
                .more
        );
    }

    #[test]
    fn so_endereco_deste_computador() {
        for good in [r"C:\", r"C:\Quality\Conf\PDV.ini", "d:/x.txt"] {
            assert!(is_windows_path(good), "{good}");
        }
        for bad in [
            r"\\servidor\c$\x.ini",
            r"\\?\C:\x",
            r"\\.\PhysicalDrive0",
            "C:x.ini",
            r"C:\x.txt:escondido",
            "é:\\x",
            "",
        ] {
            assert!(!is_windows_path(bad), "{bad}");
        }
    }
}

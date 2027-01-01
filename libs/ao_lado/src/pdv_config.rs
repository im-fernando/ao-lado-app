//! `C:\Quality\Conf\PDV.ini`: que PDV é este, e onde está o banco. No servidor é `localhost`; no
//! auxiliar, o IP do servidor. A senha do banco mora no mesmo arquivo, e não sai dele.

use serde::Serialize;
use std::{
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::Path,
    time::Duration,
};

const SECTION: &[u8] = b"[BANCO DE DADOS]";
const DATABASE_PORT: u16 = 5432;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PdvConfig {
    pub number: String,
    /// `localhost` ou o IP do servidor.
    pub server: String,
    /// A do programa do caixa, mesmo com ele fechado. Não vem deste arquivo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// Em bytes: o arquivo é do Windows antigo, e regravar como UTF-8 estragaria os acentos.
struct Line<'a> {
    whole: &'a [u8],
    key: Vec<u8>,
    value: &'a [u8],
    in_database: bool,
}

fn lines(bytes: &[u8]) -> impl Iterator<Item = Line<'_>> {
    let mut in_database = false;
    bytes.split_inclusive(|b| *b == b'\n').map(move |whole| {
        let text = trim(whole);
        if text.first() == Some(&b'[') {
            in_database = text.eq_ignore_ascii_case(SECTION);
        }
        let mut pieces = text.splitn(2, |b| *b == b'=');
        let key = trim(pieces.next().unwrap_or_default()).to_ascii_uppercase();
        Line {
            whole,
            key,
            value: trim(pieces.next().unwrap_or_default()),
            in_database,
        }
    })
}

fn trim(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|b| !b.is_ascii_whitespace());
    let end = bytes.iter().rposition(|b| !b.is_ascii_whitespace());
    start
        .zip(end)
        .map_or(&[], |(start, end)| &bytes[start..=end])
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).chars().take(60).collect()
}

pub fn read(file: &Path) -> Option<PdvConfig> {
    let bytes = std::fs::read(file).ok()?;
    let mut number = None;
    let mut server = None;
    for line in lines(&bytes) {
        match line.key.as_slice() {
            b"PDV" if !line.in_database => number = Some(text(line.value)),
            b"IP" if line.in_database => server = Some(text(line.value)),
            _ => {}
        }
    }
    Some(PdvConfig {
        number: number.unwrap_or_default(),
        server: server.filter(|s| !s.is_empty())?,
        version: None,
    })
}

/// O arquivo com outro IP, e o resto igual, byte a byte.
fn with_server(bytes: &[u8], server: Ipv4Addr) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len() + 16);
    let mut changed = 0;
    for line in lines(bytes) {
        if line.in_database && line.key == b"IP" {
            let end = line.whole.len()
                - line
                    .whole
                    .iter()
                    .rev()
                    .take_while(|b| b.is_ascii_whitespace())
                    .count();
            out.extend_from_slice(format!("IP={server}").as_bytes());
            out.extend_from_slice(&line.whole[end..]);
            changed += 1;
        } else {
            out.extend_from_slice(line.whole);
        }
    }
    (changed == 1).then_some(out)
}

/// Troca o servidor deste PDV auxiliar. `Err` é a frase que a pessoa vai ler, e nada mudou.
pub fn point_to(file: &Path, server: &str) -> Result<String, String> {
    let server: Ipv4Addr = server
        .parse()
        .map_err(|_| "Este IP não existe.".to_owned())?;
    if !server.is_private() {
        return Err("O servidor precisa ser da rede do posto.".to_owned());
    }
    let now = read(file).ok_or("Não achei o PDV.ini deste computador.")?;
    if now
        .server
        .parse::<Ipv4Addr>()
        .map_or(true, |ip| ip.is_loopback())
    {
        return Err("Este computador é o próprio servidor.".to_owned());
    }
    // Antes de mexer: trocar um IP errado por outro errado não ajuda ninguém.
    let there = SocketAddr::from((server, DATABASE_PORT));
    if TcpStream::connect_timeout(&there, Duration::from_secs(4)).is_err() {
        return Err(format!(
            "O banco não respondeu em {server}, na porta {DATABASE_PORT}. Nada foi mudado."
        ));
    }
    replace(file, server)?;
    Ok(format!(
        "O PDV {} agora aponta para {server}. Era {}. Feche e abra o PDV para valer.",
        now.number, now.server
    ))
}

fn replace(file: &Path, server: Ipv4Addr) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("Não deu para gravar o PDV.ini: {e}");
    let bytes = std::fs::read(file).map_err(failed)?;
    let new = with_server(&bytes, server).ok_or("O PDV.ini não está no formato esperado.")?;
    std::fs::copy(file, file.with_extension("ini.antes")).map_err(failed)?;
    // Grava ao lado e troca de uma vez: faltar luz no meio não deixa o PDV sem configuração.
    let draft = file.with_extension("ini.novo");
    std::fs::write(&draft, new).map_err(failed)?;
    std::fs::rename(&draft, file).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Como no manual da Quality, com o Ç e o Ã do Windows antigo.
    const FILE: &[u8] = b"[CONFIGURA\xc7\xc3O]\r\nPDV=2\r\nATUALIZA=SIM\r\n[ECF]\r\nIP=nada\r\n[REDE]\r\nENTRALOCAL=N\xc3O\r\n\r\n[BANCO DE DADOS]\r\nUSA_PG=True\r\nIP=192.168.10.139\r\nNOME_BASE=posto\r\nSENHA=123456\r\n";

    fn file(name: &str) -> std::path::PathBuf {
        let folder =
            std::env::temp_dir().join(format!("ao-lado-pdv-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("PDV.ini");
        std::fs::write(&file, FILE).unwrap();
        file
    }

    #[test]
    fn le_o_pdv_e_o_servidor_e_deixa_a_senha_la() {
        let config = read(&file("le")).unwrap();
        assert_eq!(
            (config.number.as_str(), config.server.as_str()),
            ("2", "192.168.10.139")
        );
        assert!(!serde_json::to_string(&config).unwrap().contains("123456"));
        assert_eq!(read(Path::new("/nao/existe")), None);
    }

    #[test]
    fn troca_so_o_ip_e_guarda_o_de_antes() {
        let file = file("troca");
        replace(&file, Ipv4Addr::new(192, 168, 1, 50)).unwrap();
        let new = std::fs::read(&file).unwrap();
        let expected: Vec<u8> = {
            let at = FILE
                .windows(14)
                .position(|w| w == b"192.168.10.139")
                .unwrap();
            [&FILE[..at], b"192.168.1.50", &FILE[at + 14..]].concat()
        };
        assert_eq!(new, expected);
        assert_eq!(
            std::fs::read(file.with_extension("ini.antes")).unwrap(),
            FILE
        );
    }

    #[test]
    fn nao_mexe_quando_nao_tem_certeza() {
        let server = Ipv4Addr::new(192, 168, 1, 50);
        assert_eq!(with_server(b"[BANCO DE DADOS]\nSENHA=1\n", server), None);
        assert_eq!(with_server(b"[BANCO DE DADOS]\nIP=a\nIP=b\n", server), None);
        let file = file("recusa");
        for wrong in ["abc", "8.8.8.8", "192.168.1.300", "192.168.1.5; del"] {
            assert!(point_to(&file, wrong).is_err(), "{wrong}");
        }
        std::fs::write(&file, b"[BANCO DE DADOS]\nIP=localhost\n").unwrap();
        assert!(point_to(&file, "192.168.1.50")
            .unwrap_err()
            .contains("servidor"));
    }
}

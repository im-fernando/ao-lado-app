//! Trocar este programa por uma versão mais nova, sem ninguém ir até o computador.
//!
//! O programa roda como sistema: quem manda uma atualização manda em tudo aqui. Por isso o servidor
//! só entrega. Quem autoriza é a assinatura, feita fora dele, com uma chave que ele não tem.

use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{
    digest::{Context, SHA256},
    signature::{UnparsedPublicKey, ED25519},
};
use serde::Deserialize;
use std::{
    fmt::Write as _,
    io::{Read, Write},
    path::Path,
    time::{Duration, Instant},
};

/// A outra metade fica com quem publica, fora do servidor e do GitHub.
const PUBLIC_KEY: &str = "keVn1NP3FDP7DA9R66qdW8pp81SExOx+PZ2jo8ldIO4=";
const PLATFORM: &str = "windows-x86_64";
const MAX_SIZE: u64 = 200 * 1024 * 1024;
const RETRY: Duration = Duration::from_secs(60 * 60);
const ATTEMPTS: u32 = 3;

/// O que o servidor oferece.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Offer {
    pub build: u64,
    pub size: u64,
    pub sha256: String,
    pub signature: String,
}

/// O que a assinatura cobre. Mudar aqui é mudar também em quem assina.
pub fn signed_text(offer: &Offer) -> String {
    format!(
        "ao-lado-update-v1\n{PLATFORM}\n{}\n{}\n{}",
        offer.build, offer.size, offer.sha256
    )
}

fn check(offer: &Offer, current: u64, public_key: &str) -> Result<(), String> {
    // Versão velha assinada continua assinada: sem isto daria para voltar a um defeito conhecido.
    if offer.build <= current {
        return Err("A versão oferecida não é mais nova.".to_owned());
    }
    let hex = offer.sha256.len() == 64
        && offer
            .sha256
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !hex || offer.size == 0 || offer.size > MAX_SIZE {
        return Err("A atualização veio incompleta.".to_owned());
    }
    let decode = |text: &str| STANDARD.decode(text).unwrap_or_default();
    UnparsedPublicKey::new(&ED25519, decode(public_key))
        .verify(signed_text(offer).as_bytes(), &decode(&offer.signature))
        .map_err(|_| "A atualização não tem a nossa assinatura.".to_owned())
}

/// Grava o que chega e confere tamanho e conteúdo. Não bateu, não fica arquivo.
pub fn save(offer: &Offer, from: &mut impl Read, to: &Path) -> Result<(), String> {
    let result = copy(offer, from, to);
    if result.is_err() {
        let _ = std::fs::remove_file(to);
    }
    result
}

fn copy(offer: &Offer, from: &mut impl Read, to: &Path) -> Result<(), String> {
    let told = |e: std::io::Error| format!("Não deu para baixar a atualização: {e}");
    let mut file = std::fs::File::create(to).map_err(told)?;
    let mut hash = Context::new(&SHA256);
    let mut size = 0;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = from.read(&mut buffer).map_err(told)?;
        if read == 0 {
            break;
        }
        size += read as u64;
        if size > offer.size {
            return Err("A atualização veio maior do que devia.".to_owned());
        }
        hash.update(&buffer[..read]);
        file.write_all(&buffer[..read]).map_err(told)?;
    }
    file.sync_all().map_err(told)?;
    if size != offer.size || hex(hash.finish().as_ref()) != offer.sha256 {
        return Err("A atualização chegou corrompida.".to_owned());
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// O sistema por baixo.
pub trait Installer {
    /// O número desta versão. Zero é programa feito à mão, que não se atualiza.
    fn build(&self) -> u64;
    /// Ninguém usando este computador à distância, nem usando este para entrar em outro.
    fn idle(&self) -> bool;
    /// Baixa, confere e manda instalar. Deu certo, este processo é encerrado logo depois.
    fn install(&mut self, api: &str, authorization: &str, offer: &Offer) -> Result<(), String>;
}

pub struct Updates {
    installer: Box<dyn Installer>,
    failed: Option<(u64, u32, Instant)>,
    error: Option<String>,
    public_key: String,
}

impl Updates {
    pub fn new(installer: Box<dyn Installer>) -> Self {
        Self {
            installer,
            failed: None,
            error: None,
            public_key: PUBLIC_KEY.to_owned(),
        }
    }

    pub fn build(&self) -> Option<u64> {
        Some(self.installer.build()).filter(|build| *build > 0)
    }

    /// O último erro, para a pessoa que cuida dos computadores ver.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn offered(&mut self, api: &str, authorization: &str, offer: &Offer, now: Instant) {
        let tried = match self.failed {
            Some((build, times, at)) if build == offer.build => {
                if times >= ATTEMPTS || now.duration_since(at) < RETRY {
                    return;
                }
                times
            }
            _ => 0,
        };
        if self.build().is_none() || !self.installer.idle() {
            return;
        }
        let result = check(offer, self.installer.build(), &self.public_key)
            .and_then(|()| self.installer.install(api, authorization, offer));
        // Dando certo o processo morre em segundos. Continuar vivo é a instalação não ter pegado.
        self.failed = Some((offer.build, tried + 1, now));
        self.error = result.err();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair},
    };
    use std::{cell::RefCell, rc::Rc};

    fn keys() -> (Ed25519KeyPair, String) {
        let seed = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(seed.as_ref()).unwrap();
        let public = STANDARD.encode(pair.public_key().as_ref());
        (pair, public)
    }

    fn offer(pair: &Ed25519KeyPair, build: u64, content: &[u8]) -> Offer {
        let hash = ring::digest::digest(&SHA256, content);
        let mut offer = Offer {
            build,
            size: content.len() as u64,
            sha256: hex(hash.as_ref()),
            signature: String::new(),
        };
        offer.signature = STANDARD.encode(pair.sign(signed_text(&offer).as_bytes()).as_ref());
        offer
    }

    #[test]
    fn so_aceita_mais_nova_e_com_a_nossa_assinatura() {
        let (pair, public) = keys();
        let good = offer(&pair, 12, b"programa");
        assert_eq!(check(&good, 11, &public), Ok(()));
        assert!(check(&good, 12, &public).unwrap_err().contains("mais nova"));
        let (other, _) = keys();
        assert!(check(&offer(&other, 12, b"programa"), 11, &public).is_err());
        for change in [
            Offer {
                build: 13,
                ..good.clone()
            },
            Offer {
                size: 9,
                ..good.clone()
            },
            Offer {
                sha256: "0".repeat(64),
                ..good.clone()
            },
            Offer {
                signature: String::new(),
                ..good.clone()
            },
        ] {
            assert!(check(&change, 11, &public).is_err(), "{change:?}");
        }
        assert_eq!(STANDARD.decode(PUBLIC_KEY).unwrap().len(), 32);
    }

    /// Feita pelo `scripts/publicar-versao.mjs`, com a chave de verdade: prova que os dois lados
    /// montam o mesmo texto. É a versão 1, que nenhum programa aceita por ser velha.
    #[test]
    fn confere_o_que_o_publicador_assina() {
        let (pair, _) = keys();
        let published = Offer {
            signature: "lLvgLNnGyrhatizRAqUv7cDcr2WA+takbPhbv4cZS06MOEI17fEnje2qT2IYDIaSYHjBq9QI7Z1yM3i75WEqDg==".into(),
            ..offer(&pair, 1, b"programa")
        };
        assert_eq!(check(&published, 0, PUBLIC_KEY), Ok(()));
    }

    #[test]
    fn arquivo_trocado_ou_pela_metade_nao_fica() {
        let (pair, _) = keys();
        let good = offer(&pair, 2, b"programa");
        let to = std::env::temp_dir().join(format!("ao-lado-u-{}", std::process::id()));
        assert!(save(&good, &mut &b"programa"[..], &to).is_ok());
        assert_eq!(std::fs::read(&to).unwrap(), b"programa");
        for bad in [&b"program"[..], b"programA", b"programa e mais"] {
            assert!(save(&good, &mut &bad[..], &to).is_err());
            assert!(!to.exists());
        }
    }

    struct Fake {
        idle: Rc<RefCell<bool>>,
        calls: Rc<RefCell<Vec<u64>>>,
    }
    impl Installer for Fake {
        fn build(&self) -> u64 {
            1
        }
        fn idle(&self) -> bool {
            *self.idle.borrow()
        }
        fn install(&mut self, _: &str, _: &str, offer: &Offer) -> Result<(), String> {
            self.calls.borrow_mut().push(offer.build);
            Err("sem espaço".into())
        }
    }

    #[test]
    fn espera_ninguem_usar_e_nao_insiste_para_sempre() {
        let (pair, public) = keys();
        let idle = Rc::new(RefCell::new(false));
        let calls = Rc::new(RefCell::new(vec![]));
        let mut updates = Updates::new(Box::new(Fake {
            idle: idle.clone(),
            calls: calls.clone(),
        }));
        updates.public_key = public;
        let start = Instant::now();
        let two = offer(&pair, 2, b"x");
        updates.offered("", "", &two, start);
        assert!(calls.borrow().is_empty(), "alguém está usando");
        *idle.borrow_mut() = true;
        for hour in 0..10 {
            updates.offered("", "", &two, start + RETRY * hour);
            updates.offered("", "", &two, start + RETRY * hour + Duration::from_secs(9));
        }
        assert_eq!(*calls.borrow(), [2, 2, 2]);
        assert_eq!(updates.error(), Some("sem espaço"));
        updates.offered("", "", &offer(&pair, 3, b"y"), start + RETRY * 11);
        assert_eq!(
            calls.borrow().last(),
            Some(&3),
            "versão nova é outra chance"
        );
    }
}

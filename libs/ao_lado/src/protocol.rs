//! As conversas com a API. O envio de verdade é de quem usa: aqui não há rede.

use crate::device::Registration;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: &'static str,
    pub url: String,
    /// Valor do cabeçalho `Authorization`.
    pub authorization: Option<String>,
    pub cookie: Option<String>,
    /// Vazio = sem corpo.
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
    /// Os cabeçalhos `Set-Cookie`, como vieram.
    pub cookies: Vec<String>,
}

pub trait Transport {
    /// `Err` é não ter chegado a resposta nenhuma.
    fn send(&self, request: &Request) -> Result<Reply, String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Started,
    Ended,
    InterruptedLocally,
    ScreenHidden,
    ScreenShown,
    InputBlocked,
    InputReleased,
    FilesSent(Option<usize>),
    FilesTaken(Option<usize>),
}

impl Event {
    fn body(self) -> String {
        let (kind, files) = match self {
            Self::Started => ("STARTED", None),
            Self::Ended => ("ENDED", None),
            Self::InterruptedLocally => ("INTERRUPTED_LOCALLY", None),
            Self::ScreenHidden => ("SCREEN_HIDDEN", None),
            Self::ScreenShown => ("SCREEN_SHOWN", None),
            Self::InputBlocked => ("INPUT_BLOCKED", None),
            Self::InputReleased => ("INPUT_RELEASED", None),
            Self::FilesSent(n) => ("FILES_SENT", n),
            Self::FilesTaken(n) => ("FILES_TAKEN", n),
        };
        match files.filter(|n| *n > 0) {
            Some(n) => json!({ "type": kind, "files": n.min(100_000) }).to_string(),
            None => json!({ "type": kind }).to_string(),
        }
    }
}

/// Só HTTPS, menos na própria máquina: é por aqui que chega a chave que confere os passes.
pub fn normalize_api(address: &str) -> Result<String, String> {
    let address = address.trim().trim_end_matches('/');
    let rest = address
        .strip_prefix("https://")
        .or_else(|| {
            address.strip_prefix("http://").filter(|rest| {
                let host = rest.split(['/', ':']).next().unwrap_or("");
                host == "localhost" || host == "127.0.0.1"
            })
        })
        .ok_or("O endereço precisa começar com https://")?;
    if rest.is_empty() || rest.contains(['@', '?', '#', ' ']) {
        return Err("Endereço inválido.".into());
    }
    Ok(address.to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnrollError {
    Code,
    TooMany,
    Network,
    Server,
    Save,
}

impl EnrollError {
    const ALL: [Self; 5] = [
        Self::Code,
        Self::TooMany,
        Self::Network,
        Self::Server,
        Self::Save,
    ];

    /// O registro roda num processo de administrador, e só isto volta para a tela.
    pub fn exit_code(&self) -> i32 {
        10 + Self::ALL.iter().position(|e| e == self).unwrap_or(0) as i32
    }

    pub fn from_exit_code(code: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.exit_code() == code)
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::Code => "Código inválido ou vencido. Gere outro no site.",
            Self::TooMany => "Muitas tentativas. Espere um pouco.",
            Self::Network => "Sem conexão com o servidor. Confira a internet e o endereço.",
            Self::Server => "O servidor não respondeu como esperado. Tente de novo.",
            Self::Save => "Não deu para gravar o registro neste computador.",
        }
    }
}

/// O código vira argumento de linha de comando: nada além de letra, número e hífen.
pub fn normalize_code(code: &str) -> Option<String> {
    let code: String = code.split_whitespace().collect();
    let fine = (8..=40).contains(&code.len())
        && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    fine.then_some(code)
}

pub fn enroll(
    transport: &impl Transport,
    api: &str,
    code: &str,
    engine_id: &str,
    os: &str,
) -> Result<Registration, EnrollError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Enrolled {
        computer_id: String,
        device_token: String,
        ticket_public_key: String,
    }
    let api = normalize_api(api).map_err(|_| EnrollError::Network)?;
    let code = normalize_code(code).ok_or(EnrollError::Code)?;
    let reply = transport.send(&Request {
        method: "POST",
        url: format!("{api}/api/devices/enroll"),
        authorization: None,
        cookie: None,
        body: json!({ "code": code, "engineId": engine_id, "os": os }).to_string(),
    });
    let reply = reply.map_err(|_| EnrollError::Network)?;
    if !(200..300).contains(&reply.status) {
        return Err(match reply.status {
            400 | 401 | 404 | 409 | 410 => EnrollError::Code,
            429 => EnrollError::TooMany,
            _ => EnrollError::Server,
        });
    }
    let enrolled: Enrolled = serde_json::from_str(&reply.body).map_err(|_| EnrollError::Server)?;
    let registration = Registration {
        api,
        computer_id: enrolled.computer_id,
        device_token: enrolled.device_token,
        ticket_public_key: enrolled.ticket_public_key,
    };
    registration.public_key().ok_or(EnrollError::Server)?;
    Ok(registration)
}

pub(crate) fn device_request(registration: &Registration, path: &str, body: String) -> Request {
    Request {
        method: "POST",
        url: format!("{}/api/devices/{path}", registration.api),
        authorization: Some(format!("Device {}", registration.device_token)),
        cookie: None,
        body,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Beat {
    Ok {
        now: u64,
        end: Vec<String>,
        /// A rede daqui bloqueia o acesso, e estes são os encontros marcados no repasse do site.
        /// `None`: não está bloqueado, ou o servidor não conhece este caminho.
        backup: Option<Vec<String>>,
    },
    /// O computador foi removido, ou outro aparelho tomou o lugar dele.
    Unknown,
    /// Rede fora ou servidor com problema. Quem está dentro continua.
    Unavailable,
}

/// `identity`: a chave pública com que o motor assina quem é, em base64.
pub fn heartbeat(
    transport: &impl Transport,
    registration: &Registration,
    open: &[String],
    identity: &str,
) -> Beat {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Body {
        now: u64,
        end_access_ids: Vec<String>,
        backup: Option<Vec<String>>,
    }
    let body = json!({ "openAccessIds": open, "identity": identity }).to_string();
    match transport.send(&device_request(registration, "heartbeat", body)) {
        Ok(reply) if reply.status == 200 => match serde_json::from_str::<Body>(&reply.body) {
            Ok(b) => Beat::Ok {
                now: b.now,
                end: b.end_access_ids,
                backup: b
                    .backup
                    .map(|codes| codes.into_iter().filter(|c| is_meeting(c)).collect()),
            },
            Err(_) => Beat::Unavailable,
        },
        Ok(reply) if reply.status == 401 => Beat::Unknown,
        _ => Beat::Unavailable,
    }
}

/// O motor recusa outro formato, e isto vai para dentro de uma mensagem dele.
fn is_meeting(code: &str) -> bool {
    (16..=64).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// O repasse pelo endereço do site, que é o mesmo da API. Sai do registro, e nunca da ordem: quem manda a
/// ordem não escolhe para onde este computador liga.
pub fn backup_relay(registration: &Registration) -> Option<String> {
    let (scheme, rest) = match registration.api.split_once("://")? {
        ("https", rest) => ("wss", rest),
        ("http", rest) => ("ws", rest),
        _ => return None,
    };
    let host = rest.split('/').next().filter(|h| !h.is_empty())?;
    Some(format!("{scheme}://{host}/ws/relay"))
}

/// O sistema está desligando. Uma tentativa só: não há tempo para outra.
pub fn leaving(transport: &impl Transport, registration: &Registration) {
    let _ = transport.send(&device_request(registration, "leaving", String::new()));
}

/// `false` = tente de novo depois. Recusa definitiva conta como entregue: repetir não muda nada.
pub fn report(
    transport: &impl Transport,
    registration: &Registration,
    access_id: &str,
    event: Event,
) -> bool {
    let request = device_request(
        registration,
        &format!("accesses/{access_id}/events"),
        event.body(),
    );
    match transport.send(&request) {
        Ok(reply) => reply.status < 500 && reply.status != 429,
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Fake(Result<Reply, String>, RefCell<Vec<Request>>);

    impl Fake {
        fn new(status: u16, body: &str) -> Self {
            let body = body.to_owned();
            Self(
                Ok(Reply {
                    status,
                    body,
                    cookies: vec![],
                }),
                RefCell::default(),
            )
        }
    }

    impl Transport for Fake {
        fn send(&self, request: &Request) -> Result<Reply, String> {
            self.1.borrow_mut().push(request.clone());
            self.0.clone()
        }
    }

    fn key() -> String {
        let sample: serde_json::Value =
            serde_json::from_str(include_str!("../fixtures/api-ticket.json")).unwrap();
        sample["publicKey"].as_str().unwrap().to_owned()
    }

    fn registration() -> Registration {
        Registration {
            api: "https://api.test".into(),
            computer_id: "pc-1".into(),
            device_token: "segredo".into(),
            ticket_public_key: key(),
        }
    }

    #[test]
    fn registrar_so_por_https_ou_na_propria_maquina() {
        assert!(normalize_api("https://ao.test/").is_ok());
        assert!(normalize_api("http://localhost:3350").is_ok());
        for bad in [
            "http://ao.test",
            "http://localhost.golpe.test",
            "http://localhost@golpe.test",
            "https://",
            "ao.test",
        ] {
            assert!(normalize_api(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn registra_e_guarda_o_que_a_api_devolve() {
        let body =
            json!({"computerId": "pc-1", "deviceToken": "segredo", "ticketPublicKey": key()});
        let fake = Fake::new(201, &body.to_string());
        let done = enroll(
            &fake,
            "https://api.test/",
            " ABCD-1234 ",
            "123",
            "Windows 11",
        )
        .unwrap();
        assert_eq!(done, registration());
        let sent = &fake.1.borrow()[0];
        assert_eq!(sent.url, "https://api.test/api/devices/enroll");
        assert!(sent.body.contains("\"code\":\"ABCD-1234\""));
    }

    #[test]
    fn codigo_errado_e_chave_estranha_nao_registram() {
        let try_code = |status, code| {
            enroll(&Fake::new(status, "{}"), "https://api.test", code, "1", "w").unwrap_err()
        };
        assert_eq!(try_code(401, "ABCD-1234"), EnrollError::Code);
        assert_eq!(try_code(429, "ABCD-1234"), EnrollError::TooMany);
        assert_eq!(try_code(502, "ABCD-1234"), EnrollError::Server);
        // Nem chega a sair: isto viraria outro argumento no processo de administrador.
        assert_eq!(try_code(200, "ABCD 1234\" --x"), EnrollError::Code);
        let body = r#"{"computerId":"p","deviceToken":"t","ticketPublicKey":"AAAA"}"#;
        assert!(enroll(
            &Fake::new(201, body),
            "https://api.test",
            "ABCD-1234",
            "1",
            "w"
        )
        .is_err());
    }

    #[test]
    fn o_motivo_atravessa_o_processo_de_administrador() {
        for e in EnrollError::ALL {
            assert_eq!(EnrollError::from_exit_code(e.exit_code()), Some(e));
        }
        assert_eq!(EnrollError::from_exit_code(0), None);
    }

    #[test]
    fn batida_separa_computador_removido_de_rede_fora() {
        let ok = Fake::new(200, r#"{"now":1800000000,"endAccessIds":["a"]}"#);
        assert_eq!(
            heartbeat(&ok, &registration(), &["a".into()], "chave"),
            Beat::Ok {
                now: 1_800_000_000,
                end: vec!["a".into()],
                backup: None,
            }
        );
        assert_eq!(
            ok.1.borrow()[0].authorization.as_deref(),
            Some("Device segredo")
        );
        assert_eq!(
            heartbeat(&Fake::new(401, ""), &registration(), &[], "chave"),
            Beat::Unknown
        );
        let down = Fake(Err("sem rede".into()), RefCell::default());
        assert_eq!(
            heartbeat(&down, &registration(), &[], "chave"),
            Beat::Unavailable
        );
        assert_eq!(
            heartbeat(&Fake::new(502, ""), &registration(), &[], "chave"),
            Beat::Unavailable
        );
    }

    #[test]
    fn encontro_marcado_so_com_codigo_inteiro() {
        let code = "1b4e28ba-2fa1-41d2-883f-0016d3cca427";
        let body = json!({"now": 1, "endAccessIds": [], "backup": [code, "x", "a b\r\nc-0123456789abcdef"]});
        let fake = Fake::new(200, &body.to_string());
        let beat = heartbeat(&fake, &registration(), &[], "chave");
        let expected = Beat::Ok {
            now: 1,
            end: vec![],
            backup: Some(vec![code.into()]),
        };
        assert_eq!(beat, expected);
        assert_eq!(
            fake.1.borrow()[0].body,
            r#"{"identity":"chave","openAccessIds":[]}"#
        );
    }

    #[test]
    fn o_repasse_de_reserva_e_o_do_site() {
        let at = |api: &str| {
            backup_relay(&Registration {
                api: api.into(),
                ..registration()
            })
        };
        assert_eq!(
            at("https://api.test").as_deref(),
            Some("wss://api.test/ws/relay")
        );
        assert_eq!(
            at("http://localhost:3350/x").as_deref(),
            Some("ws://localhost:3350/ws/relay")
        );
        assert_eq!(at("api.test"), None);
    }

    #[test]
    fn aviso_repete_so_quando_adianta() {
        let r = registration();
        assert!(report(&Fake::new(204, ""), &r, "a", Event::Started));
        assert!(report(&Fake::new(409, ""), &r, "a", Event::Started));
        assert!(!report(&Fake::new(503, ""), &r, "a", Event::Started));
        assert!(!report(&Fake::new(429, ""), &r, "a", Event::Started));
        assert_eq!(
            Event::FilesSent(Some(3)).body(),
            r#"{"files":3,"type":"FILES_SENT"}"#
        );
        assert_eq!(Event::FilesSent(Some(0)).body(), r#"{"type":"FILES_SENT"}"#);
    }
}

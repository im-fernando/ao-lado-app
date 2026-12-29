//! A conta de quem entra nos outros computadores.
//!
//! O passe vale segundos e um uso, então aqui se guarda COMO entrar, e não o passe: a cada conexão,
//! inclusive a que volta depois de a rede cair, sai um novo.

use crate::protocol::{normalize_api, Reply, Request, Transport};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// Folga para o token não vencer no caminho.
const MARGIN: Duration = Duration::from_secs(30);
/// O passe vale 60 s; perto do fim é melhor pedir outro.
const TICKET_FRESH: Duration = Duration::from_secs(40);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountError {
    /// A tela volta para a entrada.
    SignedOut,
    /// A senha está certa, e falta o código do aplicativo autenticador.
    CodeNeeded,
    /// Frase para mostrar.
    Message(String),
}

impl AccountError {
    pub fn message(&self) -> &str {
        match self {
            Self::SignedOut => "Sua sessão terminou. Entre de novo.",
            Self::CodeNeeded => "Digite o código do aplicativo autenticador.",
            Self::Message(text) => text,
        }
    }
}

type Outcome<T> = Result<T, AccountError>;

/// O que fica no disco entre uma abertura e outra do app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub api: String,
    pub refresh: String,
}

#[derive(Clone)]
pub enum Way {
    /// Senha guardada, pelo id. O segredo nunca chega aqui.
    Saved(String),
    /// Senha digitada. Fica só na memória, para reconectar.
    Typed(String),
}

#[derive(Clone)]
struct Entry {
    organization: String,
    computer: String,
    way: Way,
    ready: Option<(String, Instant)>,
}

#[derive(Default)]
struct Session {
    saved: Option<Saved>,
    token: Option<(String, Instant)>,
}

type Store = Box<dyn Fn(Option<&Saved>) + Send + Sync>;

pub struct Account<T: Transport> {
    transport: T,
    /// Chamado a cada troca: o refresh vale uma vez, e perder o novo é perder a sessão.
    store: Store,
    session: Mutex<Session>,
    entries: Mutex<HashMap<String, Entry>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn offline() -> AccountError {
    AccountError::Message("Sem conexão com o servidor. Confira a internet.".into())
}

fn refusal(reply: &Reply) -> AccountError {
    let body: Value = serde_json::from_str(&reply.body).unwrap_or_default();
    if reply.status == 401 && body["twoFactorRequired"] == true {
        return AccountError::CodeNeeded;
    }
    let from_api = body["message"].as_str().map(str::to_owned);
    AccountError::Message(match (reply.status, from_api) {
        (429, _) => "Muitas tentativas. Espere um pouco.".into(),
        (400..=499, Some(text)) => text,
        (status, _) => format!("O servidor respondeu {status}. Tente de novo."),
    })
}

fn is_ok(reply: &Reply) -> bool {
    (200..300).contains(&reply.status)
}

fn refresh_cookie(reply: &Reply) -> Option<String> {
    reply.cookies.iter().find_map(|line| {
        let value = line
            .split(';')
            .next()?
            .trim()
            .strip_prefix("refresh_token=")?;
        (!value.is_empty()).then(|| value.to_owned())
    })
}

/// Os ids entram na URL.
fn id(text: &str) -> Outcome<&str> {
    let fine = !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    fine.then_some(text)
        .ok_or_else(|| AccountError::Message("Computador inválido.".into()))
}

impl<T: Transport> Account<T> {
    pub fn new(
        transport: T,
        saved: Option<Saved>,
        store: impl Fn(Option<&Saved>) + Send + Sync + 'static,
    ) -> Self {
        Self {
            transport,
            store: Box::new(store),
            session: Mutex::new(Session { saved, token: None }),
            entries: Mutex::default(),
        }
    }

    pub fn signed_in(&self) -> bool {
        lock(&self.session).saved.is_some()
    }

    /// `code` só vai quando a conta pediu.
    pub fn login(&self, api: &str, email: &str, password: &str, code: Option<&str>) -> Outcome<()> {
        let api = normalize_api(api).map_err(AccountError::Message)?;
        let mut body = json!({ "email": email.trim(), "password": password });
        if let Some(code) = code {
            body["code"] = json!(code.trim());
        }
        let reply = self
            .transport
            .send(&Request {
                method: "POST",
                url: format!("{api}/api/auth/login"),
                authorization: None,
                cookie: None,
                body: body.to_string(),
            })
            .map_err(|_| offline())?;
        if !is_ok(&reply) {
            return Err(refusal(&reply));
        }
        lock(&self.entries).clear();
        self.accept(&mut lock(&self.session), api, &reply)
    }

    /// Guarda o par que a API acabou de entregar.
    fn accept(&self, session: &mut Session, api: String, reply: &Reply) -> Outcome<()> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Issued {
            access_token: String,
            expires_in: u64,
        }
        let issued: Option<Issued> = serde_json::from_str(&reply.body).ok();
        let (Some(issued), Some(refresh)) = (issued, refresh_cookie(reply)) else {
            return Err(AccountError::Message(
                "Resposta inesperada do servidor.".into(),
            ));
        };
        let saved = Saved { api, refresh };
        (self.store)(Some(&saved));
        session.saved = Some(saved);
        session.token = Some((
            issued.access_token,
            Instant::now() + Duration::from_secs(issued.expires_in),
        ));
        Ok(())
    }

    fn forget(&self, session: &mut Session) {
        *session = Session::default();
        (self.store)(None);
        lock(&self.entries).clear();
    }

    /// Token que ainda vale. A trava fica presa durante a renovação de propósito: o refresh vale
    /// uma vez, e dois pedidos juntos pareceriam sessão roubada.
    fn token(&self, stale: Option<&str>) -> Outcome<(String, String)> {
        let mut session = lock(&self.session);
        let saved = session.saved.clone().ok_or(AccountError::SignedOut)?;
        if let Some((token, until)) = &session.token {
            if stale != Some(token.as_str()) && Instant::now() + MARGIN < *until {
                return Ok((saved.api, token.clone()));
            }
        }
        let reply = self
            .transport
            .send(&Request {
                method: "POST",
                url: format!("{}/api/auth/refresh", saved.api),
                authorization: None,
                cookie: Some(format!("refresh_token={}", saved.refresh)),
                body: String::new(),
            })
            .map_err(|_| offline())?;
        if reply.status == 401 {
            self.forget(&mut session);
            return Err(AccountError::SignedOut);
        }
        if !is_ok(&reply) {
            return Err(refusal(&reply));
        }
        self.accept(&mut session, saved.api.clone(), &reply)?;
        let token = session.token.as_ref().ok_or(AccountError::SignedOut)?;
        Ok((saved.api, token.0.clone()))
    }

    fn call(&self, method: &'static str, path: &str, body: Option<Value>) -> Outcome<Value> {
        let mut stale: Option<String> = None;
        loop {
            let (api, token) = self.token(stale.as_deref())?;
            let reply = self
                .transport
                .send(&Request {
                    method,
                    url: format!("{api}/api{path}"),
                    authorization: Some(format!("Bearer {token}")),
                    cookie: None,
                    body: body.as_ref().map(Value::to_string).unwrap_or_default(),
                })
                .map_err(|_| offline())?;
            if reply.status == 401 && stale.is_none() {
                stale = Some(token);
                continue;
            }
            if !is_ok(&reply) {
                return Err(refusal(&reply));
            }
            return serde_json::from_str(&reply.body)
                .map_err(|_| AccountError::Message("Resposta inesperada do servidor.".into()));
        }
    }

    pub fn me(&self) -> Outcome<Value> {
        self.call("GET", "/auth/me", None)
    }

    pub fn computers(&self, organization: &str) -> Outcome<Value> {
        self.call(
            "GET",
            &format!("/organizations/{}/computers", id(organization)?),
            None,
        )
    }

    /// Um pedido sobre um computador: `path` é nosso, os ids é que vêm da tela.
    fn about(
        &self,
        method: &'static str,
        organization: &str,
        computer: &str,
        path: &str,
        body: Option<Value>,
    ) -> Outcome<Value> {
        let base = format!(
            "/organizations/{}/computers/{}",
            id(organization)?,
            id(computer)?
        );
        self.call(method, &format!("{base}/{path}"), body)
    }

    pub fn details(&self, organization: &str, computer: &str) -> Outcome<Value> {
        self.about("GET", organization, computer, "details", None)
    }

    pub fn usage(&self, organization: &str, computer: &str) -> Outcome<Value> {
        self.about("GET", organization, computer, "usage", None)
    }

    pub fn end_program(
        &self,
        organization: &str,
        computer: &str,
        key: &str,
        name: &str,
    ) -> Outcome<Value> {
        let body = json!({ "programKey": key, "programName": name });
        self.about("POST", organization, computer, "programs/end", Some(body))
    }

    /// Como anda uma ordem que já saiu.
    pub fn command(&self, organization: &str, computer: &str, command: &str) -> Outcome<Value> {
        let path = format!("commands/{}", id(command)?);
        self.about("GET", organization, computer, &path, None)
    }

    pub fn logout(&self) {
        let mut session = lock(&self.session);
        if let Some(saved) = &session.saved {
            // Sem rede, a sessão some daqui e vence sozinha lá.
            let _ = self.transport.send(&Request {
                method: "POST",
                url: format!("{}/api/auth/logout", saved.api),
                authorization: None,
                cookie: Some(format!("refresh_token={}", saved.refresh)),
                body: String::new(),
            });
        }
        self.forget(&mut session);
    }

    /// Pede a entrada e devolve o id que o motor usa para conectar.
    pub fn enter(
        &self,
        organization: &str,
        computer: &str,
        way: Way,
        save: Option<&str>,
    ) -> Outcome<String> {
        let mut entry = Entry {
            organization: id(organization)?.to_owned(),
            computer: id(computer)?.to_owned(),
            way,
            ready: None,
        };
        let (engine, ticket) = self.open(&entry, save)?;
        entry.ready = Some((ticket, Instant::now()));
        lock(&self.entries).insert(engine.clone(), entry);
        Ok(engine)
    }

    fn open(&self, entry: &Entry, save: Option<&str>) -> Outcome<(String, String)> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Opened {
            engine_id: String,
            ticket: String,
        }
        let mut body = match &entry.way {
            Way::Saved(password) => json!({ "passwordId": password }),
            Way::Typed(secret) => json!({ "secret": secret }),
        };
        if let Some(scope) = save {
            body["save"] = json!(scope);
        }
        let path = format!(
            "/organizations/{}/computers/{}/accesses",
            entry.organization, entry.computer
        );
        let opened: Opened = serde_json::from_value(self.call("POST", &path, Some(body))?)
            .map_err(|_| AccountError::Message("Resposta inesperada do servidor.".into()))?;
        Ok((opened.engine_id, opened.ticket))
    }

    /// Este computador foi aberto pela conta? Senão, a conexão segue como no RustDesk.
    pub fn knows(&self, engine: &str) -> bool {
        lock(&self.entries).contains_key(engine)
    }

    /// O passe para a conexão que está começando.
    pub fn ticket(&self, engine: &str) -> Outcome<String> {
        let entry = {
            let mut entries = lock(&self.entries);
            let entry = entries.get_mut(engine).ok_or(AccountError::SignedOut)?;
            if let Some((ticket, at)) = entry.ready.take() {
                if at.elapsed() < TICKET_FRESH {
                    return Ok(ticket);
                }
            }
            entry.clone()
        };
        let (now, ticket) = self.open(&entry, None)?;
        if now != engine {
            // O computador trocou de aparelho no meio: este passe não é de quem está respondendo.
            return Err(AccountError::Message(
                "Este computador mudou de aparelho. Abra de novo pela lista.".into(),
            ));
        }
        Ok(ticket)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Uma API de mentira que gira o refresh e recusa o antigo, como a de verdade.
    #[derive(Default)]
    struct Api {
        generation: Mutex<u32>,
        expires_in: Mutex<u64>,
        revoke_access: Mutex<bool>,
        down: Mutex<bool>,
        engine: Mutex<String>,
        opened: Mutex<Vec<String>>,
    }

    #[derive(Clone)]
    struct Link(Arc<Api>);

    impl Link {
        fn issue(&self) -> Reply {
            let mut n = self.0.generation.lock().unwrap();
            *n += 1;
            let seconds = *self.0.expires_in.lock().unwrap();
            Reply {
                status: 200,
                body: json!({ "accessToken": format!("t{n}"), "expiresIn": seconds }).to_string(),
                cookies: vec![format!("refresh_token=r{n}; Path=/api/auth; HttpOnly")],
            }
        }
        fn plain(status: u16, body: Value) -> Reply {
            Reply {
                status,
                body: body.to_string(),
                cookies: vec![],
            }
        }
    }

    impl Transport for Link {
        fn send(&self, r: &Request) -> Result<Reply, String> {
            if *self.0.down.lock().unwrap() {
                return Err("sem rede".into());
            }
            let current = *self.0.generation.lock().unwrap();
            if r.url.ends_with("/auth/login") {
                let two_factor = r.body.contains("dois@");
                if two_factor && r.body.contains("certa") && !r.body.contains("123456") {
                    return Ok(if r.body.contains("\"code\"") {
                        Self::plain(401, json!({ "message": "Código incorreto." }))
                    } else {
                        Self::plain(
                            401,
                            json!({ "message": "Falta", "twoFactorRequired": true }),
                        )
                    });
                }
                return Ok(if r.body.contains("certa") {
                    self.issue()
                } else {
                    Self::plain(401, json!({ "message": "E-mail ou senha incorretos." }))
                });
            }
            if r.url.ends_with("/auth/refresh") {
                return Ok(
                    if r.cookie.as_deref() == Some(&format!("refresh_token=r{current}")) {
                        self.issue()
                    } else {
                        Self::plain(401, json!({ "message": "Sessão encerrada." }))
                    },
                );
            }
            let expected = format!("Bearer t{current}");
            if r.authorization.as_deref() != Some(&expected)
                || std::mem::take(&mut *self.0.revoke_access.lock().unwrap())
            {
                return Ok(Self::plain(401, json!({})));
            }
            if r.url.ends_with("/accesses") {
                let mut opened = self.0.opened.lock().unwrap();
                opened.push(r.body.clone());
                let ticket = format!("passe-{}", opened.len());
                let engine = self.0.engine.lock().unwrap().clone();
                return Ok(Self::plain(
                    201,
                    json!({ "engineId": engine, "ticket": ticket }),
                ));
            }
            Ok(Self::plain(200, json!({ "ok": true })))
        }
    }

    type Disk = Arc<Mutex<Option<Saved>>>;

    fn setup(expires_in: u64) -> (Account<Link>, Arc<Api>, Disk) {
        let api = Arc::new(Api::default());
        *api.expires_in.lock().unwrap() = expires_in;
        *api.engine.lock().unwrap() = "123".into();
        let disk = Disk::default();
        (account(&api, &disk), api, disk)
    }

    fn account(api: &Arc<Api>, disk: &Disk) -> Account<Link> {
        let saved = disk.lock().unwrap().clone();
        let copy = disk.clone();
        Account::new(Link(api.clone()), saved, move |s| {
            *copy.lock().unwrap() = s.cloned();
        })
    }

    fn enter(a: &Account<Link>) -> String {
        a.enter("org-1", "pc-1", Way::Saved("senha-1".into()), None)
            .unwrap()
    }

    #[test]
    fn senha_errada_mostra_a_frase_da_api() {
        let (a, ..) = setup(900);
        let e = a
            .login("https://x.test", "a@b.c", "errada", None)
            .unwrap_err();
        assert_eq!(e.message(), "E-mail ou senha incorretos.");
        assert!(!a.signed_in());
        assert!(a.login("http://x.test", "a@b.c", "certa", None).is_err());
    }

    #[test]
    fn segundo_fator_pede_o_codigo_so_depois_da_senha_certa() {
        let (a, ..) = setup(900);
        let login = |password: &str, code| a.login("https://x.test", "dois@b.c", password, code);
        assert!(matches!(
            login("errada", None),
            Err(AccountError::Message(_))
        ));
        assert_eq!(login("certa", None), Err(AccountError::CodeNeeded));
        let wrong = login("certa", Some("000000")).unwrap_err();
        assert_eq!(wrong.message(), "Código incorreto.");
        assert!(!a.signed_in());
        login("certa", Some(" 123456 ")).unwrap();
        assert!(a.signed_in());
    }

    #[test]
    fn a_sessao_volta_depois_de_fechar_o_app() {
        let (a, api, disk) = setup(900);
        a.login("https://x.test/", "a@b.c", "certa", None).unwrap();
        a.me().unwrap();
        drop(a);
        let again = account(&api, &disk);
        assert!(again.signed_in());
        again.me().unwrap();
        // O refresh girou, e o disco ficou com o novo.
        assert_eq!(disk.lock().unwrap().as_ref().unwrap().refresh, "r2");
    }

    #[test]
    fn token_vencido_ou_recusado_renova_sozinho() {
        let (a, api, _) = setup(1);
        a.login("https://x.test", "a@b.c", "certa", None).unwrap();
        a.me().unwrap();
        assert_eq!(*api.generation.lock().unwrap(), 2);
        *api.expires_in.lock().unwrap() = 900;
        a.me().unwrap();
        *api.revoke_access.lock().unwrap() = true;
        a.me().unwrap();
        assert_eq!(*api.generation.lock().unwrap(), 4);
    }

    #[test]
    fn pedidos_juntos_renovam_uma_vez_so() {
        let (a, api, _) = setup(1);
        a.login("https://x.test", "a@b.c", "certa", None).unwrap();
        *api.expires_in.lock().unwrap() = 900;
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| a.me().unwrap());
            }
        });
        assert_eq!(*api.generation.lock().unwrap(), 2);
    }

    #[test]
    fn rede_fora_nao_desloga_e_sessao_encerrada_sim() {
        let (a, api, disk) = setup(1);
        a.login("https://x.test", "a@b.c", "certa", None).unwrap();
        *api.down.lock().unwrap() = true;
        assert!(matches!(a.me(), Err(AccountError::Message(_))));
        assert!(a.signed_in());
        *api.down.lock().unwrap() = false;
        *api.generation.lock().unwrap() = 50;
        assert_eq!(a.me().unwrap_err(), AccountError::SignedOut);
        assert!(!a.signed_in() && disk.lock().unwrap().is_none());
    }

    #[test]
    fn cada_conexao_leva_um_passe_novo() {
        let (a, api, _) = setup(900);
        a.login("https://x.test", "a@b.c", "certa", None).unwrap();
        assert!(!a.knows("123"));
        assert_eq!(enter(&a), "123");
        assert!(a.knows("123"));
        assert_eq!(a.ticket("123").unwrap(), "passe-1");
        assert_eq!(a.ticket("123").unwrap(), "passe-2");
        assert_eq!(api.opened.lock().unwrap()[1], r#"{"passwordId":"senha-1"}"#);
    }

    #[test]
    fn senha_digitada_so_e_guardada_quando_pedem_e_uma_vez() {
        let (a, api, _) = setup(900);
        a.login("https://x.test", "a@b.c", "certa", None).unwrap();
        let way = Way::Typed("mesa-verde".into());
        a.enter("org-1", "pc-1", way, Some("PRIVATE")).unwrap();
        a.ticket("123").unwrap();
        a.ticket("123").unwrap();
        let opened = api.opened.lock().unwrap();
        assert!(opened[0].contains("PRIVATE") && !opened[1].contains("save"));
    }

    #[test]
    fn aparelho_trocado_no_meio_nao_recebe_o_passe() {
        let (a, api, _) = setup(900);
        a.login("https://x.test", "a@b.c", "certa", None).unwrap();
        enter(&a);
        a.ticket("123").unwrap();
        *api.engine.lock().unwrap() = "999".into();
        assert!(a.ticket("123").is_err());
    }

    #[test]
    fn sair_esquece_a_sessao_e_as_entradas() {
        let (a, _, disk) = setup(900);
        a.login("https://x.test", "a@b.c", "certa", None).unwrap();
        enter(&a);
        a.logout();
        assert!(!a.signed_in() && !a.knows("123") && disk.lock().unwrap().is_none());
        assert!(a
            .enter("../x", "pc-1", Way::Saved("s".into()), None)
            .is_err());
    }
}

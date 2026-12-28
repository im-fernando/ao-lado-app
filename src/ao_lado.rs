//! Liga as regras de `libs/ao_lado` ao RustDesk. O que é regra mora lá; aqui só a ponte.

use ao_lado::{
    access::{Grant, Switches},
    account::{Account, Saved, Way},
    device,
    protocol::{self, Reply, Request, Transport},
    worker::Host,
};
use hbb_common::{
    config::{Config, LocalConfig},
    log,
    password_security::{decrypt_str_or_original, encrypt_str_or_original},
    protobuf::Enum,
    rendezvous_proto::{control_permissions::Permission, ControlPermissions},
};
use std::time::Duration;

pub use ao_lado::{
    access::{Capability, FileRequest, SessionKind},
    protocol::Event,
    worker::OpenAccess,
};

lazy_static::lazy_static! {
    pub static ref HOST: Host = Host::new(device::default_path());
}

pub struct Http(reqwest::blocking::Client);

impl Http {
    /// Cliente próprio: o do RustDesk sabe aceitar certificado inválido e desviar por TCP, e por
    /// aqui passam o token do aparelho e a chave que confere os passes.
    fn new() -> Result<Self, String> {
        reqwest::blocking::Client::builder()
            .use_rustls_tls()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .map(Self)
            .map_err(|e| e.to_string())
    }
}

impl Transport for Http {
    fn send(&self, request: &Request) -> Result<Reply, String> {
        let mut call = match request.method {
            "GET" => self.0.get(&request.url),
            _ => self.0.post(&request.url),
        };
        // A API recusa corpo vazio que se diz JSON.
        if !request.body.is_empty() {
            call = call
                .header("content-type", "application/json")
                .body(request.body.clone());
        }
        if let Some(value) = &request.cookie {
            call = call.header("cookie", value);
        }
        if let Some(value) = &request.authorization {
            call = call.header("authorization", value);
        }
        let reply = call.send().map_err(|e| e.to_string())?;
        Ok(Reply {
            status: reply.status().as_u16(),
            cookies: reply
                .headers()
                .get_all("set-cookie")
                .iter()
                .filter_map(|v| v.to_str().ok().map(str::to_owned))
                .collect(),
            body: reply.text().map_err(|e| e.to_string())?,
        })
    }
}

#[cfg(not(target_os = "ios"))]
/// O trabalho de fundo, no mesmo processo que recebe as conexões.
pub fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| {
            let http = loop {
                match Http::new() {
                    Ok(http) => break http,
                    Err(e) => log::error!("Ao Lado: sem cliente HTTP: {}", e),
                }
                std::thread::sleep(Duration::from_secs(30));
            };
            loop {
                HOST.tick(&http);
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    });
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
/// `--registrar <endereço> <código>`. Devolve a frase para mostrar.
pub fn enroll(api: &str, code: &str) -> String {
    let done = Http::new().and_then(|http| {
        protocol::enroll(&http, api, code, &crate::ipc::get_id(), &os_name())
            .and_then(|r| device::save(&device::default_path(), &r).map_err(|e| e.to_string()))
    });
    match done {
        Ok(()) => "Computador registrado. A partir de agora só se entra pelo Ao Lado.".to_owned(),
        Err(e) => format!("Não deu para registrar: {e}"),
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn os_name() -> String {
    let name = hbb_common::whoami::distro();
    let name = name.trim();
    if name.is_empty() {
        return hbb_common::whoami::platform().to_string();
    }
    name.chars().take(80).collect()
}

/// Diz sim ou não para TODA permissão do motor. A que ficasse sem resposta valeria pela
/// configuração do computador.
pub fn control_permissions(grant: &Grant) -> ControlPermissions {
    let Switches {
        keyboard,
        clipboard,
        audio,
        file_session,
        file_clipboard: _,
        restart,
        block_input,
        privacy_mode,
        change_settings,
    } = grant.switches();
    let mut permissions = 0u64;
    for permission in Permission::VALUES {
        let on = match permission {
            Permission::keyboard => keyboard,
            Permission::clipboard => clipboard,
            Permission::audio => audio,
            Permission::file => file_session,
            Permission::restart => restart,
            Permission::block_input => block_input,
            Permission::privacy_mode => privacy_mode,
            Permission::remote_modify => change_settings,
            Permission::remote_printer
            | Permission::camera
            | Permission::terminal
            | Permission::tunnel
            | Permission::recording
            | Permission::usb => false,
        };
        permissions |= (if on { 2 } else { 1 }) << (permission.value() * 2);
    }
    ControlPermissions {
        permissions,
        ..Default::default()
    }
}

/// O id do RustDesk, para o log.
pub fn log_entry(grant: &Grant) {
    log::info!(
        "Ao Lado: acesso {} aceito em {}",
        grant.access_id,
        Config::get_id()
    );
}

const SAVED_SESSION: &str = "ao-lado-session";
const CIPHER: &str = "00";

fn load_session() -> Option<Saved> {
    let stored = LocalConfig::get_option(SAVED_SESSION);
    let (text, decrypted, _) = decrypt_str_or_original(&stored, CIPHER);
    // Aberto em claro não foi gravado por aqui.
    decrypted
        .then(|| serde_json::from_str(&text).ok())
        .flatten()
}

fn store_session(saved: Option<&Saved>) {
    let text = saved
        .and_then(|s| serde_json::to_string(s).ok())
        .map(|s| encrypt_str_or_original(&s, CIPHER, 1024))
        .unwrap_or_default();
    LocalConfig::set_option(SAVED_SESSION.to_owned(), text);
}

static ACCOUNT: std::sync::OnceLock<Result<Account<Http>, String>> = std::sync::OnceLock::new();

/// A conta de quem usa este app. Fala com a rede e espera: nunca chame de dentro do tokio.
fn account() -> Result<&'static Account<Http>, String> {
    ACCOUNT
        .get_or_init(|| Http::new().map(|http| Account::new(http, load_session(), store_session)))
        .as_ref()
        .map_err(Clone::clone)
}

/// Um pedido da tela: `{"do": "...", ...}`. A resposta é `{"ok": ...}` ou
/// `{"error": "...", "signedOut": bool}`.
///
/// Uma função só, em JSON, porque cada função nova na ponte com o Flutter mexe em arquivo gerado.
pub fn ask(request: &str) -> String {
    use serde_json::{json, Value};
    let reply = |result: Result<Value, ::ao_lado::account::AccountError>| match result {
        Ok(value) => json!({ "ok": value }).to_string(),
        Err(e) => json!({
            "error": e.message(),
            "signedOut": e == ::ao_lado::account::AccountError::SignedOut,
        })
        .to_string(),
    };
    let account = match account() {
        Ok(account) => account,
        Err(e) => return json!({ "error": e, "signedOut": false }).to_string(),
    };
    let request: Value = serde_json::from_str(request).unwrap_or_default();
    let text = |key: &str| request[key].as_str().unwrap_or_default();
    match text("do") {
        "state" => reply(Ok(json!({ "signedIn": account.signed_in() }))),
        "login" => reply(
            account
                .login(text("api"), text("email"), text("password"))
                .map(|_| Value::Null),
        ),
        "logout" => {
            account.logout();
            reply(Ok(Value::Null))
        }
        "me" => reply(account.me()),
        "computers" => reply(account.computers(text("organization"))),
        "enter" => {
            let way = match request["passwordId"].as_str() {
                Some(id) => Way::Saved(id.to_owned()),
                None => Way::Typed(text("secret").to_owned()),
            };
            reply(
                account
                    .enter(
                        text("organization"),
                        text("computer"),
                        way,
                        request["save"].as_str(),
                    )
                    .map(Value::from),
            )
        }
        other => json!({ "error": format!("Pedido desconhecido: {other}") }).to_string(),
    }
}

/// O passe para a conexão que começa agora. `None` = computador aberto por fora da conta.
pub async fn ticket_for(engine_id: String) -> Option<Result<String, String>> {
    let known = matches!(ACCOUNT.get(), Some(Ok(a)) if a.knows(&engine_id));
    if !known {
        return None;
    }
    let asked = hbb_common::tokio::task::spawn_blocking(move || {
        account()?
            .ticket(&engine_id)
            .map_err(|e| e.message().to_owned())
    });
    Some(asked.await.unwrap_or_else(|e| Err(e.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(capabilities: &[Capability], reserved: bool) -> Grant {
        Grant {
            access_id: "a".into(),
            person: "p".into(),
            organization: "o".into(),
            capabilities: capabilities.to_vec(),
            reserved,
        }
    }

    fn state(g: &Grant, p: Permission) -> Option<bool> {
        crate::get_control_permission(control_permissions(g).permissions, p)
    }

    #[test]
    fn toda_permissao_do_motor_recebe_resposta() {
        for g in [
            grant(&[], false),
            grant(&[Capability::See, Capability::Control], true),
        ] {
            for p in Permission::VALUES {
                assert!(state(&g, *p).is_some(), "{p:?}");
            }
        }
    }

    #[test]
    fn so_ver_nao_liga_teclado_nem_esconde_tela() {
        let g = grant(&[Capability::See], true);
        assert_eq!(state(&g, Permission::audio), Some(true));
        assert_eq!(state(&g, Permission::keyboard), Some(false));
        assert_eq!(state(&g, Permission::privacy_mode), Some(false));
        assert_eq!(state(&g, Permission::terminal), Some(false));
    }
}

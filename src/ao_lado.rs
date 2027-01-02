//! Liga as regras de `libs/ao_lado` ao RustDesk. O que é regra mora lá; aqui só a ponte.

use ao_lado::{
    access::{Grant, Switches},
    account::{Account, Saved, Way},
    bell::{Bell, Doorman, WAIT_LIMIT},
    device,
    maintenance::Maintenance,
    protocol::{self, EnrollError, Reply, Request, Transport},
    worker::Host,
};
use hbb_common::{
    config::{self, Config, LocalConfig},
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

/// O nome para gente ler.
pub const DISPLAY_NAME: &str = "Ao Lado";
/// O nome do programa, do serviço e das pastas. O instalador do RustDesk não aceita espaço.
const APP_NAME: &str = "AoLado";
/// De quanto em quanto tempo este computador se anuncia ao servidor de conexão, em ms. É o anúncio que mantém
/// aberta, no roteador, a volta por onde chega o chamado de quem quer entrar. Há roteador que a fecha antes dos
/// 15 s do motor, e até o anúncio seguinte o chamado se perde.
pub const REGISTER_EVERY: i64 = 5_000;

/// Vêm da geração do programa (`.github/workflows/windows.yml`). Vazios, valem os do RustDesk.
const DEFAULT_API: Option<&str> = option_env!("AO_LADO_API");
const DEFAULT_RENDEZVOUS: Option<&str> = option_env!("AO_LADO_RENDEZVOUS");
const DEFAULT_KEY: Option<&str> = option_env!("AO_LADO_KEY");
const COMMIT: Option<&str> = option_env!("AO_LADO_COMMIT");

/// O código desta versão, para a tela Sobre.
pub fn source_url() -> String {
    ao_lado::source::url(COMMIT)
}

/// Chamado antes de qualquer leitura de configuração: a pasta e o serviço saem do nome.
pub fn brand() {
    *config::APP_NAME.write().unwrap() = APP_NAME.to_owned();
    let mut defaults = config::DEFAULT_SETTINGS.write().unwrap();
    for (key, value) in [
        ("custom-rendezvous-server", DEFAULT_RENDEZVOUS),
        ("relay-server", DEFAULT_RENDEZVOUS),
        ("key", DEFAULT_KEY),
    ] {
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            defaults.insert(key.to_owned(), value.to_owned());
        }
    }
    // Abre já cabendo na janela. O padrão do RustDesk é o tamanho real.
    config::DEFAULT_DISPLAY_SETTINGS
        .write()
        .unwrap()
        .insert("view_style".to_owned(), "adaptive".to_owned());
    // A conta é a do Ao Lado; a do RustDesk pediria outra senha a quem já entrou.
    config::HARD_SETTINGS
        .write()
        .unwrap()
        .insert("disable-account".to_owned(), "Y".to_owned());
    // O crédito ao RustDesk fica em Ajustes, Sobre.
    config::BUILTIN_SETTINGS
        .write()
        .unwrap()
        .insert("hide-powered-by-me".to_owned(), "Y".to_owned());
}

pub struct Http(reqwest::blocking::Client);

impl Http {
    /// Cliente próprio: o do RustDesk sabe aceitar certificado inválido e desviar por TCP, e por
    /// aqui passam o token do aparelho e a chave que confere os passes.
    fn new() -> Result<Self, String> {
        Self::with_timeout(Duration::from_secs(10))
    }

    fn with_timeout(limit: Duration) -> Result<Self, String> {
        reqwest::blocking::Client::builder()
            .use_rustls_tls()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(limit)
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
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            maintain();
            loop {
                let identity = crate::encode64(Config::get_key_pair().1);
                for meeting in HOST.tick(&http, &identity) {
                    crate::ao_lado_backup::attend(meeting);
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    });
}

/// O Windows avisou que vai desligar ou reiniciar: o site mostra isso na hora, em vez de parecer
/// disponível até faltarem três batidas.
#[cfg(windows)]
pub fn say_goodbye() {
    use ao_lado::device::Enrollment;
    let path = device::default_path();
    let Enrollment::Registered(registration) = device::load(&path) else {
        return;
    };
    // O desligamento espera por nós: pouco tempo, e sem insistir.
    if let Ok(http) = Http::with_timeout(Duration::from_secs(3)) {
        protocol::leaving(&http, &registration);
    }
}

/// Numa linha própria: medir e encerrar demoram, e a batida não pode atrasar por isso.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn maintain() {
    use crate::ao_lado_machine::{About, ThisComputer};
    std::thread::spawn(|| {
        let http = match Http::new() {
            Ok(http) => http,
            Err(e) => return log::error!("Ao Lado: sem cliente HTTP: {}", e),
        };
        let about = About {
            system: os_name,
            hostname: crate::common::hostname,
            user: crate::platform::get_active_username,
            addresses,
            // Do dia em que foi gerado: é o que diz se falta atualizar.
            version: crate::BUILD_DATE
                .split(' ')
                .next()
                .unwrap_or_default()
                .split('-')
                .rev()
                .collect::<Vec<_>>()
                .join("/"),
        };
        let bell = Bell::default();
        await_orders(bell.clone());
        let mut maintenance = Maintenance::new(device::default_path(), ThisComputer::new(about))
            .branded(::ao_lado::brand::default_path())
            .called_by(bell.clone());
        #[cfg(windows)]
        {
            let station = Box::new(crate::ao_lado_station::WebPosto::new());
            let wire = crate::ao_lado_network::WindowsWire {
                calls: Config::get_rendezvous_server,
                screen: relay_server,
                registered: is_registered,
            };
            maintenance = maintenance
                .inspecting(std::sync::Arc::new(wire))
                .explaining(std::sync::Arc::new(crate::ao_lado_boot::WindowsLog))
                .witnessing(std::sync::Arc::new(crate::ao_lado_boot::WindowsLog))
                .watching(station)
                .tuning(Box::new(crate::ao_lado_tune::WindowsTuner))
                .keeping(std::sync::Arc::new(crate::ao_lado_copies::WindowsShelves))
                .printing(Box::new(crate::ao_lado_printer::WindowsPrinters))
                .restarting(std::sync::Arc::new(crate::ao_lado_weekly::WindowsRestarter))
                .surveying(Box::new(crate::ao_lado_prepare::WindowsSurveyor))
                .repairing(Box::new(crate::ao_lado_prepare::WindowsFixer))
                .updating(Box::new(crate::ao_lado_update::WindowsInstaller));
        }
        loop {
            maintenance.tick(&http, std::time::Instant::now());
            bell.rest(Duration::from_secs(1));
        }
    });
}

/// Numa linha própria: passa quase o tempo todo esperando o servidor dizer que há ordem. Sem ela, a ordem
/// chega na próxima volta da manutenção.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn await_orders(bell: Bell) {
    std::thread::spawn(move || {
        let http = match Http::with_timeout(WAIT_LIMIT) {
            Ok(http) => http,
            Err(e) => return log::error!("Ao Lado: sem cliente HTTP para a espera: {}", e),
        };
        let mut doorman = Doorman::new(device::default_path(), bell);
        loop {
            std::thread::sleep(doorman.turn(&http));
        }
    });
}

/// O mesmo caminho que o motor escolhe: o repasse escrito, ou a porta seguinte à do servidor.
#[cfg(windows)]
fn relay_server() -> String {
    match Config::get_option("relay-server") {
        relay if relay.is_empty() => crate::increase_port(Config::get_rendezvous_server(), 1),
        relay => crate::check_port(relay, config::RELAY_PORT),
    }
}

/// O servidor de conexão responde a este computador. Zero é ainda não saber.
#[cfg(windows)]
fn is_registered() -> Option<bool> {
    match config::get_online_state() {
        0 => None,
        state => Some(state > 0),
    }
}

/// Os endereços que levam a algum lugar: placa virtual sem saída só confunde.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn addresses() -> Vec<String> {
    default_net::get_interfaces()
        .into_iter()
        .filter(|i| i.gateway.is_some() && !i.is_loopback())
        .flat_map(|i| i.ipv4)
        .map(|net| net.addr.to_string())
        .take(8)
        .collect()
}

/// `--registrar <endereço> <código>`, num processo de administrador.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn enroll(api: &str, code: &str) -> Result<(), EnrollError> {
    let http = Http::new().map_err(|_| EnrollError::Network)?;
    let registration = protocol::enroll(&http, api, code, &crate::ipc::get_id(), &os_name())?;
    device::save(&device::default_path(), &registration).map_err(|e| {
        log::error!("Ao Lado: registro não gravado: {}", e);
        EnrollError::Save
    })
}

pub fn describe(outcome: &Result<(), EnrollError>) -> String {
    match outcome {
        Ok(()) => "Computador registrado. A partir de agora só se entra pelo Ao Lado.".to_owned(),
        Err(e) => format!("Não deu para registrar: {}", e.message()),
    }
}

pub fn exit_code(outcome: &Result<(), EnrollError>) -> i32 {
    outcome.as_ref().map_or_else(EnrollError::exit_code, |_| 0)
}

/// Pela tela: pede permissão de administrador ao Windows e espera o resultado.
fn enroll_from_ui(api: &str, code: &str) -> Result<(), String> {
    let api = protocol::normalize_api(api)?;
    let code = protocol::normalize_code(code).ok_or(EnrollError::Code.message())?;
    #[cfg(windows)]
    {
        let exit =
            crate::platform::windows::run_elevated_and_wait(&format!("--registrar {api} {code}"))
                .map_err(|e| {
                log::error!("Ao Lado: registro sem permissão: {}", e);
                "O Windows não deu permissão de administrador.".to_owned()
            })?;
        match EnrollError::from_exit_code(exit as i32) {
            Some(e) => Err(e.message().to_owned()),
            None if exit == 0 && HOST.requires_ticket() => Ok(()),
            None => Err(EnrollError::Server.message().to_owned()),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (api, code);
        Err("Por enquanto, só computador com Windows entra na equipe.".to_owned())
    }
}

/// O que a tela precisa saber deste computador.
fn here() -> serde_json::Value {
    #[cfg(windows)]
    let can_register = crate::platform::is_installed();
    #[cfg(not(windows))]
    let can_register = false;
    serde_json::json!({
        "registered": HOST.requires_ticket(),
        "canRegister": can_register,
        "server": DEFAULT_API.unwrap_or_default(),
    })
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
            "codeNeeded": e == ::ao_lado::account::AccountError::CodeNeeded,
        })
        .to_string(),
    };
    let request: Value = serde_json::from_str(request).unwrap_or_default();
    // Antes da conta: a janela de quem recebe não tem conta nenhuma.
    if request["do"] == "brand" {
        let path = ::ao_lado::brand::default_path();
        return json!({ "ok": ::ao_lado::brand::load(&path) }).to_string();
    }
    let account = match account() {
        Ok(account) => account,
        Err(e) => return json!({ "error": e, "signedOut": false }).to_string(),
    };
    let text = |key: &str| request[key].as_str().unwrap_or_default();
    match text("do") {
        "state" => reply(Ok(json!({ "signedIn": account.signed_in() }))),
        "here" => reply(Ok(here())),
        "register" => match enroll_from_ui(text("api"), text("code")) {
            Ok(()) => reply(Ok(Value::Null)),
            Err(e) => json!({ "error": e, "signedOut": false }).to_string(),
        },
        "login" => reply(
            account
                .login(
                    text("api"),
                    text("email"),
                    text("password"),
                    request["code"].as_str(),
                )
                .map(|_| Value::Null),
        ),
        "logout" => {
            account.logout();
            reply(Ok(Value::Null))
        }
        "me" => reply(account.me()),
        "computers" => reply(account.computers(text("organization"))),
        "details" => reply(account.details(text("organization"), text("computer"))),
        "usage" => reply(account.usage(text("organization"), text("computer"))),
        "end-program" => reply(account.end_program(
            text("organization"),
            text("computer"),
            text("programKey"),
            text("programName"),
        )),
        "command" => {
            reply(account.command(text("organization"), text("computer"), text("command")))
        }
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

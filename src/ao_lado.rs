//! Liga as regras de `libs/ao_lado` ao RustDesk. O que é regra mora lá; aqui só a ponte.

use ao_lado::{
    access::{Grant, Switches},
    device,
    protocol::{self, Reply, Request, Transport},
    worker::Host,
};
use hbb_common::{
    config::Config,
    log,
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

struct Http(reqwest::blocking::Client);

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
    fn post(&self, request: &Request) -> Result<Reply, String> {
        let mut call = self
            .0
            .post(&request.url)
            .header("content-type", "application/json")
            .body(request.body.clone());
        if let Some(value) = &request.authorization {
            call = call.header("authorization", value);
        }
        let reply = call.send().map_err(|e| e.to_string())?;
        Ok(Reply {
            status: reply.status().as_u16(),
            body: reply.text().map_err(|e| e.to_string())?,
        })
    }
}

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

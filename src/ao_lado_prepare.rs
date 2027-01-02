//! O Windows por baixo de `ao_lado::prepare`.

use ao_lado::{
    prepare::{script, Facts, Surveyor},
    repair::{act_script, firewall_script, state_script, Act, Fixer, State},
    system_command::output,
};
use hbb_common::log;
use std::{
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

const LIMIT: Duration = Duration::from_secs(40);
/// Onde o Retaguarda e o Integra conversam.
const CLOUD: (&str, u16) = ("web.qualityautomacao.com.br", 443);

pub struct WindowsSurveyor;
pub struct WindowsFixer;

fn powershell(script: &str) -> Option<String> {
    let args = ["-NoProfile", "-NonInteractive", "-Command", script];
    output("powershell.exe", &args, LIMIT)
}

impl Surveyor for WindowsSurveyor {
    fn facts(&mut self) -> Option<Facts> {
        serde_json::from_str(powershell(&script())?.trim()).ok()
    }

    fn cloud(&self) -> bool {
        CLOUD.to_socket_addrs().map_or(false, |mut all| {
            all.any(|address| TcpStream::connect_timeout(&address, Duration::from_secs(4)).is_ok())
        })
    }
}

impl Fixer for WindowsFixer {
    fn state(&mut self) -> Option<State> {
        serde_json::from_str(powershell(&state_script())?.trim()).ok()
    }

    fn cut_by_private(&mut self) -> Option<Vec<String>> {
        serde_json::from_str(powershell(&firewall_script())?.trim()).ok()
    }

    fn act(&mut self, act: &Act) {
        // Dando errado, a leitura seguinte mostra que não mudou.
        if powershell(&act_script(act)).is_none() {
            log::warn!("Ao Lado: o Windows não terminou um conserto");
        }
    }
}

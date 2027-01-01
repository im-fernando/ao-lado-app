//! O Windows por baixo de `ao_lado::prepare`.

use ao_lado::{
    prepare::{script, Facts, Surveyor},
    system_command::output,
};
use std::{
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

const LIMIT: Duration = Duration::from_secs(40);
/// Onde o Retaguarda e o Integra conversam.
const CLOUD: (&str, u16) = ("web.qualityautomacao.com.br", 443);

pub struct WindowsSurveyor;

impl Surveyor for WindowsSurveyor {
    fn facts(&mut self) -> Option<Facts> {
        let script = script();
        let args = ["-NoProfile", "-NonInteractive", "-Command", &script];
        serde_json::from_str(output("powershell.exe", &args, LIMIT)?.trim()).ok()
    }

    fn cloud(&self) -> bool {
        CLOUD.to_socket_addrs().map_or(false, |mut all| {
            all.any(|address| TcpStream::connect_timeout(&address, Duration::from_secs(4)).is_ok())
        })
    }
}

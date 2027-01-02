//! O Windows por baixo de `ao_lado::boot`: há quanto tempo está ligado e o registro dele.

use ao_lado::{
    boot::{query, BootLog},
    system_command::output,
};
use std::time::Duration;
use windows::Win32::System::SystemInformation::GetTickCount64;

const LIMIT: Duration = Duration::from_secs(30);

const MONTH: Duration = Duration::from_secs(30 * 24 * 60 * 60);

pub struct WindowsLog;

impl BootLog for WindowsLog {
    fn up(&self) -> Duration {
        // SAFETY: só devolve um número.
        Duration::from_millis(unsafe { GetTickCount64() })
    }

    fn events(&self, within: Duration) -> Option<String> {
        let query = format!("/q:{}", query(within));
        // O mês inteiro só se lê uma vez; o de sempre é o desta partida.
        let most = if within > MONTH { "/c:1000" } else { "/c:40" };
        let args = ["qe", "System", &query, most, "/rd:true", "/f:xml"];
        output("wevtutil.exe", &args, LIMIT)
    }
}

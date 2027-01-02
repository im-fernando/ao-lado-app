//! O Windows por baixo de `ao_lado::boot`: há quanto tempo está ligado e o registro dele.

use ao_lado::{
    boot::{query, BootLog},
    evidence::Witness,
    system_command::output,
    tune::{Drive, Tuner as _},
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
        // O mês inteiro só se lê uma vez; o de sempre é o desta partida.
        let most = if within > MONTH { 800 } else { 40 };
        read("System", &query(within), most)
    }
}

fn read(log: &str, query: &str, most: u32) -> Option<String> {
    let query = format!("/q:{query}");
    let most = format!("/c:{most}");
    let args = ["qe", log, &query, &most, "/rd:true", "/f:xml"];
    output("wevtutil.exe", &args, LIMIT)
}

impl Witness for WindowsLog {
    fn events(&self, log: &str, query: &str, most: u32) -> Option<String> {
        read(log, query, most)
    }

    fn drives(&self) -> Vec<Drive> {
        crate::ao_lado_tune::WindowsTuner.drives()
    }
}

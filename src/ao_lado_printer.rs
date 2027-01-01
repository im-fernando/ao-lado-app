//! O Windows por baixo de `ao_lado::printer`: as filas, os aparelhos e o papel de teste.

use ao_lado::{
    printer::{act_script, look_script, Act, Printers, Seen},
    system_command::output,
};
use std::time::Duration;
use windows::{
    core::{HSTRING, PCWSTR, PWSTR},
    Win32::Graphics::Printing::{
        ClosePrinter, EndDocPrinter, EndPagePrinter, OpenPrinterW, StartDocPrinterW,
        StartPagePrinter, WritePrinter, DOC_INFO_1W, PRINTER_HANDLE,
    },
};

const LIMIT: Duration = Duration::from_secs(40);

pub struct WindowsPrinters;

fn powershell(script: &str) -> Option<String> {
    let args = ["-NoProfile", "-NonInteractive", "-Command", script];
    output("powershell.exe", &args, LIMIT)
}

/// Fecha sozinha, seja qual for o passo que falhar.
struct Open(PRINTER_HANDLE);
impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: aberta por `OpenPrinterW`, e fechada uma vez só.
        unsafe {
            ClosePrinter(self.0).ok();
        }
    }
}

impl Printers for WindowsPrinters {
    fn seen(&mut self) -> Option<Seen> {
        serde_json::from_str(powershell(&look_script())?.trim()).ok()
    }

    fn act(&mut self, act: &Act) -> Result<(), String> {
        match powershell(&act_script(act)) {
            Some(text) if text.trim_end().ends_with("feito") => Ok(()),
            _ => Err("O Windows não deixou fazer isto".to_owned()),
        }
    }

    fn raw(&mut self, queue: &str, bytes: &[u8]) -> Result<u32, String> {
        let refused = || "O Windows não aceitou a impressão de teste".to_owned();
        let name = HSTRING::from(queue);
        let mut title = wide("Teste do Ao Lado");
        let mut kind = wide("RAW");
        let size = u32::try_from(bytes.len()).map_err(|_| refused())?;
        let mut handle = PRINTER_HANDLE::default();
        // SAFETY: os textos vivem até o fim da função, e o tamanho é o dos bytes.
        unsafe {
            OpenPrinterW(PCWSTR(name.as_ptr()), &mut handle, None).map_err(|_| refused())?;
            let open = Open(handle);
            let document = DOC_INFO_1W {
                pDocName: PWSTR(title.as_mut_ptr()),
                pOutputFile: PWSTR::null(),
                pDatatype: PWSTR(kind.as_mut_ptr()),
            };
            let job = StartDocPrinterW(open.0, 1, &document);
            if job == 0 {
                return Err(refused());
            }
            let mut written = 0;
            let sent = StartPagePrinter(open.0).as_bool()
                && WritePrinter(open.0, bytes.as_ptr().cast(), size, &mut written).as_bool()
                && written == size;
            // Mesmo sem conseguir: documento aberto ficaria prendendo a fila.
            let _ = EndPagePrinter(open.0);
            let ended = EndDocPrinter(open.0).as_bool();
            if sent && ended {
                Ok(job)
            } else {
                Err(refused())
            }
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

//! O Windows por baixo de `ao_lado::weekly`: o aviso na tela de quem está usando, e o reinício.

use ao_lado::weekly::{Reply, Restarter};
use hbb_common::log;
use std::{
    sync::mpsc::{channel, RecvTimeoutError},
    time::{Duration, Instant},
};
use windows::{
    core::{Result as WindowsResult, HSTRING, PCWSTR},
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{
            AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES,
            SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
            TOKEN_QUERY,
        },
        System::{
            RemoteDesktop::{
                WTSActive, WTSEnumerateSessionsW, WTSFreeMemory, WTSSendMessageW, WTS_SESSION_INFOW,
            },
            Shutdown::{
                InitiateSystemShutdownExW, SHTDN_REASON_FLAG_PLANNED,
                SHTDN_REASON_MAJOR_APPLICATION, SHTDN_REASON_MINOR_MAINTENANCE,
            },
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
        UI::WindowsAndMessaging::{
            IDCANCEL, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_OKCANCEL, MB_SETFOREGROUND, MB_TOPMOST,
            MESSAGEBOX_RESULT,
        },
    },
};

/// O Windows mostra que vai reiniciar, e ainda dá tempo de a API ficar sabendo.
const LAST_CALL: u32 = 30;

pub struct WindowsRestarter;

/// Quem está com o Windows aberto agora, aqui ou por acesso remoto do próprio Windows.
fn sessions() -> WindowsResult<Vec<u32>> {
    let mut list: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
    let mut count = 0;
    // SAFETY: o Windows preenche a lista e o tamanho dela, e quem recebe devolve a memória.
    unsafe {
        WTSEnumerateSessionsW(None, 0, 1, &mut list, &mut count)?;
        let found = std::slice::from_raw_parts(list, count as usize)
            .iter()
            .filter(|session| session.State == WTSActive)
            .map(|session| session.SessionId)
            .collect();
        WTSFreeMemory(list as _);
        Ok(found)
    }
}

/// Espera a resposta, ou o prazo.
fn ask(session: u32, title: &str, text: &str, wait: Duration) -> WindowsResult<MESSAGEBOX_RESULT> {
    let (title, text) = (HSTRING::from(title), HSTRING::from(text));
    let bytes = |text: &HSTRING| (text.len() * 2) as u32;
    // O Enter de quem está digitando no PDV cai em Cancelar: por engano, adia.
    let style = MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST;
    let mut answer = MESSAGEBOX_RESULT(0);
    // SAFETY: os textos vivem até o fim da chamada, e o tamanho deles é em bytes.
    unsafe {
        WTSSendMessageW(
            None,
            session,
            PCWSTR(title.as_ptr()),
            bytes(&title),
            PCWSTR(text.as_ptr()),
            bytes(&text),
            style,
            wait.as_secs() as u32,
            &mut answer,
            true,
        )?;
    }
    Ok(answer)
}

/// O serviço pode reiniciar, mas o Windows só deixa se ele disser que vai.
fn allow_restart() -> WindowsResult<()> {
    let mut token = HANDLE::default();
    // SAFETY: tudo que se passa vive até o fim de cada chamada, e a chave é fechada.
    unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )?;
        let mut wanted = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Attributes: SE_PRIVILEGE_ENABLED,
                ..Default::default()
            }],
        };
        let done = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut wanted.Privileges[0].Luid)
            .and_then(|()| AdjustTokenPrivileges(token, false, Some(&wanted), 0, None, None));
        CloseHandle(token).ok();
        done
    }
}

impl Restarter for WindowsRestarter {
    fn warn(&self, title: &str, text: &str, wait: Duration) -> Reply {
        let failed = || Reply::Failed("Não deu para avisar na tela do posto.".to_owned());
        let sessions = match sessions() {
            Ok(sessions) => sessions,
            Err(e) => {
                log::error!("Ao Lado: não deu para ver quem usa o Windows: {}", e);
                return failed();
            }
        };
        // Parado na tela de entrar: não há quem avisar.
        if sessions.is_empty() {
            return Reply::Go;
        }
        let until = Instant::now() + wait;
        let (send, answers) = channel();
        for session in &sessions {
            let (session, send) = (*session, send.clone());
            let (title, text) = (title.to_owned(), text.to_owned());
            std::thread::spawn(move || send.send(ask(session, &title, &text, wait)).ok());
        }
        drop(send);
        let mut shown = sessions.len();
        loop {
            match answers.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Ok(IDCANCEL)) => return Reply::Postponed,
                // Concordou, ou o prazo dele acabou: o resto do tempo continua valendo.
                Ok(Ok(_)) => {}
                Ok(Err(e)) => {
                    log::error!("Ao Lado: o aviso de reinício não apareceu: {}", e);
                    shown -= 1;
                    if shown == 0 {
                        return failed();
                    }
                }
                Err(RecvTimeoutError::Timeout) => return Reply::Go,
                Err(RecvTimeoutError::Disconnected) => {
                    std::thread::sleep(until.saturating_duration_since(Instant::now()));
                    return Reply::Go;
                }
            }
        }
    }

    fn is_visited(&self) -> bool {
        !crate::Connection::alive_conns().is_empty()
    }

    fn restart(&self) -> Result<(), String> {
        let text = HSTRING::from("Reinício da semana. O sistema volta sozinho.");
        let reason = SHTDN_REASON_MAJOR_APPLICATION
            | SHTDN_REASON_MINOR_MAINTENANCE
            | SHTDN_REASON_FLAG_PLANNED;
        allow_restart()
            // SAFETY: o texto vive até o fim da chamada. O primeiro `false` é não fechar nada à força:
            // programa com trabalho aberto segura o reinício, e o banco fecha no tempo dele.
            .and_then(|()| unsafe {
                InitiateSystemShutdownExW(
                    None,
                    PCWSTR(text.as_ptr()),
                    LAST_CALL,
                    false,
                    true,
                    reason,
                )
            })
            .map_err(|e| format!("O Windows não deixou reiniciar: {}", e.message()))
    }
}

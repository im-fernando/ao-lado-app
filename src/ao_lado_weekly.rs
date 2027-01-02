//! O Windows por baixo de `ao_lado::weekly`: o aviso na tela de quem está usando, e o reinício.

use ao_lado::weekly::{Reply, Restarter, Running};
use hbb_common::log;
use std::{
    sync::mpsc::{channel, RecvTimeoutError},
    time::{Duration, Instant},
};
use windows::{
    core::{Result as WindowsResult, BOOL, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM},
        Security::{
            AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES,
            SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
            TOKEN_QUERY,
        },
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
            RemoteDesktop::{
                WTSActive, WTSEnumerateSessionsW, WTSFreeMemory, WTSSendMessageW, WTS_SESSION_INFOW,
            },
            Shutdown::{
                AbortSystemShutdownW, InitiateSystemShutdownExW, SHTDN_REASON_FLAG_PLANNED,
                SHTDN_REASON_MAJOR_APPLICATION, SHTDN_REASON_MINOR_MAINTENANCE,
            },
            Threading::{
                GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
                TerminateProcess, WaitForSingleObject, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
            GW_OWNER, IDCANCEL, IDOK, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK,
            MB_OKCANCEL, MB_SETFOREGROUND, MB_TOPMOST, MESSAGEBOX_RESULT, MESSAGEBOX_STYLE,
            WM_CLOSE,
        },
    },
};

/// O Windows mostra que vai reiniciar, e ainda dá tempo de a API ficar sabendo.
const LAST_CALL: u32 = 30;
/// Encerrado, o processo ainda leva um instante para sumir.
const ENDING_MS: u32 = 5_000;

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
    // O Enter de quem está digitando no PDV cai em Cancelar: por engano, adia.
    let style = MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONINFORMATION;
    show(session, title, text, style, Some(wait))
}

/// Sem `wait`, fica na tela até alguém fechar, e ninguém espera aqui.
fn show(
    session: u32,
    title: &str,
    text: &str,
    style: MESSAGEBOX_STYLE,
    wait: Option<Duration>,
) -> WindowsResult<MESSAGEBOX_RESULT> {
    let (title, text) = (HSTRING::from(title), HSTRING::from(text));
    let bytes = |text: &HSTRING| (text.len() * 2) as u32;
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
            style | MB_SETFOREGROUND | MB_TOPMOST,
            wait.map_or(0, |wait| wait.as_secs() as u32),
            &mut answer,
            wait.is_some(),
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

/// Um processo aberto por nós, que o Windows segura até soltarmos: o número não passa a ser de outro.
pub(crate) struct Process(HANDLE);

impl Process {
    pub(crate) fn open(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> WindowsResult<Self> {
        // SAFETY: só pede a chave do processo, que o `Drop` devolve.
        unsafe { OpenProcess(rights, false, pid) }.map(Self)
    }

    pub(crate) fn handle(&self) -> HANDLE {
        self.0
    }

    pub(crate) fn path(&self) -> WindowsResult<String> {
        let mut text = vec![0u16; 32 * 1024];
        let mut length = text.len() as u32;
        // SAFETY: o tamanho é o do vetor, e o Windows devolve quanto escreveu.
        unsafe {
            QueryFullProcessImageNameW(
                self.0,
                PROCESS_NAME_WIN32,
                PWSTR(text.as_mut_ptr()),
                &mut length,
            )?;
        }
        Ok(String::from_utf16_lossy(&text[..length as usize]))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: a chave é nossa, e só se devolve aqui.
        unsafe { CloseHandle(self.0) }.ok();
    }
}

pub(crate) fn pids(program: &str) -> WindowsResult<Vec<u32>> {
    let mut found = vec![];
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `entry` diz o próprio tamanho e vive até o fim, e a lista é devolvida.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut more = Process32FirstW(list, &mut entry).is_ok();
        while more {
            let name = &entry.szExeFile;
            let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            if String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case(program) {
                found.push(entry.th32ProcessID);
            }
            more = Process32NextW(list, &mut entry).is_ok();
        }
        CloseHandle(list).ok();
    }
    Ok(found)
}

/// Aperta o X das janelas principais do processo que vai em `pid`.
extern "system" fn press_close(window: HWND, pid: LPARAM) -> BOOL {
    let mut owner = 0;
    // SAFETY: janela que já fechou só faz estas chamadas falharem.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut owner));
        let is_main = GetWindow(window, GW_OWNER).map_or(true, |above| above.is_invalid());
        if owner as isize == pid.0 && is_main && IsWindowVisible(window).as_bool() {
            PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).ok();
        }
    }
    true.into()
}

/// Encerra, se ainda for o programa que se conferiu.
fn end(program: &Running) -> Result<(), String> {
    let rights = PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
    let process = Process::open(program.pid, rights).map_err(|e| e.message())?;
    let path = process.path().map_err(|e| e.message())?;
    if path != program.path {
        return Err("já era outro programa".to_owned());
    }
    // SAFETY: a chave vive até o fim da função.
    unsafe {
        TerminateProcess(process.0, 1).map_err(|e| e.message())?;
        if WaitForSingleObject(process.0, ENDING_MS) != WAIT_OBJECT_0 {
            return Err("o Windows não terminou de encerrar".to_owned());
        }
    }
    Ok(())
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
        let mut agreed = false;
        let over = |agreed| if agreed { Reply::Agreed } else { Reply::Go };
        loop {
            match answers.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Ok(IDCANCEL)) => return Reply::Postponed,
                // Concordou, ou o prazo dele acabou: o resto do tempo continua valendo.
                Ok(Ok(answer)) => agreed |= answer == IDOK,
                Ok(Err(e)) => {
                    log::error!("Ao Lado: o aviso de reinício não apareceu: {}", e);
                    shown -= 1;
                    if shown == 0 {
                        return failed();
                    }
                }
                Err(RecvTimeoutError::Timeout) => return over(agreed),
                Err(RecvTimeoutError::Disconnected) => {
                    std::thread::sleep(until.saturating_duration_since(Instant::now()));
                    return over(agreed);
                }
            }
        }
    }

    fn is_visited(&self) -> bool {
        !crate::Connection::alive_conns().is_empty()
    }

    fn restart(&self) -> Result<(), String> {
        let text = HSTRING::from("Reinício da semana. Quando o computador voltar, abra o PDV.");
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

    fn running(&self, program: &str) -> Vec<Running> {
        let pids = pids(program).unwrap_or_else(|e| {
            log::error!("Ao Lado: não deu para ver os programas abertos: {}", e);
            vec![]
        });
        pids.into_iter()
            .filter_map(|pid| {
                let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
                let path = process.path().ok()?;
                Some(Running { pid, path })
            })
            .collect()
    }

    fn ask_to_close(&self, program: &Running) {
        log::info!(
            "Ao Lado: pedindo para fechar {} ({})",
            program.path,
            program.pid
        );
        // SAFETY: `press_close` só lê o número. Este processo fica na mesma sessão de quem usa o Windows;
        // janela de outra sessão não aparece, e aí resta encerrar.
        if let Err(e) = unsafe { EnumWindows(Some(press_close), LPARAM(program.pid as isize)) } {
            log::error!("Ao Lado: não deu para pedir ao PDV que feche: {}", e);
        }
    }

    fn end(&self, program: &Running) {
        match end(program) {
            Ok(()) => log::info!("Ao Lado: encerrou {} ({})", program.path, program.pid),
            Err(e) => log::error!("Ao Lado: não encerrou {}: {}", program.path, e),
        }
    }

    fn is_in_use(&self) -> bool {
        sessions().map_or(false, |sessions| !sessions.is_empty())
    }

    fn give_up(&self) {
        log::warn!("Ao Lado: o Windows aceitou reiniciar e continua aberto");
        // SAFETY: só cancela o pedido. Passada a contagem, o Windows diz que não há o que cancelar.
        if let Err(e) = allow_restart().and_then(|()| unsafe { AbortSystemShutdownW(None) }) {
            log::info!("Ao Lado: o reinício não foi cancelado: {}", e);
        }
    }

    fn tell(&self, title: &str, text: &str) {
        for session in sessions().unwrap_or_default() {
            if let Err(e) = show(session, title, text, MB_OK | MB_ICONWARNING, None) {
                log::error!("Ao Lado: o recado do PDV não apareceu: {}", e);
            }
        }
    }
}

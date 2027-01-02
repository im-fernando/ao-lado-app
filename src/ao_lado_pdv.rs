//! O Windows por baixo de `ao_lado::pdv_load`: quantos objetos, e quanta memória, o PDV está usando.
//!
//! A conta de objetos de desenho só o próprio Windows da mesma sessão responde: "The handle must refer to
//! a process in the current session", diz a documentação de `GetGuiResources`. O vigia já roda na sessão de
//! quem usa o computador. PDV de outra sessão fica sem esses dois números, e nunca com zero.

use crate::ao_lado_weekly::{pids, Process};
use ao_lado::pdv_load::{Load, DEFAULT_LIMIT};
use hbb_common::log;
use windows::Win32::{
    Foundation::FILETIME,
    System::{
        ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        },
        SystemInformation::GetSystemTimeAsFileTime,
        Threading::{
            GetGuiResources, GetProcessHandleCount, GetProcessTimes, GET_GUI_RESOURCES_FLAGS,
            GR_GDIOBJECTS, GR_USEROBJECTS, PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
};
use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};

const QUOTAS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Windows";

/// Os abertos com este nome de arquivo. Quem confere a pasta é a regra.
pub fn loads(program: &str) -> Vec<Load> {
    let pids = pids(program).unwrap_or_else(|e| {
        log::error!("Ao Lado: não deu para ver os programas abertos: {}", e);
        vec![]
    });
    if pids.is_empty() {
        return vec![];
    }
    let gdi_limit = quota("GDIProcessHandleQuota");
    let user_limit = quota("USERProcessHandleQuota");
    pids.into_iter()
        .filter_map(|pid| {
            let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
            Some(Load {
                pid,
                path: process.path().ok()?,
                open_for: open_for(&process)?,
                gdi: objects(&process, GR_GDIOBJECTS),
                user: objects(&process, GR_USEROBJECTS),
                handles: handles(&process),
                memory: memory(&process),
                gdi_limit,
                user_limit,
            })
        })
        .collect()
}

/// Há posto em que alguém já aumentou.
fn quota(name: &str) -> u32 {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(QUOTAS)
        .and_then(|key| key.get_value::<u32, _>(name))
        .ok()
        .filter(|limit| *limit > 0)
        .unwrap_or(DEFAULT_LIMIT)
}

fn objects(process: &Process, kind: GET_GUI_RESOURCES_FLAGS) -> Option<u32> {
    // SAFETY: só lê, e a chave do processo vive até o fim da chamada.
    let count = unsafe { GetGuiResources(process.handle(), kind) };
    // Um programa com janela sempre tem algum: zero é de outra sessão, ou recusado.
    (count > 0).then_some(count)
}

fn handles(process: &Process) -> Option<u32> {
    let mut count = 0;
    // SAFETY: o Windows escreve um número em `count`.
    unsafe { GetProcessHandleCount(process.handle(), &mut count) }.ok()?;
    Some(count)
}

fn memory(process: &Process) -> Option<u64> {
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let mut told = PROCESS_MEMORY_COUNTERS_EX {
        cb: size,
        ..Default::default()
    };
    let at = &mut told as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS;
    // SAFETY: a versão maior começa igual à menor, e o tamanho diz qual das duas é.
    unsafe { GetProcessMemoryInfo(process.handle(), at, size) }.ok()?;
    Some(told.PrivateUsage as u64)
}

fn open_for(process: &Process) -> Option<u64> {
    let (mut began, mut ended, mut kernel, mut user) = Default::default();
    // SAFETY: o Windows preenche as quatro horas.
    let now = unsafe {
        GetProcessTimes(
            process.handle(),
            &mut began,
            &mut ended,
            &mut kernel,
            &mut user,
        )
        .ok()?;
        GetSystemTimeAsFileTime()
    };
    Some(ticks(now).saturating_sub(ticks(began)) / 10_000_000)
}

/// Em cem bilionésimos de segundo.
fn ticks(time: FILETIME) -> u64 {
    u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
}

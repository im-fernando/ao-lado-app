//! As duas coisas do Windows de que a porta do banco precisa. Moram aqui, e não junto do resto do
//! sistema, para se provarem num Windows de verdade sem montar o programa inteiro.

use crate::{database::Postgres, system_command::output};
use std::{
    ffi::{c_void, OsStr},
    os::windows::ffi::OsStrExt,
    path::Path,
    time::Duration,
};

const LIMIT: Duration = Duration::from_secs(20);

const OWNER_GROUP_AND_ACCESS: u32 = 1 | 2 | 4;
/// As permissões que vêm da pasta continuam dizendo que vêm dela.
const INHERITS: u16 = 0x0100 | 0x0400;
const ADJUST_AND_QUERY: u32 = 0x20 | 0x8;
const ENABLED: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Privilege {
    count: u32,
    low: u32,
    high: i32,
    attributes: u32,
}

// A `winapi` declara `ReplaceFileW` sem resposta, e é a resposta que diz se trocou.
#[link(name = "kernel32")]
extern "system" {
    fn ReplaceFileW(
        replaced: *const u16,
        replacement: *const u16,
        backup: *const u16,
        flags: u32,
        exclude: *mut c_void,
        reserved: *mut c_void,
    ) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
}
#[link(name = "advapi32")]
extern "system" {
    fn GetFileSecurityW(
        file: *const u16,
        what: u32,
        found: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetFileSecurityW(file: *const u16, what: u32, security: *mut c_void) -> i32;
    fn SetSecurityDescriptorControl(security: *mut c_void, which: u16, bits: u16) -> i32;
    fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
    fn LookupPrivilegeValueW(system: *const u16, name: *const u16, id: *mut u32) -> i32;
    fn AdjustTokenPrivileges(
        token: *mut c_void,
        disable_all: i32,
        new: *const Privilege,
        size: u32,
        old: *mut Privilege,
        old_size: *mut u32,
    ) -> i32;
}

/// Põe `new` no lugar de `file` de uma vez, com o dono e as permissões que `file` tinha.
///
/// O `rename` daria ao arquivo as da pasta. O `ReplaceFileW` guarda quase todas: troca o dono pelo de
/// quem gravou e repete uma permissão. Por isso o que havia volta inteiro em seguida.
pub fn replace_file(new: &Path, file: &Path) -> std::io::Result<()> {
    let (new, file) = (wide(new.as_os_str()), wide(file.as_os_str()));
    let security = security_of(&file);
    let done = unsafe {
        ReplaceFileW(
            file.as_ptr(),
            new.as_ptr(),
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if done == 0 {
        return Err(std::io::Error::last_os_error());
    }
    if let Some(mut security) = security {
        // Não deu: o arquivo já é o certo, e o PostgreSQL o lê. Só o dono ficaria diferente.
        as_restorer(|| unsafe {
            let security = security.as_mut_ptr().cast();
            SetSecurityDescriptorControl(security, INHERITS, INHERITS);
            SetFileSecurityW(file.as_ptr(), OWNER_GROUP_AND_ACCESS, security);
        });
    }
    Ok(())
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

/// Dono, grupo e permissões. Em `u64`: o Windows pede o começo alinhado.
fn security_of(file: &[u16]) -> Option<Vec<u64>> {
    let mut size = 0;
    unsafe {
        let none = std::ptr::null_mut();
        GetFileSecurityW(file.as_ptr(), OWNER_GROUP_AND_ACCESS, none, 0, &mut size);
        if size == 0 {
            return None;
        }
        let mut found = vec![0_u64; (size as usize + 7) / 8];
        let place = found.as_mut_ptr().cast();
        let done = GetFileSecurityW(
            file.as_ptr(),
            OWNER_GROUP_AND_ACCESS,
            place,
            size,
            &mut size,
        );
        (done != 0).then_some(found)
    }
}

/// Dar um arquivo a outro dono pede um privilégio que o SYSTEM tem, mas desligado. Liga só para isto.
fn as_restorer(work: impl FnOnce()) {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), ADJUST_AND_QUERY, &mut token) == 0 {
            return work();
        }
        let name = wide(OsStr::new("SeRestorePrivilege"));
        let (mut id, mut old, mut size) = ([0_u32; 2], Privilege::default(), 0);
        let found = LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), id.as_mut_ptr()) != 0;
        let bytes = std::mem::size_of::<Privilege>() as u32;
        if found {
            let on = Privilege {
                count: 1,
                low: id[0],
                high: id[1] as i32,
                attributes: ENABLED,
            };
            AdjustTokenPrivileges(token, 0, &on, bytes, &mut old, &mut size);
        }
        work();
        // Volta ao que era. Nada tinha mudado, `count` é zero.
        if old.count > 0 {
            AdjustTokenPrivileges(
                token,
                0,
                &old,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
        }
        CloseHandle(token);
    }
}

/// Relê os arquivos de configuração. Ninguém é desconectado.
pub fn reload_database(database: &Postgres) -> Result<(), String> {
    let refused = "O banco não releu o arquivo. Ele vale quando o banco reiniciar.";
    let data = database.data.as_ref().ok_or(refused)?;
    let program = database.psql.with_file_name("pg_ctl.exe");
    let (program, data) = (program.to_string_lossy(), data.to_string_lossy());
    output(&program, &["reload", "-D", &data], LIMIT)
        .map(|_| ())
        .ok_or_else(|| refused.to_owned())
}

//! O registro deste computador na organização, guardado em disco.

use crate::ticket::parse_public_key;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Registration {
    pub api: String,
    pub computer_id: String,
    pub device_token: String,
    pub ticket_public_key: String,
}

impl Registration {
    pub fn public_key(&self) -> Option<[u8; 32]> {
        parse_public_key(&self.ticket_public_key)
    }
}

#[derive(Debug)]
pub enum Enrollment {
    /// Nunca foi registrado: funciona como o RustDesk de sempre.
    None,
    Registered(Registration),
    /// Existe e não deu para ler. Recusa todo mundo: voltar à senha antiga abriria por outra porta.
    Unreadable,
}

/// Da máquina, e não do usuário: quem recebe a conexão é o serviço.
pub fn default_path() -> PathBuf {
    #[cfg(windows)]
    let base =
        PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| "C:\\ProgramData".into()))
            .join("AoLado");
    #[cfg(target_os = "macos")]
    let base = PathBuf::from("/Library/Application Support/AoLado");
    #[cfg(not(any(windows, target_os = "macos")))]
    let base = PathBuf::from("/etc/ao-lado");
    base.join("registro.json")
}

pub fn load(path: &Path) -> Enrollment {
    match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<Registration>(&bytes) {
            Ok(r) if r.public_key().is_some() => Enrollment::Registered(r),
            _ => Enrollment::Unreadable,
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Enrollment::None,
        Err(_) => Enrollment::Unreadable,
    }
}

pub fn save(path: &Path, registration: &Registration) -> io::Result<()> {
    replace(
        path,
        &serde_json::to_vec_pretty(registration)?,
        Readers::Administrators,
    )
}

/// Quem pode ler o que fica na pasta. Escrever, só administrador.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Readers {
    Administrators,
    Everyone,
}

/// Troca o arquivo de uma vez: quem lê no meio vê o antigo ou o novo, nunca um pedaço.
pub(crate) fn replace(path: &Path, content: &[u8], readers: Readers) -> io::Result<()> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "pasta do registro"))?;
    fs::create_dir_all(folder)?;
    // Antes de escrever: o arquivo já nasce fechado, sem um instante legível por qualquer um.
    restrict(folder, readers)?;
    let draft = path.with_extension("novo");
    match fs::remove_file(&draft) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&draft)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    fs::rename(draft, path)
}

/// Quem troca a chave pública daqui passa a fabricar passe, então só administrador mexe.
#[cfg(windows)]
fn restrict(folder: &Path, readers: Readers) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // Pelos números, porque o nome dos grupos muda com o idioma do Windows.
    const SYSTEM: &str = "*S-1-5-18:(OI)(CI)F";
    const ADMINISTRATORS: &str = "*S-1-5-32-544:(OI)(CI)F";
    let icacls =
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .join("System32")
            .join("icacls.exe");
    const USERS: &str = "*S-1-5-32-545:(OI)(CI)RX";
    let mut access = vec!["/inheritance:r", "/grant:r", SYSTEM, ADMINISTRATORS];
    if readers == Readers::Everyone {
        access.push(USERS);
    }
    access.push("/Q");
    let steps: [&[&str]; 3] = [
        // Um usuário comum pode ter criado a pasta antes, e dono de pasta muda a permissão dela.
        &["/setowner", "*S-1-5-32-544", "/T", "/Q"],
        &["/reset", "/T", "/Q"],
        &access,
    ];
    for args in steps {
        let done = std::process::Command::new(&icacls)
            .arg(folder)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        if !done.status.success() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "não foi possível proteger a pasta do registro",
            ));
        }
    }
    Ok(())
}

#[cfg(unix)]
fn restrict(folder: &Path, readers: Readers) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = match readers {
        Readers::Administrators => 0o700,
        Readers::Everyone => 0o755,
    };
    fs::set_permissions(folder, fs::Permissions::from_mode(mode))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ao-lado-{}-{name}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        dir.join("registro.json")
    }

    fn sample() -> Registration {
        let api: serde_json::Value =
            serde_json::from_str(include_str!("../fixtures/api-ticket.json")).unwrap();
        Registration {
            api: "https://exemplo.test".into(),
            computer_id: "pc-1".into(),
            device_token: "t".into(),
            ticket_public_key: api["publicKey"].as_str().unwrap().into(),
        }
    }

    #[test]
    fn guarda_le_e_troca_o_registro() {
        let path = place("ida-e-volta");
        assert!(matches!(load(&path), Enrollment::None));
        save(&path, &sample()).unwrap();
        let other = Registration {
            computer_id: "pc-2".into(),
            ..sample()
        };
        save(&path, &other).unwrap();
        assert!(matches!(load(&path), Enrollment::Registered(r) if r == other));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn registro_estragado_nao_vira_computador_sem_registro() {
        let path = place("estragado");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bad_key = Registration {
            ticket_public_key: "xx".into(),
            ..sample()
        };
        for content in [
            String::new(),
            "{}".into(),
            serde_json::to_string(&bad_key).unwrap(),
        ] {
            fs::write(&path, content).unwrap();
            assert!(matches!(load(&path), Enrollment::Unreadable));
        }
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

//! O Windows por baixo de `ao_lado::station`: os serviços do webPosto, como o sistema os vê.

use ao_lado::station::{Part, Service, State, Station};
use hbb_common::sysinfo::{Pid, ProcessRefreshKind, System};
use std::{
    collections::HashMap,
    ffi::OsStr,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows_service::{
    service::{ServiceAccess, ServiceState, ServiceStatus},
    service_manager::{ServiceManager, ServiceManagerAccess},
    Error,
};
use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};

const ROOT: &str = r"C:\Quality";
const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";
/// Serviço instalado agora aparece em até isto.
const LIST_EVERY: Duration = Duration::from_secs(5 * 60);
const ALREADY_RUNNING: i32 = 1056;
/// `ServiceStartType::AutoStart`, no registro do Windows.
const AUTOMATIC: u32 = 2;

pub struct WebPosto {
    /// Programa, em minúsculas, para nome do serviço.
    names: HashMap<String, String>,
    listed_at: Option<Instant>,
    system: System,
}

impl WebPosto {
    pub fn new() -> Self {
        Self {
            names: HashMap::new(),
            listed_at: None,
            system: System::new(),
        }
    }

    fn name(&mut self, part: &Part) -> Option<String> {
        if self.listed_at.map_or(true, |at| at.elapsed() > LIST_EVERY) {
            self.names = installed().unwrap_or_default();
            self.listed_at = Some(Instant::now());
        }
        part.programs.iter().find_map(|p| self.names.get(*p)).cloned()
    }

    fn is_open(&self, program: &str) -> bool {
        self.system
            .processes()
            .values()
            .any(|p| p.name().eq_ignore_ascii_case(program))
    }

    fn look(&mut self) {
        // Só os nomes: medir cada processo pesa em computador fraco.
        self.system
            .refresh_processes_specifics(ProcessRefreshKind::new());
    }
}

/// O registro diz que programa cada serviço abre.
fn installed() -> Option<HashMap<String, String>> {
    let services = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(SERVICES).ok()?;
    let mut names = HashMap::new();
    for name in services.enum_keys().flatten() {
        let Ok(service) = services.open_subkey(&name) else {
            continue;
        };
        let Ok(command) = service.get_value::<String, _>("ImagePath") else {
            continue;
        };
        if let Some(program) = program(&command) {
            names.entry(program).or_insert(name);
        }
    }
    Some(names)
}

/// `"C:\Program Files\x\pg_ctl.exe" runservice -N ...` para `pg_ctl.exe`.
fn program(command: &str) -> Option<String> {
    let command = command.to_lowercase().replace('/', "\\");
    let end = command.find(".exe")? + ".exe".len();
    command[..end].rsplit(['\\', '"']).next().map(str::to_owned)
}

/// `"C:\PG\bin\pg_ctl.exe" runservice -N "x" -D "C:\PG\data" -w`: o psql ao lado, e a pasta de dados.
fn postgres(command: &str) -> Option<(PathBuf, Option<PathBuf>)> {
    let end = command.to_lowercase().find(".exe")? + ".exe".len();
    let program = Path::new(command.get(..end)?.trim_start_matches('"'));
    let data = command.get(end..)?.split_once("-D").map(|(_, rest)| {
        let rest = rest.trim_start();
        let path = match rest.strip_prefix('"') {
            Some(quoted) => quoted.split('"').next(),
            None => rest.split_whitespace().next(),
        };
        PathBuf::from(path.unwrap_or_default())
    });
    Some((program.with_file_name("psql.exe"), data))
}

fn automatic(name: &str) -> bool {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(format!("{SERVICES}\\{name}"))
        .and_then(|key| key.get_value::<u32, _>("Start"))
        .is_ok_and(|start| start == AUTOMATIC)
}

fn open(name: &str, access: ServiceAccess) -> Result<windows_service::service::Service, Error> {
    ServiceManager::local_computer(None::<&OsStr>, ServiceManagerAccess::CONNECT)?
        .open_service(name, access)
}

fn status(name: &str) -> Option<ServiceStatus> {
    open(name, ServiceAccess::QUERY_STATUS)
        .and_then(|service| service.query_status())
        .ok()
}

fn state(name: &str) -> State {
    match status(name).map(|s| s.current_state) {
        Some(ServiceState::Running | ServiceState::PausePending | ServiceState::Paused) => {
            State::Running
        }
        Some(ServiceState::StartPending | ServiceState::ContinuePending) => State::Starting,
        Some(ServiceState::StopPending) => State::Stopping,
        Some(ServiceState::Stopped) => State::Stopped,
        None => State::Missing,
    }
}

fn wait(name: &str, limit: Duration, done: impl Fn(State) -> bool) -> State {
    let start = Instant::now();
    loop {
        let now = state(name);
        if done(now) || start.elapsed() > limit {
            return now;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

impl Station for WebPosto {
    fn root(&self) -> Option<PathBuf> {
        let root = Path::new(ROOT);
        root.join("LOG").is_dir().then(|| root.to_owned())
    }

    fn service(&mut self, part: &Part) -> Service {
        let Some(name) = self.name(part) else {
            // O PDV não é serviço: alguém abre. Fechado, some, porque pode nem existir aqui.
            let open = part.programs.iter().any(|p| self.is_open(p));
            return Service {
                state: if open { State::Running } else { State::Missing },
                automatic: false,
            };
        };
        Service {
            state: state(&name),
            automatic: automatic(&name),
        }
    }

    fn start(&mut self, part: &Part) -> Result<(), String> {
        let name = self.name(part).ok_or("O serviço não está instalado.")?;
        let asked = open(&name, ServiceAccess::START).and_then(|s| s.start::<&OsStr>(&[]));
        match asked {
            Ok(()) => {}
            // O próprio Windows ligou de novo, pela recuperação do serviço.
            Err(Error::Winapi(e)) if e.raw_os_error() == Some(ALREADY_RUNNING) => {}
            Err(Error::Winapi(e)) => return Err(format!("O Windows não ligou o serviço: {e}")),
            Err(e) => return Err(format!("O Windows não ligou o serviço: {e}")),
        }
        match wait(&name, Duration::from_secs(20), |s| s == State::Running) {
            State::Running => Ok(()),
            State::Starting => Err("Continua iniciando. O vigia tenta de novo.".to_owned()),
            _ => Err("O serviço ligou e parou de novo.".to_owned()),
        }
    }

    fn kill(&mut self, part: &Part) -> Result<(), String> {
        let name = self.name(part).ok_or("O serviço não está instalado.")?;
        // Pede por bem: o Pay só fecha o Java, e solta a porta dele, quando para direito.
        if state(&name) == State::Running {
            let _ = open(&name, ServiceAccess::STOP).and_then(|s| s.stop());
            if wait(&name, Duration::from_secs(15), |s| s == State::Stopped) == State::Stopped {
                return Ok(());
            }
        }
        let main = status(&name)
            .and_then(|s| s.process_id)
            .filter(|pid| *pid != 0)
            .map(Pid::from_u32);
        if let Some(main) = main {
            self.look();
            let children = self
                .system
                .processes()
                .iter()
                .filter(|(_, p)| p.parent() == Some(main))
                .map(|(pid, _)| *pid);
            let targets: Vec<_> = std::iter::once(main).chain(children).collect();
            for pid in targets {
                if let Some(process) = self.system.process(pid) {
                    process.kill();
                }
            }
        }
        match wait(&name, Duration::from_secs(15), |s| s == State::Stopped) {
            State::Stopped | State::Running => Ok(()),
            _ => Err("O Windows não deixou encerrar o processo.".to_owned()),
        }
    }

    fn updating(&mut self) -> bool {
        self.look();
        self.system.processes().values().any(|p| {
            let name = p.name().to_lowercase();
            name.starts_with("atualizar") || name.starts_with("setuppdv")
        })
    }

    fn database(&mut self) -> Option<(PathBuf, u16)> {
        let name = self.name(ao_lado::station::part("database")?)?;
        let command: String = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(format!("{SERVICES}\\{name}"))
            .and_then(|key| key.get_value("ImagePath"))
            .ok()?;
        let (psql, data) = postgres(&command)?;
        let config = data.and_then(|d| std::fs::read(d.join("postgresql.conf")).ok());
        let port = config.map_or(5432, |c| ao_lado::database::port(&String::from_utf8_lossy(&c)));
        psql.is_file().then_some((psql, port))
    }
}

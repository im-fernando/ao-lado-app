//! O Windows por baixo de `ao_lado::station`: os serviços do webPosto, como o sistema os vê.

use ao_lado::{
    activity::Desk,
    database::Postgres,
    pay::{listening_pid, Antivirus, Firewall, Listener, Owner},
    pdv_load::Load,
    station::{part, Part, Service, State, Station},
    system_command::output,
};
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
const DATABASE: &str = "postgres.exe";
const ALREADY_RUNNING: i32 = 1056;
const FIREWALL: &str = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy";
/// A pasta do registro de cada tipo de rede, e o nome dele nas regras. A privada é a `Standard`.
const NETWORKS: [(&str, &str); 3] = [
    ("DomainProfile", "Domain"),
    ("StandardProfile", "Private"),
    ("PublicProfile", "Public"),
];
const RULE: &str = "name=Ao Lado: Pay do webPosto";
/// Todas as faixas de rede de dentro: a maquininha pode estar em outra que não a do servidor.
const INSIDE: &str = "remoteip=10.0.0.0/8,172.16.0.0/12,192.168.0.0/16";
const SERVICES_FOLDER: &str = r"C:\Quality\Services";
const LIMIT: Duration = Duration::from_secs(20);
/// Só acontecimento dos últimos 30 dias na pasta do webPosto, e que outro antivírus existe.
const ANTIVIRUS: &str = r#"[Console]::OutputEncoding=[Text.Encoding]::UTF8;$ErrorActionPreference='SilentlyContinue';$d=Get-MpThreatDetection|?{$_.InitialDetectionTime -gt (Get-Date).AddDays(-30) -and ($_.Resources -join ' ') -match '\\Quality\\'}|sort InitialDetectionTime|select -Last 1;if($d){$r=($d.Resources|?{$_ -match '\\Quality\\'}|select -First 1);'removed='+($r -replace '^.*\\','')+'|'+$d.InitialDetectionTime.ToString('dd/MM')};$a=Get-CimInstance -Namespace root/SecurityCenter2 -ClassName AntiVirusProduct|?{$_.displayName -notmatch 'Defender'}|select -First 1;if($a){'other='+$a.displayName}"#;
/// `ServiceStartType::AutoStart`, no registro do Windows.
const AUTOMATIC: u32 = 2;

pub struct WebPosto {
    /// Programa, em minúsculas, para nome do serviço.
    names: HashMap<String, Vec<String>>,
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
        let found: Vec<_> = part
            .programs
            .iter()
            .filter_map(|p| self.names.get(*p))
            .flatten()
            .collect();
        // Parado ao lado de um que roda é sobra de outra instalação: quem responde é o que roda.
        found
            .iter()
            .find(|name| found.len() > 1 && state(name) == State::Running)
            .or(found.first())
            .map(|name| (*name).clone())
    }

    /// O programa que atende pelo Pay: o Java que o serviço abriu.
    fn pay_program(&mut self) -> Option<String> {
        let name = self.name(ao_lado::station::part("pay")?)?;
        let main = Pid::from_u32(status(&name)?.process_id.filter(|pid| *pid != 0)?);
        self.system.refresh_processes();
        let processes = self.system.processes();
        let child = processes
            .values()
            .find(|p| p.parent() == Some(main) && p.name().to_lowercase().starts_with("java"));
        let program = child.or_else(|| processes.get(&main))?.exe();
        // Vazio quando o Windows não deixa ver o caminho.
        Some(program.to_string_lossy().into_owned()).filter(|path| !path.is_empty())
    }

    fn is_open(&self, program: &str) -> bool {
        self.system
            .processes()
            .values()
            .any(|p| p.name().eq_ignore_ascii_case(program))
    }

    /// O processo aberto a partir deste arquivo. Sem saber a pasta, vale o nome.
    fn running(&self, path: &Path) -> Option<Pid> {
        let same = |a: &Path, b: &Path| {
            a.to_string_lossy()
                .eq_ignore_ascii_case(&b.to_string_lossy())
        };
        let name = path.file_name()?.to_string_lossy().into_owned();
        self.system
            .processes()
            .iter()
            .filter(|(_, p)| p.name().eq_ignore_ascii_case(&name))
            .find(|(_, p)| p.exe().as_os_str().is_empty() || same(p.exe(), path))
            .map(|(pid, _)| *pid)
    }

    fn look(&mut self) {
        // Só os nomes: medir cada processo pesa em computador fraco.
        self.system
            .refresh_processes_specifics(ProcessRefreshKind::new());
    }
}

fn powershell(script: &str) -> Option<String> {
    let args = ["-NoProfile", "-NonInteractive", "-Command", script];
    output("powershell.exe", &args, LIMIT)
}

fn netsh(args: &[&str]) -> bool {
    let all = [&["advfirewall", "firewall"], args].concat();
    output("netsh.exe", &all, LIMIT).is_some()
}

/// O registro diz que programa cada serviço abre.
/// Mais de um serviço pode abrir o mesmo programa: há posto com dois PostgreSQL.
fn installed() -> Option<HashMap<String, Vec<String>>> {
    let services = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(SERVICES)
        .ok()?;
    let mut names: HashMap<_, Vec<_>> = HashMap::new();
    for name in services.enum_keys().flatten() {
        let Ok(service) = services.open_subkey(&name) else {
            continue;
        };
        let Ok(command) = service.get_value::<String, _>("ImagePath") else {
            continue;
        };
        if let Some(program) = program(&command) {
            names.entry(program).or_default().push(name);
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

/// O arquivo do programa de um serviço.
fn service_program(name: &str) -> Option<PathBuf> {
    let command: String = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(format!("{SERVICES}\\{name}"))
        .and_then(|key| key.get_value("ImagePath"))
        .ok()?;
    let end = command.to_lowercase().find(".exe")? + ".exe".len();
    Some(PathBuf::from(command.get(..end)?.trim_start_matches('"')))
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
        let mut told = state(&name);
        // Ligado por fora do serviço, como depois de uma partida que demorou, o banco roda e o Windows
        // diz que ele parou.
        if part.key == "database" && told == State::Stopped && self.is_open(DATABASE) {
            told = State::Running;
        }
        Service {
            state: told,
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
        // Antes de pedir: a biblioteca só diz o processo de quem está rodando. Preso em "parando", ele
        // vinha vazio, e nada era encerrado.
        let mut main = status(&name)
            .and_then(|s| s.process_id)
            .filter(|pid| *pid != 0)
            .map(Pid::from_u32);
        // Pede por bem: o Pay só fecha o Java, e solta a porta dele, quando para direito.
        if state(&name) == State::Running {
            let _ = open(&name, ServiceAccess::STOP).and_then(|s| s.stop());
            if wait(&name, Duration::from_secs(15), |s| s == State::Stopped) == State::Stopped {
                return Ok(());
            }
        }
        self.look();
        if main.is_none() {
            main = service_program(&name).and_then(|path| self.running(&path));
        }
        let mut targets = vec![];
        if let Some(main) = main {
            let children = self
                .system
                .processes()
                .iter()
                .filter(|(_, p)| p.parent() == Some(main))
                .map(|(pid, _)| *pid);
            targets.push(main);
            targets.extend(children);
        }
        for pid in &targets {
            if let Some(process) = self.system.process(*pid) {
                process.kill();
            }
        }
        match wait(&name, Duration::from_secs(15), |s| s == State::Stopped) {
            // Rodando: a recuperação do próprio Windows já ligou de novo.
            State::Stopped | State::Running => return Ok(()),
            _ => {}
        }
        self.look();
        Err(if targets.is_empty() {
            "O serviço está preso, e não achei o processo dele.".to_owned()
        } else if targets
            .iter()
            .any(|pid| self.system.process(*pid).is_some())
        {
            "O processo está preso dentro do Windows. Só reiniciando o computador.".to_owned()
        } else {
            "O processo foi encerrado, mas o Windows ainda mostra o serviço parando.".to_owned()
        })
    }

    fn updating(&mut self) -> bool {
        self.look();
        self.system.processes().values().any(|p| {
            let name = p.name().to_lowercase();
            ao_lado::station::is_installer(&name)
        })
    }

    fn program(&mut self, part: &Part) -> Option<PathBuf> {
        service_program(&self.name(part)?)
    }

    fn file_version(&self, file: &Path) -> Option<String> {
        crate::ao_lado_machine::file_version(file)
    }

    fn databases(&mut self) -> Vec<Postgres> {
        self.look();
        let services = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(SERVICES);
        let Ok(services) = services else {
            return vec![];
        };
        let programs = ao_lado::station::part("database").map_or(&[][..], |p| p.programs);
        // Todos, e não o primeiro: há posto com dois, e só um deles é o do webPosto.
        services
            .enum_keys()
            .flatten()
            .filter_map(|name| {
                let service = services.open_subkey(&name).ok()?;
                let command: String = service.get_value("ImagePath").ok()?;
                let program = program(&command)?;
                if !programs.contains(&program.as_str()) {
                    return None;
                }
                let (psql, data) = postgres(&command)?;
                let open = || self.running(&psql.with_file_name(DATABASE)).is_some();
                if state(&name) != State::Running && !open() {
                    return None;
                }
                let config = data
                    .as_ref()
                    .and_then(|d| std::fs::read(d.join("postgresql.conf")).ok());
                let port = config.map_or(5432, |c| {
                    ao_lado::database::port(&String::from_utf8_lossy(&c))
                });
                psql.is_file().then_some(Postgres { psql, port, data })
            })
            .collect()
    }

    fn reload_database(&mut self, database: &Postgres) -> Result<(), String> {
        let refused = "O banco não releu o arquivo. Ele vale quando o banco reiniciar.";
        let data = database.data.as_ref().ok_or(refused)?;
        let program = database.psql.with_file_name("pg_ctl.exe");
        let (program, data) = (program.to_string_lossy(), data.to_string_lossy());
        output(&program, &["reload", "-D", &data], LIMIT)
            .map(|_| ())
            .ok_or_else(|| refused.to_owned())
    }

    /// O `rename` do Windows daria ao arquivo as permissões da pasta, e o PostgreSQL poderia não o ler.
    fn replace_file(&mut self, new: &Path, file: &Path) -> std::io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        let wide =
            |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain(Some(0)).collect() };
        let (new, file) = (wide(new), wide(file));
        let done = unsafe {
            winapi::um::winbase::ReplaceFileW(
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
        Ok(())
    }

    fn listener(&mut self, port: u16) -> Option<Listener> {
        let pid = listening_pid(&output("netstat.exe", &["-ano", "-p", "TCP"], LIMIT)?, port)?;
        let service = ao_lado::station::part("pay")
            .and_then(|part| self.name(part))
            .and_then(|name| status(&name)?.process_id);
        // Precisa da linha de comando, que o olhar rápido não traz.
        self.system.refresh_processes();
        let Some(process) = self.system.process(Pid::from_u32(pid)) else {
            // O 4 é o próprio Windows, quase sempre pelo servidor de páginas dele.
            let program = if pid == 4 {
                "o próprio Windows (IIS)".to_owned()
            } else {
                format!("o processo {pid}")
            };
            return Some(Listener {
                pid,
                program,
                owner: Owner::Other,
            });
        };
        // O serviço abre o Java, às vezes por um intermediário.
        let mut above = Some(Pid::from_u32(pid));
        let mut ours = false;
        for _ in 0..4 {
            let Some(at) = above else { break };
            ours |= service.is_some_and(|service| service != 0 && at.as_u32() == service);
            above = self.system.process(at).and_then(|p| p.parent());
        }
        let java = process.name().to_lowercase().starts_with("java");
        let command = process.cmd().join(" ").to_lowercase();
        let owner = if ours {
            Owner::Pay
        } else if java && command.contains("webpostopay") {
            Owner::Leftover
        } else {
            Owner::Other
        };
        let program = if pid == 4 {
            "o próprio Windows (IIS)".to_owned()
        } else {
            process.name().to_owned()
        };
        Some(Listener {
            pid,
            program,
            owner,
        })
    }

    fn end_process(&mut self, pid: u32) -> Result<(), String> {
        self.look();
        let process = self.system.process(Pid::from_u32(pid));
        match process.map(|p| p.kill()) {
            Some(false) => Err("O Windows não deixou encerrar o Pay antigo.".to_owned()),
            _ => Ok(()),
        }
    }

    fn firewall(&mut self) -> Firewall {
        let Ok(policy) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(FIREWALL) else {
            return Firewall::default();
        };
        let on = |folder: &str| {
            policy
                .open_subkey(folder)
                .and_then(|key| key.get_value::<u32, _>("EnableFirewall"))
                .map_or(true, |on| on != 0)
        };
        let rules = policy.open_subkey("FirewallRules").map(|key| {
            key.enum_values()
                .flatten()
                .map(|(_, value)| value.to_string().trim_matches('"').to_owned())
                .collect()
        });
        Firewall {
            on: NETWORKS
                .iter()
                .filter(|(folder, _)| on(folder))
                .map(|(_, name)| *name)
                .collect(),
            rules: rules.unwrap_or_default(),
            pay: self.pay_program(),
        }
    }

    fn open_port(&mut self, port: u16) -> Result<(), String> {
        if let Some(program) = self.pay_program() {
            netsh(&[
                "delete",
                "rule",
                "name=all",
                "dir=in",
                &format!("program={program}"),
            ]);
        }
        netsh(&["delete", "rule", RULE]);
        let port = format!("localport={port}");
        let rule = [
            "add",
            "rule",
            RULE,
            "dir=in",
            "action=allow",
            "protocol=TCP",
            &port,
            INSIDE,
            "profile=any",
        ];
        if netsh(&rule) {
            Ok(())
        } else {
            Err("O Windows não deixou criar a regra no firewall.".to_owned())
        }
    }

    fn antivirus(&mut self) -> Antivirus {
        let text = powershell(ANTIVIRUS).unwrap_or_default();
        let find = |key: &str| {
            text.lines()
                .find_map(|line| line.trim().strip_prefix(key))
                .map(str::to_owned)
        };
        Antivirus {
            removed: find("removed=").and_then(|found| {
                let (file, when) = found.split_once('|')?;
                Some((file.to_owned(), when.to_owned()))
            }),
            other: find("other="),
        }
    }

    fn trust_services(&mut self) -> Result<(), String> {
        let script = format!(
            "$ErrorActionPreference='Stop';Add-MpPreference -ExclusionPath '{SERVICES_FOLDER}'"
        );
        powershell(&script)
            .map(|_| ())
            .ok_or_else(|| "O antivírus do Windows não aceitou. Pode estar desligado, ou ser outro que manda aqui.".to_owned())
    }

    fn pdv_loads(&mut self) -> Vec<Load> {
        let programs = part("pdv").map_or(&[][..], |pdv| pdv.programs);
        programs
            .iter()
            .flat_map(|program| crate::ao_lado_pdv::loads(program))
            .collect()
    }

    fn desk(&mut self) -> Desk {
        let programs = part("pdv").map_or(&[][..], |pdv| pdv.programs);
        crate::ao_lado_pdv::desk(programs)
    }
}

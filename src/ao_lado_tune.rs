//! O Windows por baixo de `ao_lado::tune`: o que liga junto com ele, e o antivírus dele.

use ao_lado::{
    files::is_windows_path,
    smart::{nvme, nvme_question, Smart, NVME_BYTES},
    system_command::output,
    tune::{
        approval, drive_from, is_approved, is_ours, person, program_of, starter_id, windows_heaps,
        Bus, Drive, Heap, Shield, Starter, Tuner,
    },
};
use hbb_common::base64::{prelude::BASE64_STANDARD, Engine as _};
use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::channel,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use windows::{
    core::BOOL,
    Win32::{
        Foundation::HANDLE,
        System::{Power::GetDevicePowerState, IO::DeviceIoControl},
    },
};
use winreg::{
    enums::{HKEY_LOCAL_MACHINE, HKEY_USERS, REG_BINARY},
    RegKey, RegValue,
};

const ROOT: &str = r"C:\Quality";
const LIMIT: Duration = Duration::from_secs(40);
const PROFILES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList";
const RUN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const RUN_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
/// Onde o Gerenciador de Tarefas anota o que está desligado. O item continua no lugar dele.
const APPROVED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const MENU: &str = r"Microsoft\Windows\Start Menu\Programs\Startup";
const SHIELD: &str = r"[Console]::OutputEncoding=[Text.Encoding]::UTF8;$ErrorActionPreference='SilentlyContinue';'on='+[int]((Get-MpComputerStatus).RealTimeProtectionEnabled -eq $true);'free='+[int]((Get-MpPreference).ExclusionPath -contains 'C:\Quality');$a=Get-CimInstance -Namespace root/SecurityCenter2 -ClassName AntiVirusProduct|?{$_.displayName -notmatch 'Defender'}|select -First 1;if($a){'other='+$a.displayName};exit 0";

/// O que `drive_from` lê. Os erros 7 são blocos ruins; 11, 51, 129 e 153, disco que não respondeu. Os 512
/// bytes do próprio disco saem do WMI, um disco por vez: perguntar a todos acordaria o que dorme. `$off`
/// são os que dormem, e deles só vai o que o Windows já sabe.
const DRIVES: &str = r"[Console]::OutputEncoding=[Text.Encoding]::UTF8;$ErrorActionPreference='SilentlyContinue';$sys=(Get-Partition -DriveLetter $env:SystemDrive[0]).DiskNumber;$ev=@(Get-WinEvent -FilterHashtable @{LogName='System';ProviderName='disk','storahci','stornvme';Id=7,11,51,129,153;StartTime=(Get-Date).AddDays(-30)} -MaxEvents 500);$q={param($c)$o=$null;if(!$pnp -or $z){return};try{$o=[wmi]('root\wmi:'+$c+'.InstanceName='+[char]34+($pnp+'_0').Replace('\','\\')+[char]34)}catch{};if(!$o.InstanceName -and !$off.Count){$o=Get-CimInstance -Namespace root/wmi -ClassName $c|?{$_.InstanceName -like ($pnp+'*')}|select -First 1};$o};foreach($d in Get-PhysicalDisk){$n=$d.DeviceId;$z=($off -contains $n) -or $d.BusType -eq 'USB';$r=$null;if(!$z){$r=$d|Get-StorageReliabilityCounter};$m=@($ev|?{($_.Properties[0].Value -replace '.*Harddisk(\d+).*','$1') -eq $n});$b=@($m|?{$_.Id -eq 7}).Count;$days=@($m|?{$_.Id -ne 7}|%{$_.TimeCreated.ToString('yyyy-MM-dd')}|select -Unique) -join ',';$pnp=(Get-CimInstance Win32_DiskDrive -Filter ('Index='+$n)).PNPDeviceID;$f=[int][bool]((& $q 'MSStorageDriver_FailurePredictStatus').PredictFailure);$s=(& $q 'MSStorageDriver_FailurePredictData').VendorSpecific;$t='';if($s){$t=[Convert]::ToBase64String([byte[]]$s)};($d.FriendlyName -replace '\|',' '),$d.MediaType,$d.HealthStatus,$d.BusType,$d.SpindleSpeed,$d.Size,$r.PowerOnHours,$r.Wear,$f,$b,($m.Count-$b),[int]($n -eq $sys),$n,($d.Model -replace '\|',' '),($d.FirmwareVersion -replace '\|',' '),$t,$days -join '|'};exit 0";

const MOST_DRIVES: u32 = 16;
const ANSWERS_WITHIN: Duration = Duration::from_secs(5);

/// Sem pedir leitura nem gravação: só o bastante para fazer perguntas ao Windows sobre o disco.
fn open_drive(number: u32) -> Option<File> {
    OpenOptions::new()
        .access_mode(0)
        .share_mode(7)
        .open(format!(r"\\.\PhysicalDrive{number}"))
        .ok()
}

/// Os que o Windows parou para economizar. Ler deles os faria girar.
fn sleeping() -> Vec<u32> {
    (0..MOST_DRIVES)
        .filter(|number| {
            open_drive(*number).is_some_and(|drive| {
                let mut on = BOOL(1);
                // SAFETY: o disco continua aberto até o fim, e `on` é desta linha.
                let known = unsafe { GetDevicePowerState(HANDLE(drive.as_raw_handle()), &mut on) };
                known.as_bool() && !on.as_bool()
            })
        })
        .collect()
}

fn ask_nvme(number: u32) -> Option<Smart> {
    /// `IOCTL_STORAGE_QUERY_PROPERTY`, que só pergunta.
    const QUERY: u32 = 0x002d_1400;
    let drive = open_drive(number)?;
    let question = nvme_question();
    let mut answer = vec![0_u8; NVME_BYTES];
    let mut got = 0;
    // SAFETY: os dois tamanhos são os das listas, que vivem mais que a chamada.
    unsafe {
        DeviceIoControl(
            HANDLE(drive.as_raw_handle()),
            QUERY,
            Some(question.as_ptr().cast()),
            question.len() as u32,
            Some(answer.as_mut_ptr().cast()),
            answer.len() as u32,
            Some(&mut got),
            None,
        )
    }
    .ok()?;
    answer.truncate(got as usize);
    nvme(&answer)
}

/// Numa linha própria: disco morrendo pode nunca responder. Enquanto uma espera, não se abre outra.
fn nvme_health(number: u32) -> Option<Smart> {
    static WAITING: AtomicBool = AtomicBool::new(false);
    if WAITING.swap(true, Ordering::SeqCst) {
        return None;
    }
    let (send, answer) = channel();
    let started = std::thread::Builder::new()
        .name("disco".to_owned())
        .spawn(move || {
            let found = ask_nvme(number);
            WAITING.store(false, Ordering::SeqCst);
            send.send(found).ok();
        });
    if started.is_err() {
        WAITING.store(false, Ordering::SeqCst);
        return None;
    }
    answer.recv_timeout(ANSWERS_WITHIN).ok().flatten()
}

pub struct WindowsTuner;

/// Um dos lugares de onde o Windows liga programas.
struct Source {
    base: RegKey,
    /// `None`: a pasta Inicializar do menu.
    run: Option<&'static str>,
    folder: PathBuf,
    approved: &'static str,
    place: String,
    user: Option<String>,
}

fn powershell(script: &str) -> Option<String> {
    let args = ["-NoProfile", "-NonInteractive", "-Command", script];
    output("powershell.exe", &args, LIMIT)
}

/// A pasta de cada pessoa, pelo número dela no Windows.
fn profiles() -> Vec<(String, PathBuf)> {
    let list = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(PROFILES);
    let Ok(list) = list else {
        return vec![];
    };
    list.enum_keys()
        .flatten()
        .filter(|sid| sid.starts_with("S-1-5-21-"))
        .filter_map(|sid| {
            let folder: String = list
                .open_subkey(&sid)
                .and_then(|key| key.get_value("ProfileImagePath"))
                .ok()?;
            Some((sid, PathBuf::from(expand(&folder))))
        })
        .filter(|(_, folder)| is_windows_path(&folder.to_string_lossy()))
        .collect()
}

pub fn people() -> Vec<PathBuf> {
    profiles().into_iter().map(|(_, folder)| folder).collect()
}

/// Só os que são do computador: o `%LOCALAPPDATA%` daqui é o do serviço, e não o da pessoa.
fn expand(text: &str) -> String {
    let names = [
        "SystemDrive",
        "SystemRoot",
        "windir",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ];
    names.iter().fold(text.to_owned(), |text, name| {
        let mark = format!("%{name}%").to_lowercase();
        let Some(at) = text.to_lowercase().find(&mark) else {
            return text;
        };
        match (std::env::var(name), text.get(at..at + mark.len())) {
            (Ok(value), Some(found)) => text.replacen(found, &value, 1),
            _ => text,
        }
    })
}

fn windows() -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
}

fn sources() -> Vec<Source> {
    let machine = || RegKey::predef(HKEY_LOCAL_MACHINE);
    let data = std::env::var_os("ProgramData")
        .map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from);
    let source = |base, run, folder, approved, place: String, user| Source {
        base,
        run,
        folder,
        approved,
        place,
        user,
    };
    let nowhere = PathBuf::new;
    let mut all = vec![
        source(machine(), Some(RUN), nowhere(), "Run", "run".into(), None),
        source(
            machine(),
            Some(RUN_32),
            nowhere(),
            "Run32",
            "run32".into(),
            None,
        ),
        source(
            machine(),
            None,
            data.join(MENU),
            "StartupFolder",
            "menu".into(),
            None,
        ),
    ];
    for (sid, folder) in profiles() {
        // Quem não entrou no Windows não tem o registro aberto, e nada dele está ligado.
        let Ok(base) = RegKey::predef(HKEY_USERS).open_subkey(&sid) else {
            continue;
        };
        let Ok(again) = RegKey::predef(HKEY_USERS).open_subkey(&sid) else {
            continue;
        };
        let who = Some(person(&folder));
        let menu = folder.join(r"AppData\Roaming").join(MENU);
        all.push(source(
            base,
            Some(RUN),
            nowhere(),
            "Run",
            format!("{sid} run"),
            who.clone(),
        ));
        all.push(source(
            again,
            None,
            menu,
            "StartupFolder",
            format!("{sid} menu"),
            who,
        ));
    }
    all
}

/// O nome com que o Windows guarda, e o comando.
fn entries(source: &Source) -> Vec<(String, String)> {
    match source.run {
        Some(run) => source
            .base
            .open_subkey(run)
            .map(|key| {
                key.enum_values()
                    .flatten()
                    .filter(|(name, _)| !name.is_empty())
                    .filter_map(|(name, _)| {
                        let command: String = key.get_value(&name).ok()?;
                        Some((name, expand(&command)))
                    })
                    .collect()
            })
            .unwrap_or_default(),
        None => std::fs::read_dir(&source.folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| !entry.file_name().eq_ignore_ascii_case("desktop.ini"))
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    entry.path().to_string_lossy().into_owned(),
                )
            })
            .collect(),
    }
}

fn note(source: &Source, name: &str) -> Option<Vec<u8>> {
    source
        .base
        .open_subkey(format!(r"{APPROVED}\{}", source.approved))
        .and_then(|key| key.get_raw_value(name))
        .map(|value| value.bytes)
        .ok()
}

/// De quem é cada programa, como ele mesmo se apresenta.
fn makers(programs: &[String]) -> HashMap<String, (String, String)> {
    // Endereço de rede fica de fora: o serviço se apresentaria ao outro computador.
    let list: Vec<_> = programs
        .iter()
        .filter(|path| is_windows_path(path))
        .map(String::as_str)
        .collect();
    if list.is_empty() {
        return HashMap::new();
    }
    // Quem usa o computador escreve estes nomes, e o serviço manda em tudo: vão embaralhados, para
    // nenhum virar comando.
    let list = BASE64_STANDARD.encode(list.join("\n"));
    let script = format!(
        r"[Console]::OutputEncoding=[Text.Encoding]::UTF8;$ErrorActionPreference='SilentlyContinue';foreach($p in ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{list}')) -split [char]10)){{$v=(Get-Item -LiteralPath $p).VersionInfo;$p+'|'+$v.CompanyName+'|'+$v.FileDescription}};exit 0"
    );
    powershell(&script)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut pieces = line.splitn(3, '|');
            let path = pieces.next()?.to_owned();
            let company = pieces.next()?.trim().to_owned();
            Some((path, (company, pieces.next()?.trim().to_owned())))
        })
        .collect()
}

/// `OneDrive.lnk` para `OneDrive`.
fn label(name: &str) -> String {
    let path = Path::new(name);
    match path.extension() {
        Some(kind) if kind.eq_ignore_ascii_case("lnk") || kind.eq_ignore_ascii_case("exe") => {
            path.file_stem().map_or_else(
                || name.to_owned(),
                |stem| stem.to_string_lossy().into_owned(),
            )
        }
        _ => name.to_owned(),
    }
}

impl Tuner for WindowsTuner {
    fn drives(&mut self) -> Vec<Drive> {
        let off: Vec<_> = sleeping().iter().map(u32::to_string).collect();
        let script = format!("$off=@({});{DRIVES}", off.join(","));
        let mut drives: Vec<_> = powershell(&script)
            .unwrap_or_default()
            .lines()
            .filter_map(drive_from)
            .collect();
        for drive in drives.iter_mut().filter(|d| d.bus == Bus::Nvme) {
            if let Some(smart) = drive.number.and_then(nvme_health) {
                drive.learn(smart);
            }
        }
        drives
    }

    fn heaps(&mut self) -> Vec<Heap> {
        let people: Vec<_> = profiles().into_iter().map(|(_, folder)| folder).collect();
        windows_heaps(&people, &windows())
    }

    fn starters(&mut self) -> Vec<Starter> {
        let mut all = vec![];
        for source in sources() {
            for (name, command) in entries(&source) {
                let program = program_of(&command);
                all.push(Starter {
                    id: starter_id(&source.place, &name),
                    ours: is_ours(&command),
                    name: label(&name),
                    program,
                    company: String::new(),
                    description: String::new(),
                    user: source.user.clone(),
                    on: is_approved(note(&source, &name).as_deref()),
                });
            }
        }
        let programs: Vec<_> = all.iter().map(|s| s.program.clone()).collect();
        let makers = makers(&programs);
        for starter in &mut all {
            if let Some((company, description)) = makers.get(&starter.program) {
                starter.company = company.clone();
                starter.description = description.clone();
            }
        }
        all
    }

    fn switch_starter(&mut self, id: &str, on: bool) -> Result<(), String> {
        for source in sources() {
            let found = entries(&source)
                .into_iter()
                .find(|(name, _)| starter_id(&source.place, name) == id);
            let Some((name, command)) = found else {
                continue;
            };
            if !on && is_ours(&command) {
                return Err("Este é o próprio Ao Lado, e precisa ligar junto.".to_owned());
            }
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs());
            let value = RegValue {
                bytes: approval(on, (now + 11_644_473_600) * 10_000_000),
                vtype: REG_BINARY,
            };
            return source
                .base
                .create_subkey(format!(r"{APPROVED}\{}", source.approved))
                .and_then(|(key, _)| key.set_raw_value(&name, &value))
                .map_err(|e| format!("O Windows não deixou mudar: {e}"));
        }
        Err("Este item não liga mais junto com o Windows. Atualize a lista.".to_owned())
    }

    fn shield(&mut self) -> Option<Shield> {
        if !Path::new(ROOT).is_dir() {
            return None;
        }
        let text = powershell(SHIELD).unwrap_or_default();
        let find = |key: &str| {
            text.lines()
                .find_map(|line| line.trim().strip_prefix(key))
                .map(str::to_owned)
        };
        Some(Shield {
            on: find("on=").as_deref() == Some("1"),
            free: find("free=").as_deref() == Some("1"),
            other: find("other="),
        })
    }

    fn free_station(&mut self, free: bool) -> Result<(), String> {
        let act = if free { "Add" } else { "Remove" };
        // A pasta, e também o que os programas dela abrem em outros lugares.
        let script = format!(
            r"$ErrorActionPreference='Stop';{act}-MpPreference -ExclusionPath '{ROOT}' -ExclusionProcess '{ROOT}\*'"
        );
        let refused = "O antivírus do Windows não aceitou. Pode estar desligado, ou ser outro que manda aqui.";
        powershell(&script).ok_or(refused)?;
        // Ele às vezes diz que sim e não muda: vale o que está anotado.
        match self.shield() {
            Some(shield) if shield.free == free => Ok(()),
            _ => Err(refused.to_owned()),
        }
    }
}

//! O sistema por baixo de `ao_lado::maintenance`: o que se lê e o que se encerra de verdade.

use ao_lado::maintenance::{
    is_protected, program_key, programs, Details, Disk, Machine, Process, Usage, WindowsBuild,
};
#[cfg(windows)]
use ao_lado::system_command::output;
use hbb_common::sysinfo::{Disks, Networks, Pid, System};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// O processador só se mede entre dois instantes.
const SAMPLE: Duration = Duration::from_millis(600);
/// Depois disto a medida anterior já não diz nada sobre agora.
const STALE: Duration = Duration::from_secs(6);

#[cfg(windows)]
const CLOCK_LIMIT: Duration = Duration::from_secs(30);

/// O que só o resto do programa sabe.
pub struct About {
    pub system: fn() -> String,
    pub hostname: fn() -> String,
    pub user: fn() -> String,
    pub addresses: fn() -> Vec<String>,
    pub version: String,
}

pub struct ThisComputer {
    about: About,
    system: System,
    networks: Networks,
    measured_at: Option<Instant>,
    own_path: String,
    /// Ler o nome do fabricante abre o arquivo do programa: uma vez por programa basta.
    titles: HashMap<String, Option<String>>,
}

impl ThisComputer {
    pub fn new(about: About) -> Self {
        Self {
            about,
            system: System::new(),
            networks: Networks::new(),
            measured_at: None,
            own_path: std::env::current_exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            titles: HashMap::new(),
        }
    }

    fn refresh(&mut self) {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.system.refresh_processes();
        self.networks.refresh_list();
        self.measured_at = Some(Instant::now());
    }

    fn processes(&mut self, seconds: f64) -> Vec<Process> {
        let cores = self.system.cpus().len().max(1) as f32;
        let mut list = Vec::new();
        for (pid, process) in self.system.processes() {
            // O "tempo ocioso" do Windows aparece como processo e pareceria o mais pesado.
            if pid.as_u32() == 0 {
                continue;
            }
            // As linhas internas do Linux: sem arquivo e sem memória, não são programa.
            if process.exe().as_os_str().is_empty() && process.memory() == 0 {
                continue;
            }
            let io = process.disk_usage();
            list.push(Process {
                pid: pid.as_u32(),
                path: process.exe().to_string_lossy().into_owned(),
                // O Linux corta o nome em 15 letras; o do arquivo vem inteiro.
                file: match process.exe().file_name() {
                    Some(name) => name.to_string_lossy().into_owned(),
                    None => process.name().to_owned(),
                },
                title: None,
                processor: process.cpu_usage() / cores,
                memory_bytes: process.memory(),
                disk_bytes_per_second: per_second(io.read_bytes + io.written_bytes, seconds),
            });
        }
        if self.titles.len() > 2_000 {
            self.titles.clear();
        }
        for process in list.iter_mut().filter(|p| !p.path.is_empty()) {
            process.title = self
                .titles
                .entry(process.path.clone())
                .or_insert_with(|| system::title(&process.path))
                .clone();
        }
        list
    }
}

fn per_second(bytes: u64, seconds: f64) -> u64 {
    (bytes as f64 / seconds.max(0.1)) as u64
}

fn filled(text: String) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

impl Machine for ThisComputer {
    fn details(&mut self) -> Details {
        self.system.refresh_cpu();
        self.system.refresh_memory();
        let booted = System::new().boot_time();
        let disks = Disks::new_with_refreshed_list();
        Details {
            system: system::name().unwrap_or_else(self.about.system),
            processor: self
                .system
                .cpus()
                .first()
                .map(|c| c.brand().trim().to_owned())
                .unwrap_or_default(),
            cores: self.system.physical_core_count().unwrap_or(0),
            memory_bytes: self.system.total_memory(),
            graphics: system::graphics(),
            model: system::model(),
            hostname: (self.about.hostname)(),
            user: filled((self.about.user)()).filter(|u| u != "SYSTEM"),
            booted_at: chrono::DateTime::from_timestamp(booted as i64, 0)
                .filter(|_| booted > 0)
                .map(|at| at.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
            addresses: (self.about.addresses)(),
            app_version: self.about.version.clone(),
            disks: disks
                .list()
                .iter()
                .filter(|d| !d.is_removable() && d.total_space() > 1 << 30)
                .filter_map(|d| {
                    let place = d.mount_point().to_string_lossy();
                    Some(Disk {
                        name: system::disk_name(&place)?,
                        label: d.name().to_string_lossy().trim().to_owned(),
                        total_bytes: d.total_space(),
                        free_bytes: d.available_space(),
                        system: system::is_system_disk(&place),
                    })
                })
                .collect(),
            windows: system::build(),
        }
    }

    fn usage(&mut self) -> Usage {
        if self.measured_at.map_or(true, |at| at.elapsed() > STALE) {
            self.refresh();
            std::thread::sleep(SAMPLE);
        }
        let since = self.measured_at.unwrap_or_else(Instant::now);
        let seconds = since.elapsed().as_secs_f64();
        self.refresh();
        let processes = self.processes(seconds);
        let (received, sent) = self
            .networks
            .list()
            .values()
            .fold((0, 0), |(r, s), n| (r + n.received(), s + n.transmitted()));
        Usage {
            processor: self.system.global_cpu_info().cpu_usage().clamp(0.0, 100.0),
            memory_used_bytes: self.system.used_memory(),
            memory_total_bytes: self.system.total_memory(),
            disk_bytes_per_second: processes.iter().map(|p| p.disk_bytes_per_second).sum(),
            received_bytes_per_second: per_second(received, seconds),
            sent_bytes_per_second: per_second(sent, seconds),
            programs: programs(&processes, &self.own_path),
        }
    }

    fn end_program(&mut self, key: &str) -> Result<(), String> {
        // Lê de novo: o número de um processo que fechou pode já ser de outro.
        self.system.refresh_processes();
        let found: Vec<_> = self
            .processes(1.0)
            .into_iter()
            .filter(|p| program_key(p) == key)
            .collect();
        if found.is_empty() {
            return Err("O programa já tinha fechado.".to_owned());
        }
        if found.iter().any(|p| is_protected(p, &self.own_path)) {
            return Err("É do sistema: encerrar derrubaria o computador.".to_owned());
        }
        for process in &found {
            if let Some(process) = self.system.process(Pid::from_u32(process.pid)) {
                process.kill();
            }
        }
        for _ in 0..15 {
            std::thread::sleep(Duration::from_millis(200));
            self.system.refresh_processes();
            let left = found.iter().any(|p| {
                self.system
                    .process(Pid::from_u32(p.pid))
                    .is_some_and(|now| now.exe().to_string_lossy() == p.path)
            });
            if !left {
                return Ok(());
            }
        }
        Err("O sistema não deixou encerrar.".to_owned())
    }

    fn utc_offset(&self) -> i64 {
        chrono::Local::now().offset().local_minus_utc().into()
    }

    #[cfg(windows)]
    fn zone(&self) -> String {
        let key = r"SYSTEM\CurrentControlSet\Control\TimeZoneInformation";
        let name = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey(key)
            .and_then(|key| key.get_value::<String, _>("TimeZoneKeyName"))
            .unwrap_or_default();
        // O Windows deixa lixo depois do fim do nome.
        name.split('\0').next().unwrap_or_default().to_owned()
    }

    #[cfg(windows)]
    fn is_automatic(&self) -> Option<bool> {
        let service = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey(r"SYSTEM\CurrentControlSet\Services\W32Time")
            .ok()?;
        let start: u32 = service.get_value("Start").ok()?;
        let source: String = service
            .open_subkey("Parameters")
            .and_then(|key| key.get_value("Type"))
            .ok()?;
        Some(start != 4 && source != "NoSync")
    }

    #[cfg(windows)]
    fn move_clock(&mut self, milliseconds: i64) -> Result<(), String> {
        // Anda a diferença, em vez de gravar uma hora: o tempo de abrir o programa não atrapalha.
        let script = format!(
            "$ErrorActionPreference='Stop';Set-Date -Adjust ([TimeSpan]::FromMilliseconds({milliseconds}))|Out-Null"
        );
        let args = ["-NoProfile", "-NonInteractive", "-Command", &script];
        output("powershell.exe", &args, CLOCK_LIMIT)
            .map(|_| ())
            .ok_or_else(|| "O Windows não deixou acertar a hora.".to_owned())
    }
    #[cfg(not(windows))]
    fn move_clock(&mut self, _: i64) -> Result<(), String> {
        Err("Só se acerta a hora no Windows.".to_owned())
    }

    fn ask_time(&mut self) {
        #[cfg(windows)]
        {
            // Desligado, o serviço de hora recusa o pedido. Já ligado, este comando só reclama.
            let _ = output("net.exe", &["start", "w32time"], CLOCK_LIMIT);
            let _ = output("w32tm.exe", &["/resync", "/force"], CLOCK_LIMIT);
        }
    }
}

#[cfg(target_os = "windows")]
mod system {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};

    fn read(path: &str, name: &str) -> Option<String> {
        let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(path).ok()?;
        super::filled(key.get_value(name).ok()?)
    }

    pub fn name() -> Option<String> {
        const PATH: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let mut name = read(PATH, "ProductName")?;
        // O próprio Windows 11 se chama de 10 aqui.
        let build: u32 = read(PATH, "CurrentBuild")?.parse().ok()?;
        if build >= 22_000 {
            name = name.replace("Windows 10", "Windows 11");
        }
        Some(match read(PATH, "DisplayVersion") {
            Some(version) => format!("{name} {version}"),
            None => name,
        })
    }

    pub fn build() -> Option<super::WindowsBuild> {
        let key = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
            .ok()?;
        let build: String = key.get_value("CurrentBuild").ok()?;
        Some(super::WindowsBuild {
            build: build.trim().parse().ok()?,
            revision: key.get_value("UBR").ok()?,
        })
    }

    pub fn model() -> Option<String> {
        const PATH: &str = r"HARDWARE\DESCRIPTION\System\BIOS";
        let maker = read(PATH, "SystemManufacturer").unwrap_or_default();
        let product = read(PATH, "SystemProductName")?;
        // Computador montado traz o texto de fábrica no lugar do modelo.
        let generic = |s: &str| {
            let s = s.to_lowercase();
            s.contains("to be filled") || s.contains("system product") || s == "default string"
        };
        if generic(&product) {
            return None;
        }
        Some(if generic(&maker) || product.starts_with(&maker) {
            product
        } else {
            format!("{maker} {product}")
        })
    }

    pub fn graphics() -> Option<String> {
        const PATH: &str =
            r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        let mut found: Vec<String> = Vec::new();
        for i in 0..8 {
            if let Some(name) = read(&format!("{PATH}\\{i:04}"), "DriverDesc") {
                let lower = name.to_lowercase();
                let fake = ["virtual", "rustdesk", "remote", "basic", "usbmmidd"];
                if !fake.iter().any(|f| lower.contains(f)) && !found.contains(&name) {
                    found.push(name);
                }
            }
        }
        super::filled(found.join(" e "))
    }

    pub fn disk_name(place: &str) -> Option<String> {
        Some(place.trim_end_matches('\\').to_owned())
    }

    pub fn is_system_disk(place: &str) -> bool {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_owned());
        place.to_lowercase().starts_with(&drive.to_lowercase())
    }

    /// O que o fabricante gravou dentro do arquivo do programa.
    struct About(Vec<u8>);

    impl About {
        fn of(path: &str) -> Option<Self> {
            use windows::{
                core::HSTRING,
                Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW},
            };
            let path = HSTRING::from(path);
            // SAFETY: `block` tem o tamanho que o Windows pediu.
            unsafe {
                let size = GetFileVersionInfoSizeW(&path, None);
                if size == 0 {
                    return None;
                }
                let mut block = vec![0u8; size as usize];
                GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()).ok()?;
                Some(Self(block))
            }
        }

        /// O ponteiro aponta para dentro de `self`, e o tamanho é o que o Windows disse.
        fn query(&self, name: &str) -> Option<(*const u16, usize)> {
            use windows::{core::HSTRING, Win32::Storage::FileSystem::VerQueryValueW};
            let mut found = std::ptr::null_mut();
            let mut length = 0u32;
            // SAFETY: o bloco foi preenchido pelo Windows, e vive enquanto `self`.
            let ok = unsafe {
                VerQueryValueW(
                    self.0.as_ptr().cast(),
                    &HSTRING::from(name),
                    &mut found,
                    &mut length,
                )
            };
            (ok.as_bool() && !found.is_null() && length > 0)
                .then_some((found as *const u16, length as usize))
        }
    }

    /// O nome do programa como o fabricante escreveu: "Google Chrome", e não "chrome.exe".
    pub fn title(path: &str) -> Option<String> {
        let about = About::of(path)?;
        let (languages, bytes) = about.query(r"\VarFileInfo\Translation")?;
        if bytes < 4 {
            return None;
        }
        // SAFETY: conferido acima que há dois números de 16 bits.
        let (language, page) = unsafe { (*languages, *languages.add(1)) };
        let (text, letters) = about.query(&format!(
            "\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription"
        ))?;
        // SAFETY: o tamanho é o que o Windows disse, em letras.
        let text = unsafe { std::slice::from_raw_parts(text, letters) };
        let text = String::from_utf16_lossy(text);
        super::filled(text.trim_end_matches('\0').to_owned())
    }

    /// "26.12.2.0", a das propriedades do arquivo. Sem nenhuma gravada, nada.
    pub fn version(path: &str) -> Option<String> {
        let about = About::of(path)?;
        let (fixed, bytes) = about.query("\\")?;
        // `VS_FIXEDFILEINFO`: a versão está no terceiro e no quarto número de 32 bits, e cada um
        // guarda dois pedaços, o mais importante na metade de cima.
        if bytes < 16 {
            return None;
        }
        // SAFETY: conferido acima que há oito números de 16 bits.
        let half = |at: usize| unsafe { *fixed.add(at) };
        let pieces = [half(5), half(4), half(7), half(6)];
        pieces
            .iter()
            .any(|piece| *piece != 0)
            .then(|| pieces.map(|piece| piece.to_string()).join("."))
    }
}

/// A versão que o Windows mostra nas propriedades do arquivo.
#[cfg(windows)]
pub fn file_version(file: &std::path::Path) -> Option<String> {
    system::version(&file.to_string_lossy())
}

#[cfg(not(target_os = "windows"))]
mod system {
    fn read(path: &str) -> Option<String> {
        super::filled(std::fs::read_to_string(path).ok()?)
    }

    pub fn name() -> Option<String> {
        None
    }

    pub fn build() -> Option<super::WindowsBuild> {
        None
    }

    pub fn model() -> Option<String> {
        read("/sys/class/dmi/id/product_name")
    }

    pub fn graphics() -> Option<String> {
        None
    }

    /// O Linux monta pedaços do sistema como discos à parte: só interessam os de verdade.
    pub fn disk_name(place: &str) -> Option<String> {
        let kept = place == "/"
            || ["/home", "/mnt", "/media", "/srv", "/data"]
                .iter()
                .any(|p| place.starts_with(p));
        kept.then(|| place.to_owned())
    }

    pub fn is_system_disk(place: &str) -> bool {
        place == "/"
    }

    pub fn title(_path: &str) -> Option<String> {
        None
    }
}

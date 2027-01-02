//! Se há cópia do banco neste computador, de quando, e em que disco. Só olha: nenhum arquivo é
//! aberto, e o nome das pessoas não sai daqui.

use crate::{files::shown, tune::is_plain};
use serde::Serialize;
use std::{
    collections::VecDeque,
    fs::{self, DirEntry, Metadata},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const DUMPS: [&str; 3] = ["backup", "dump", "sql"];
/// Estes servem para tudo: só interessam quando o nome, ou a pasta, diz que é cópia.
const PACKS: [&str; 4] = ["bak", "zip", "rar", "7z"];
const HINTS: [&str; 6] = ["backup", "bkp", "bkup", "copia", "dump", "postgres"];
/// Pasta de arquivos de anos de venda, e as que têm senha e certificado dentro.
const CLOSED: [&str; 5] = ["conf", "certificado", "certificados", "log", "logs"];
/// Na raiz dos discos: do Windows, ou olhadas à parte.
const SYSTEM: [&str; 9] = [
    "windows",
    "windows.old",
    "program files",
    "program files (x86)",
    "programdata",
    "users",
    "$recycle.bin",
    "system volume information",
    "recovery",
];
const PLACES: [(&str, &[&str]); 3] = [
    (
        "Área de Trabalho",
        &["Desktop", "OneDrive/Desktop", "OneDrive/Área de Trabalho"],
    ),
    (
        "Documentos",
        &["Documents", "OneDrive/Documents", "OneDrive/Documentos"],
    ),
    ("Downloads", &["Downloads"]),
];
/// Conta do Windows com nome de função não é o nome de ninguém.
const ROLES: [&str; 20] = [
    "admin",
    "administrador",
    "administrator",
    "banco",
    "caixa",
    "conveniencia",
    "default",
    "escritorio",
    "gerencia",
    "gerente",
    "loja",
    "pdv",
    "pista",
    "posto",
    "public",
    "quality",
    "server",
    "servidor",
    "suporte",
    "usuario",
];
/// Menor que isto não é o banco de um posto.
const LEAST: u64 = 1024 * 1024;
/// As mais novas de cada disco contam a história toda.
const PER_DISK: usize = 8;

/// Uma letra do Windows, e o disco de verdade em que ela está.
#[derive(Debug, Clone)]
pub struct Volume {
    pub root: PathBuf,
    /// `None`: o Windows não disse.
    pub disk: Option<u32>,
    pub usb: bool,
    pub system: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Task {
    /// Em segundos desde 1970. `None`: nunca rodou.
    pub at: Option<i64>,
    /// `None`: está rodando agora, ou nunca rodou.
    pub ok: Option<bool>,
    pub on: bool,
}

/// O sistema por baixo.
pub trait Shelves: Send + Sync {
    /// Os discos daqui, fixos e de tirar. Nunca os de rede.
    fn volumes(&self) -> Vec<Volume>;
    /// A pasta de cada pessoa.
    fn people(&self) -> Vec<PathBuf>;
    /// As tarefas agendadas que fazem cópia. `None`: não deu para saber.
    fn tasks(&self) -> Option<Vec<Task>>;
    /// A linha que procura passa a ceder a vez a tudo mais.
    fn calm(&self) {}
    /// Está só na nuvem, e aqui é um nome sem nada dentro.
    fn is_elsewhere(&self, _: &Metadata) -> bool {
        false
    }
}

pub struct Limits {
    pub time: Duration,
    pub folders: usize,
    pub entries: usize,
    /// O descanso entre uma pasta e outra.
    pub breath: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            time: Duration::from_secs(45),
            folders: 4_000,
            entries: 80_000,
            breath: Duration::from_millis(3),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    pub path: String,
    pub bytes: u64,
    /// Em segundos desde 1970.
    pub at: i64,
    pub disk: Option<u32>,
    pub usb: bool,
}

/// O banco de onde a cópia sai.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Bank {
    /// O maior banco. `None`: não deu para medir.
    pub bytes: Option<u64>,
    pub disk: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct Look {
    pub files: Vec<Found>,
    /// Não deu para olhar tudo.
    pub more: bool,
    pub bank: Option<Bank>,
    /// O disco do Windows.
    pub system: Option<u32>,
    pub tasks: Option<Vec<Task>>,
    /// A hora daqui: a idade de cada cópia se conta por ela.
    pub now: i64,
}

/// O que procurar, e o que já se sabe do posto.
pub struct Ask {
    /// A pasta do webPosto.
    pub station: Option<PathBuf>,
    /// As pastas de dados do PostgreSQL.
    pub data: Vec<PathBuf>,
}

pub fn look(
    shelves: &dyn Shelves,
    ask: &Ask,
    limits: &Limits,
    stop: &AtomicBool,
) -> Result<Look, String> {
    shelves.calm();
    let volumes = shelves.volumes();
    let people = shelves.people();
    let mut search = Search {
        shelves,
        ask,
        limits,
        stop,
        names: people.iter().flat_map(|p| names_in(p)).collect(),
        volumes: &volumes,
        until: Instant::now() + limits.time,
        folders: 0,
        entries: 0,
        more: false,
        files: vec![],
    };
    // Medir o banco vem antes: sem o tamanho dele, nenhum arquivo se confirma.
    let bank = search.weigh_bank();
    search.walk(&people);
    if stop.load(Ordering::Relaxed) {
        return Err("A procura foi interrompida.".to_owned());
    }
    let Search { files, more, .. } = search;
    Ok(Look {
        files: newest(files),
        more: more || volumes.is_empty(),
        bank,
        system: volumes.iter().find(|v| v.system).and_then(|v| v.disk),
        tasks: shelves.tasks(),
        now: seconds(SystemTime::now()),
    })
}

fn seconds(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

fn newest(mut files: Vec<Found>) -> Vec<Found> {
    files.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.path.cmp(&b.path)));
    let mut kept: Vec<Found> = vec![];
    for file in files {
        if kept.iter().filter(|k| k.disk == file.disk).count() < PER_DISK {
            kept.push(file);
        }
    }
    kept
}

/// Minúsculas e sem acento: `Cópia` e `copia` são a mesma palavra.
fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|letter| match letter {
            'á' | 'à' | 'â' | 'ã' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

fn is_hint(name: &str) -> bool {
    HINTS.iter().any(|hint| name.contains(hint))
}

/// As palavras do nome de uma pessoa, pela pasta dela.
fn names_in(profile: &Path) -> Vec<String> {
    let name = plain(&crate::tune::person(profile));
    words(&name)
        .filter(|word| word.chars().count() >= 3 && !ROLES.contains(word) && !is_hint(word))
        .map(str::to_owned)
        .collect()
}

/// Troca por "alguém" cada palavra que é o nome de quem usa este computador.
fn without_names(text: &str, names: &[String]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let close = |word: &mut String, out: &mut String| {
        let told = names.contains(&plain(word));
        out.push_str(if told { "alguém" } else { word });
        word.clear();
    };
    for letter in text.chars() {
        if letter.is_alphanumeric() {
            word.push(letter);
            continue;
        }
        close(&mut word, &mut out);
        out.push(letter);
    }
    close(&mut word, &mut out);
    out
}

/// Pelo nome, pode ser uma cópia do banco.
fn is_candidate(name: &str, in_hinted: bool) -> bool {
    let name = plain(name);
    let Some((stem, kind)) = name.rsplit_once('.') else {
        return false;
    };
    // O banco vazio que vem com o instalador da Quality.
    if stem.contains("limpo") {
        return false;
    }
    if DUMPS.contains(&kind) {
        return true;
    }
    // O webPosto guarda os registros em .zip, e a contabilidade recebe as notas assim.
    const OTHERS: [&str; 7] = ["log", "logs", "xml", "nfe", "nfce", "sped", "setup"];
    PACKS.contains(&kind)
        && !words(stem).any(|word| OTHERS.contains(&word))
        && (in_hinted || is_hint(stem) || stem.contains("banco") || stem.starts_with("posto"))
}

/// O que se olha numa pasta.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// Os arquivos dela, e mais tantos níveis para dentro.
    All(u8),
    /// A raiz de um disco: os arquivos dela, e as pastas com cara de cópia até o segundo nível.
    Root,
    /// Só as pastas com cara de cópia.
    Peek,
}

struct Stop {
    folder: PathBuf,
    way: Way,
    /// A pasta, ou uma acima dela, diz que é de cópia.
    hinted: bool,
    /// O nome do lugar, quando o endereço diria de quem é.
    place: Option<&'static str>,
}

struct Search<'a> {
    shelves: &'a dyn Shelves,
    ask: &'a Ask,
    limits: &'a Limits,
    stop: &'a AtomicBool,
    names: Vec<String>,
    volumes: &'a [Volume],
    until: Instant,
    folders: usize,
    entries: usize,
    more: bool,
    files: Vec<Found>,
}

impl Search<'_> {
    fn volume(&self, path: &Path) -> Option<&Volume> {
        let path = shown(path).to_lowercase();
        self.volumes
            .iter()
            .filter(|v| path.starts_with(&shown(&v.root).to_lowercase()))
            .max_by_key(|v| v.root.as_os_str().len())
    }

    /// Uma pasta a mais. Falso: passou do que se pode gastar aqui.
    fn may_go_on(&mut self) -> bool {
        if self.folders >= self.limits.folders
            || self.entries >= self.limits.entries
            || Instant::now() > self.until
            || self.stop.load(Ordering::Relaxed)
        {
            self.more = true;
            return false;
        }
        self.folders += 1;
        std::thread::sleep(self.limits.breath);
        true
    }

    fn entries(&mut self, folder: &Path) -> Vec<DirEntry> {
        let Ok(found) = fs::read_dir(folder) else {
            return vec![];
        };
        let left = self.limits.entries.saturating_sub(self.entries);
        let mut all = vec![];
        for entry in found.flatten() {
            if all.len() >= left || Instant::now() > self.until {
                self.more = true;
                break;
            }
            // Atalho, e pasta que na verdade é outra, ou de outro computador.
            if entry.file_type().map_or(false, |kind| !kind.is_symlink()) {
                all.push(entry);
            }
        }
        self.entries += all.len();
        all
    }

    /// O PostgreSQL guarda um banco por pasta, e o do posto é o maior.
    fn weigh_bank(&mut self) -> Option<Bank> {
        let ask = self.ask;
        let mut heaviest: Option<Bank> = None;
        for data in &ask.data {
            let disk = self.volume(data).and_then(|v| v.disk);
            let bytes = self.weigh_largest(&data.join("base"));
            if heaviest.as_ref().map_or(true, |bank| bytes > bank.bytes) {
                heaviest = Some(Bank { bytes, disk });
            }
        }
        // O que falta olhar aqui não é o que falta olhar das cópias.
        self.more = false;
        self.entries = 0;
        heaviest
    }

    fn weigh_largest(&mut self, base: &Path) -> Option<u64> {
        let mut largest = None;
        for bank in self.entries(base) {
            if !self.may_go_on() {
                return None;
            }
            let files = self.entries(&bank.path());
            let bytes = files
                .iter()
                .filter_map(|file| file.metadata().ok())
                .filter(Metadata::is_file)
                .map(|data| data.len())
                .sum();
            largest = largest.max(Some(bytes));
        }
        largest.filter(|bytes| *bytes > 0 && !self.more)
    }

    /// Por onde começar: dos lugares mais prováveis para os menos, porque o tempo pode acabar.
    fn starts(&self, people: &[PathBuf]) -> Vec<Stop> {
        let mut all: Vec<_> = self
            .volumes
            .iter()
            .map(|volume| Stop {
                folder: volume.root.clone(),
                way: Way::Root,
                hinted: false,
                place: None,
            })
            .collect();
        all.extend(self.ask.station.iter().map(|folder| Stop {
            folder: folder.clone(),
            way: Way::All(3),
            hinted: false,
            place: None,
        }));
        for (place, folders) in PLACES {
            for folder in folders {
                all.extend(people.iter().map(|person| Stop {
                    folder: folder.split('/').fold(person.clone(), |all, f| all.join(f)),
                    way: Way::All(2),
                    hinted: false,
                    place: Some(place),
                }));
            }
        }
        all
    }

    fn walk(&mut self, people: &[PathBuf]) {
        let mut hinted = VecDeque::new();
        let mut rest: VecDeque<_> = self
            .starts(people)
            .into_iter()
            .filter(|stop| is_plain(&stop.folder))
            .collect();
        while let Some(stop) = hinted.pop_front().or_else(|| rest.pop_front()) {
            if !self.may_go_on() {
                return;
            }
            for entry in self.entries(&stop.folder) {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !entry.file_type().map_or(false, |kind| kind.is_dir()) {
                    if stop.way != Way::Peek {
                        self.consider(&entry, &name, &stop);
                    }
                    continue;
                }
                if let Some(next) = self.enter(entry.path(), &name, &stop) {
                    if next.hinted {
                        hinted.push_back(next);
                    } else {
                        rest.push_back(next);
                    }
                }
            }
        }
    }

    /// Esta pasta interessa?
    fn enter(&self, folder: PathBuf, name: &str, from: &Stop) -> Option<Stop> {
        let name = plain(name);
        let is_ours = |known: &PathBuf| shown(known).eq_ignore_ascii_case(&shown(&folder));
        if CLOSED.contains(&name.as_str()) || self.ask.data.iter().any(is_ours) {
            return None;
        }
        let at_root = from.way == Way::Root;
        if at_root && (SYSTEM.contains(&name.as_str()) || self.ask.station.iter().any(is_ours)) {
            return None;
        }
        let hinted = from.hinted || is_hint(&name);
        let way = match from.way {
            Way::All(0) => return None,
            Way::All(left) => Way::All(left - 1),
            Way::Root | Way::Peek if hinted => Way::All(3),
            Way::Root => Way::Peek,
            Way::Peek => return None,
        };
        Some(Stop {
            folder,
            way,
            hinted,
            place: from.place,
        })
    }

    fn consider(&mut self, entry: &DirEntry, name: &str, stop: &Stop) {
        if !is_candidate(name, stop.hinted) {
            return;
        }
        // O Windows já trouxe isto com a lista: o arquivo nem é aberto.
        let Ok(data) = entry.metadata() else { return };
        if data.len() < LEAST {
            return;
        }
        let volume = self
            .volume(&entry.path())
            .filter(|_| !self.shelves.is_elsewhere(&data));
        let (disk, usb) = (volume.and_then(|v| v.disk), volume.map_or(false, |v| v.usb));
        self.files.push(Found {
            path: self.told(&entry.path(), name, stop.place),
            bytes: data.len(),
            at: data.modified().map_or(0, seconds),
            disk,
            usb,
        });
    }

    fn told(&self, path: &Path, name: &str, place: Option<&str>) -> String {
        match place {
            // As pastas de dentro também são da vida da pessoa.
            Some(place) => format!("{place} de alguém\\{}", without_names(name, &self.names)),
            None => without_names(&shown(path), &self.names),
        }
    }
}

/// Lista só as tarefas que fazem cópia, e delas só quando e se deu certo. A linha de comando, que
/// pode ter a senha do banco, é olhada dentro do próprio PowerShell e não sai dele.
pub const TASKS: &str = r"$ErrorActionPreference='Stop';try{$all=@(Get-ScheduledTask|?{$_.TaskPath -notlike '\Microsoft\*'})}catch{exit 1};$ErrorActionPreference='SilentlyContinue';foreach($t in $all){$hit=$false;foreach($a in $t.Actions){if((([string]$a.Execute)+' '+([string]$a.Arguments)) -match 'pg_dump|(backup|bkp)[^\\/]*\.(bat|cmd)'){$hit=$true}};if($hit){$i=$t|Get-ScheduledTaskInfo;$at='';if($i.LastRunTime){$at=[int64][Math]::Floor(($i.LastRunTime.ToUniversalTime()-[datetime]'1970-01-01').TotalSeconds)};[string]$at+'|'+$i.LastTaskResult+'|'+[int]([string]$t.State -ne 'Disabled')}};exit 0";

/// Rodando agora, e ainda não rodou.
const BUSY: [i64; 2] = [0x41301, 0x41303];
/// O Windows escreve 30/11/1999 no que nunca rodou.
const NEVER: i64 = 1_000_000_000;

pub fn task_from(line: &str) -> Option<Task> {
    let pieces: Vec<_> = line.trim().split('|').collect();
    let [at, result, on] = pieces[..] else {
        return None;
    };
    let at = at.parse().ok().filter(|at| *at > NEVER);
    let result = result.parse::<i64>().ok();
    Some(Task {
        ok: result
            .filter(|result| at.is_some() && !BUSY.contains(result))
            .map(|result| result == 0),
        at,
        on: on == "1",
    })
}

/// Uma linha por letra: `C|0|0|1`, que é a letra, o número do disco, se é de USB e se é o do Windows.
pub const DISKS: &str = r"$ErrorActionPreference='SilentlyContinue';$d=@{};Get-Disk|?{$_.BusType -ne 'File Backed Virtual'}|%{$d[[int]$_.Number]=[int]($_.BusType -eq 'USB')};foreach($p in Get-Partition){if($p.DriveLetter -match '[A-Z]' -and $d.ContainsKey([int]$p.DiskNumber)){[string]$p.DriveLetter+'|'+$p.DiskNumber+'|'+$d[[int]$p.DiskNumber]+'|'+[int]($p.DriveLetter -eq $env:SystemDrive[0])}};exit 0";

pub fn volume_from(line: &str) -> Option<Volume> {
    let pieces: Vec<_> = line.trim().split('|').collect();
    let [letter, disk, usb, system] = pieces[..] else {
        return None;
    };
    let is_letter = letter.len() == 1 && letter.chars().all(|c| c.is_ascii_uppercase());
    is_letter.then(|| Volume {
        root: PathBuf::from(format!("{letter}:\\")),
        disk: disk.parse().ok(),
        usb: usb == "1",
        system: system == "1",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(PathBuf);
    impl Shelves for Fake {
        fn volumes(&self) -> Vec<Volume> {
            let volume = |name: &str, disk, usb| Volume {
                root: self.0.join(name),
                disk,
                usb,
                system: name == "c",
            };
            vec![
                volume("c", Some(0), false),
                volume("d", Some(1), false),
                volume("e", None, true),
            ]
        }
        fn people(&self) -> Vec<PathBuf> {
            let users = self.0.join("c").join("Users");
            vec![users.join("Marina Teste"), users.join("caixa")]
        }
        fn tasks(&self) -> Option<Vec<Task>> {
            Some(vec![])
        }
    }

    fn quick() -> Limits {
        Limits {
            breath: Duration::ZERO,
            ..Limits::default()
        }
    }

    fn setup(name: &str, files: &[(&str, u64)]) -> (Fake, Ask) {
        let root = std::env::temp_dir().join(format!("ao-lado-c-{}-{name}", std::process::id()));
        fs::remove_dir_all(&root).ok();
        for disk in ["c", "d", "e"] {
            fs::create_dir_all(root.join(disk)).unwrap();
        }
        for (path, megabytes) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let file = fs::File::create(path).unwrap();
            // Só o tamanho: não ocupa disco.
            file.set_len(megabytes * 1024 * 1024).unwrap();
        }
        let ask = Ask {
            station: Some(root.join("c/Quality")),
            data: vec![root.join("c/PG/data")],
        };
        (Fake(root), ask)
    }

    fn go(fake: &Fake, ask: &Ask, limits: &Limits) -> Look {
        look(fake, ask, limits, &AtomicBool::new(false)).unwrap()
    }

    /// Os endereços, sem a parte que é da pasta de teste.
    fn paths(fake: &Fake, found: &Look) -> Vec<String> {
        let root = format!("{}/", fake.0.display());
        let mut all: Vec<_> = found
            .files
            .iter()
            .map(|f| f.path.replace(&root, ""))
            .collect();
        all.sort();
        all
    }

    #[test]
    fn acha_a_copia_onde_as_pessoas_guardam_e_diz_o_disco() {
        let (fake, ask) = setup(
            "acha",
            &[
                ("c/Quality/copias/posto.backup", 300),
                ("c/posto.dump", 200),
                ("d/Backup do banco/2026/dezembro/posto.zip", 200),
                ("d/Posto/bkp/posto.sql", 900),
                ("e/Cópia/qualquer.rar", 90),
                ("c/PG/data/base/16384/1", 700),
                ("c/PG/data/base/16384/2", 500),
                ("c/PG/data/base/1/1", 7),
            ],
        );
        let found = go(&fake, &ask, &quick());
        assert_eq!(
            paths(&fake, &found),
            [
                "c/Quality/copias/posto.backup",
                "c/posto.dump",
                "d/Backup do banco/2026/dezembro/posto.zip",
                "d/Posto/bkp/posto.sql",
                "e/Cópia/qualquer.rar",
            ]
        );
        let disk = |end: &str| {
            let file = found.files.iter().find(|f| f.path.ends_with(end)).unwrap();
            (file.disk, file.usb)
        };
        assert_eq!(disk("posto.dump"), (Some(0), false));
        assert_eq!(disk("posto.sql"), (Some(1), false));
        assert_eq!(disk("qualquer.rar"), (None, true));
        assert_eq!(
            found.bank,
            Some(Bank {
                bytes: Some(1_200 * 1024 * 1024),
                disk: Some(0),
            })
        );
        assert_eq!((found.system, found.more), (Some(0), false));
    }

    #[test]
    fn o_nome_da_pessoa_nao_sai_do_posto() {
        let (fake, ask) = setup(
            "nomes",
            &[
                (
                    "c/Users/Marina Teste/Desktop/Contas da Marina/bkp/posto.backup",
                    9,
                ),
                ("c/Users/Marina Teste/Downloads/backup-marina_02.backup", 9),
                ("c/Users/caixa/OneDrive/Documentos/caixa.backup", 9),
                ("d/backup MARINA/posto.backup", 9),
            ],
        );
        let found = go(&fake, &ask, &quick());
        assert_eq!(
            paths(&fake, &found),
            [
                "Documentos de alguém\\caixa.backup",
                "Downloads de alguém\\backup-alguém_02.backup",
                "d/backup alguém/posto.backup",
                "Área de Trabalho de alguém\\posto.backup",
            ]
        );
        let text = serde_json::to_string(&found).unwrap().to_lowercase();
        assert!(!text.contains("marina") && !text.contains("teste"));
    }

    #[test]
    fn o_que_nao_e_copia_fica_de_fora() {
        let (fake, ask) = setup(
            "fora",
            &[
                ("c/Quality/instala/banco_limpo.backup", 30),
                ("c/Quality/instala/Banco Limpo 2026.backup", 30),
                ("c/Quality/Conf/posto.backup", 30),
                ("c/Quality/Certificado/posto.backup", 30),
                ("c/Quality/LOG/webPostoPDV/backup.zip", 30),
                ("c/Quality/conserto.sql", 0),
                ("c/PG/data/posto.backup", 30),
                ("c/Windows/posto.backup", 30),
                ("c/Users/caixa/Downloads/fotos da viagem.zip", 30),
                ("c/Users/caixa/Downloads/backup logs.zip", 30),
                ("c/Users/caixa/Downloads/posto xml dezembro.zip", 30),
                ("c/Users/caixa/Music/posto.backup", 30),
                ("d/Filmes/posto.backup", 30),
            ],
        );
        assert_eq!(paths(&fake, &go(&fake, &ask, &quick())), [""; 0]);
    }

    #[cfg(unix)]
    #[test]
    fn nao_segue_atalho() {
        let (fake, ask) = setup("atalho", &[("fora/posto.backup", 30)]);
        let outside = fake.0.join("fora");
        for link in ["d/backup", "c/Quality", "c/Users/caixa/Desktop"] {
            let link = fake.0.join(link);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&outside, link).unwrap();
        }
        let file = outside.join("posto.backup");
        std::os::unix::fs::symlink(file, fake.0.join("d/posto.backup")).unwrap();
        assert_eq!(paths(&fake, &go(&fake, &ask, &quick())), [""; 0]);
    }

    #[test]
    fn para_no_limite_e_diz_que_faltou() {
        let many: Vec<_> = (0..40)
            .map(|i| format!("d/backup/p{i}/posto.backup"))
            .collect();
        let files: Vec<_> = many.iter().map(|path| (path.as_str(), 9)).collect();
        let (fake, ask) = setup("limite", &files);
        let few = Limits {
            folders: 12,
            ..quick()
        };
        let found = go(&fake, &ask, &few);
        assert!(found.more);
        assert!(!found.files.is_empty());
        let none = Limits {
            time: Duration::ZERO,
            ..quick()
        };
        assert!(go(&fake, &ask, &none).more);
        // Com folga, olha tudo, e manda só as mais novas.
        let all = go(&fake, &ask, &quick());
        assert_eq!((all.more, all.files.len()), (false, PER_DISK));
        assert!(look(&fake, &ask, &quick(), &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn sem_medir_o_banco_inteiro_nao_chuta_o_tamanho() {
        let (fake, ask) = setup(
            "medida",
            &[("c/PG/data/base/1/1", 7), ("c/PG/data/base/2/1", 70)],
        );
        let few = Limits {
            entries: 3,
            ..quick()
        };
        let bank = go(&fake, &ask, &few).bank.unwrap();
        assert_eq!(bank.bytes, None);
        assert_eq!(bank.disk, Some(0));
        let without = Ask {
            station: None,
            data: vec![],
        };
        assert_eq!(go(&fake, &without, &quick()).bank, None);
    }

    #[test]
    fn tarefa_conta_quando_e_se_deu_certo() {
        let task = |at, ok, on| Some(Task { at, ok, on });
        let at = 1_798_000_000;
        assert_eq!(
            task_from("1798000000|0|1\r"),
            task(Some(at), Some(true), true)
        );
        assert_eq!(
            task_from("1798000000|2147942402|0"),
            task(Some(at), Some(false), false)
        );
        assert_eq!(task_from("1798000000|267009|1"), task(Some(at), None, true));
        assert_eq!(task_from("943920000|267011|1"), task(None, None, true));
        assert_eq!(task_from("|1|1"), task(None, None, true));
        assert_eq!(task_from("erro"), None);
    }

    #[test]
    fn letra_de_disco() {
        let c = volume_from("C|0|0|1\r").unwrap();
        assert_eq!((c.disk, c.usb, c.system), (Some(0), false, true));
        let e = volume_from("E|2|1|0").unwrap();
        assert_eq!((e.disk, e.usb, e.system), (Some(2), true, false));
        assert!(volume_from("|0|0|0").is_none());
        assert!(volume_from(r"\\servidor|0|0|0").is_none());
    }
}

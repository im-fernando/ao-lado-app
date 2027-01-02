//! Deixar o computador mais leve: o que sobra no disco, o que liga junto com o Windows, e o antivírus
//! olhando a pasta do webPosto. O posto está vendendo: na dúvida, não mexe.

use crate::{
    files::shown,
    smart::{self, Smart},
};
use base64::{prelude::BASE64_STANDARD, Engine as _};
use ring::digest;
use serde::Serialize;
use std::{
    fmt::Write as _,
    fs::{self, Metadata},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// Mais novo que isto, algum programa ainda pode querer.
const OLD: Duration = Duration::from_secs(24 * 60 * 60);
/// Pasta temporária de anos tem centenas de milhares de arquivos.
const LOOK_LIMIT: Duration = Duration::from_secs(10);
/// Enquanto limpa, este computador não responde mais nada: melhor em duas vezes.
const CLEAN_LIMIT: Duration = Duration::from_secs(40);
/// O Java abre estas ao ligar e só volta a usar dias depois. Sem elas, o Pay para de receber.
const IN_USE: [&str; 5] = ["tomcat", "hsperfdata", "undertow", "jetty", "ao-lado"];
const ASIDE: &str = ".ao-lado-limpando";

/// Onde sobra coisa.
pub struct Heap {
    pub key: &'static str,
    pub folders: Vec<PathBuf>,
    /// Mais novo que isto fica. O Prefetch é todo do Windows, que refaz: ali sai tudo.
    pub rest: Duration,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Tally {
    pub key: &'static str,
    pub bytes: u64,
    pub files: u64,
    /// Não deu tempo de contar tudo: tem mais que isto.
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Starter {
    pub id: String,
    pub name: String,
    pub program: String,
    pub company: String,
    pub description: String,
    /// De quem é, quando não vale para todos.
    pub user: Option<String>,
    pub on: bool,
    /// Do Ao Lado: desligado, ninguém entraria mais para ligar.
    pub ours: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Shield {
    /// O do Windows está de vigia.
    pub on: bool,
    /// Ele não olha a pasta do webPosto.
    pub free: bool,
    /// Outro antivírus, que só se configura na tela dele.
    pub other: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Ssd,
    Hdd,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Health {
    /// O Windows não conta. Não é o mesmo que estar bom.
    Unknown,
    Good,
    /// Ainda funciona, e já dá sinal.
    Worn,
    Failing,
}

/// Por onde ele fala com a placa: é o que se manda conferir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Bus {
    Sata,
    Nvme,
    Other,
}

/// Um disco de verdade, e não a letra dele.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Drive {
    pub name: String,
    pub kind: Kind,
    pub health: Health,
    pub bytes: u64,
    /// Quanto tempo já passou ligado, na vida toda.
    pub hours: Option<u64>,
    /// Do SSD: quanto da vida útil já foi, de 0 a 100.
    pub wear: Option<u64>,
    /// Quantas vezes o Windows não conseguiu ler ou gravar nele, no último mês.
    pub errors: u64,
    /// Dos erros, os que são bloco ruim: a culpa é do disco.
    pub blocks: u64,
    /// E os que são falta de resposta: pode ser o cabo, a porta ou a energia.
    pub stalls: u64,
    /// Em que dias foram essas faltas, na data de lá. Uma rajada num dia só não é defeito.
    #[serde(rename = "stallDays", skip_serializing_if = "Option::is_none")]
    pub stall_days: Option<Vec<String>>,
    /// O do Windows, e quase sempre o do banco.
    pub system: bool,
    pub bus: Bus,
    /// O que o próprio disco conta. Sem isto, não se sabe ler este modelo, ou ele não respondeu.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smart: Option<Smart>,
    /// O número dele no Windows.
    #[serde(skip)]
    pub number: Option<u32>,
}

const WORN_OUT: u64 = 90;

impl Drive {
    /// O que o disco conta de si vale mais que o resumo do Windows.
    pub fn learn(&mut self, smart: Smart) {
        self.wear = smart.life.map(|left| 100 - left).or(self.wear);
        self.hours = self.hours.or(smart.hours);
        if self.wear.map_or(false, |wear| wear >= WORN_OUT) {
            self.health = self.health.max(Health::Worn);
        }
        if smart.dying {
            self.health = Health::Failing;
        }
        self.smart = Some(smart);
    }
}

/// Uma linha do que o Windows conta: `nome|tipo|saúde|ligação|rotação|tamanho|horas|desgaste|vai
/// falhar|blocos ruins|outros erros|do sistema|número|modelo|firmware|os 512 bytes dele|dias sem
/// resposta`. O que ele não sabe vem vazio.
pub fn drive_from(line: &str) -> Option<Drive> {
    let pieces: Vec<_> = line.split('|').map(str::trim).collect();
    let [name, media, health, bus, spin, bytes, hours, wear, predicts, bad, slow, system, ref rest @ ..] =
        pieces[..]
    else {
        return None;
    };
    // Pen drive e HD de levar para casa não são o computador.
    if bus == "USB" {
        return None;
    }
    let number = |text: &str| text.parse::<u64>().ok();
    let kind = match (media, bus, number(spin)) {
        ("SSD", ..) | (_, "NVMe", _) => Kind::Ssd,
        ("HDD", ..) => Kind::Hdd,
        // O Windows usa o maior número possível para "não sei".
        (_, _, Some(speed)) if speed > 0 && speed < 100_000 => Kind::Hdd,
        _ => Kind::Unknown,
    };
    let (bad, slow) = (number(bad).unwrap_or(0), number(slow).unwrap_or(0));
    let more = |at: usize| rest.get(at).copied().unwrap_or_default();
    let smart = BASE64_STANDARD
        .decode(more(3))
        .ok()
        .and_then(|data| smart::ata(more(1), more(2), kind, &data));
    let wear = smart
        .as_ref()
        .and_then(|smart| smart.life)
        .map(|left| 100 - left)
        .or_else(|| number(wear))
        .filter(|_| kind != Kind::Hdd);
    let told = match health {
        "Healthy" => Health::Good,
        "Warning" => Health::Worn,
        "Unhealthy" => Health::Failing,
        _ => Health::Unknown,
    };
    // O próprio Windows costuma dizer que está tudo bem até o fim: os sinais valem mais.
    // Falta de resposta não é desgaste. Quem junta os dias e as quedas de energia é a API.
    let stall_days = rest.get(4).map(|days| {
        days.split(',')
            .filter(|day| !day.is_empty())
            .map(str::to_owned)
            .collect()
    });
    let signs = if predicts == "1" || bad >= 10 {
        Health::Failing
    } else if bad > 0
        || (stall_days.is_none() && slow >= 5)
        || wear.map_or(false, |w| w >= WORN_OUT)
    {
        Health::Worn
    } else {
        Health::Unknown
    };
    let mut drive = Drive {
        name: name.to_owned(),
        kind,
        health: told.max(signs),
        bytes: number(bytes).unwrap_or(0),
        // Zero é disco que não conta.
        hours: number(hours).filter(|h| *h > 0),
        wear,
        errors: bad + slow,
        blocks: bad,
        stalls: slow,
        stall_days,
        system: system == "1",
        bus: match bus {
            "SATA" | "ATA" => Bus::Sata,
            "NVMe" => Bus::Nvme,
            _ => Bus::Other,
        },
        smart: None,
        number: more(0).parse().ok(),
    };
    if let Some(smart) = smart {
        drive.learn(smart);
    }
    Some(drive)
}

#[derive(Debug, Serialize)]
pub struct Look {
    pub drives: Vec<Drive>,
    pub heaps: Vec<Tally>,
    pub starters: Vec<Starter>,
    /// Sem webPosto não há o que liberar.
    pub shield: Option<Shield>,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Cleaned {
    pub bytes: u64,
    pub files: u64,
    /// Parou no prazo, e ainda há o que tirar.
    pub more: bool,
}

/// O sistema por baixo.
pub trait Tuner {
    fn drives(&mut self) -> Vec<Drive>;
    fn heaps(&mut self) -> Vec<Heap>;
    fn starters(&mut self) -> Vec<Starter>;
    fn switch_starter(&mut self, id: &str, on: bool) -> Result<(), String>;
    fn shield(&mut self) -> Option<Shield>;
    /// Diminui uma proteção, ou a devolve: só quando a pessoa pede e confirma.
    fn free_station(&mut self, free: bool) -> Result<(), String>;
}

pub fn look(tuner: &mut dyn Tuner) -> Look {
    let start = Instant::now();
    Look {
        drives: tuner.drives(),
        heaps: tuner
            .heaps()
            .iter()
            .map(|heap| sweep(heap, false, start + LOOK_LIMIT))
            .collect(),
        starters: tuner.starters(),
        shield: tuner.shield(),
    }
}

pub fn clean(tuner: &mut dyn Tuner, keys: &[String]) -> Cleaned {
    let start = Instant::now();
    tuner
        .heaps()
        .iter()
        .filter(|heap| keys.iter().any(|key| key == heap.key))
        .map(|heap| sweep(heap, true, start + CLEAN_LIMIT))
        .fold(Cleaned::default(), |all, heap| Cleaned {
            bytes: all.bytes + heap.bytes,
            files: all.files + heap.files,
            more: all.more || heap.more,
        })
}

/// O que há para tirar, ou o que se tirou.
fn sweep(heap: &Heap, delete: bool, until: Instant) -> Tally {
    let mut all = Tally {
        key: heap.key,
        ..Tally::default()
    };
    let limit = SystemTime::now() - heap.rest;
    for folder in heap.folders.iter().filter(|f| is_plain(f)) {
        let Ok(entries) = fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            if Instant::now() > until {
                all.more = true;
                return all;
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            // O que sobrou de uma limpeza interrompida sai na seguinte.
            let ours = name.ends_with(ASIDE);
            if !ours && IN_USE.iter().any(|kept| name.starts_with(kept)) {
                continue;
            }
            let path = entry.path();
            let Some(found) = weigh(&path, until) else {
                continue;
            };
            if !ours && found.newest > limit {
                continue;
            }
            let (bytes, files) = if delete {
                remove(&path, &found, until)
            } else {
                (found.bytes, found.files)
            };
            all.bytes += bytes;
            all.files += files;
        }
    }
    all
}

/// Uma pasta de verdade do começo ao fim. Quem usa o computador manda na pasta temporária dele, e
/// poderia ter trocado ela por um atalho para outro lugar.
pub(crate) fn is_plain(path: &Path) -> bool {
    path.is_dir()
        && path.ancestors().all(|part| {
            fs::symlink_metadata(part).map_or(false, |data| !data.file_type().is_symlink())
        })
}

struct Weight {
    bytes: u64,
    files: u64,
    newest: SystemTime,
    is_folder: bool,
}

/// `None`: atalho, ou algo que não se deixa ver.
fn weigh(path: &Path, until: Instant) -> Option<Weight> {
    let data = fs::symlink_metadata(path).ok()?;
    if data.file_type().is_symlink() {
        return None;
    }
    let mut all = Weight {
        bytes: if data.is_dir() { 0 } else { data.len() },
        files: u64::from(!data.is_dir()),
        newest: touched(&data),
        is_folder: data.is_dir(),
    };
    if !data.is_dir() {
        return Some(all);
    }
    for entry in fs::read_dir(path).ok()?.flatten() {
        // Sem ver tudo, não dá para dizer que é velho.
        if Instant::now() > until {
            return None;
        }
        // Atalho lá dentro sai com a pasta, sem que se siga por ele.
        if let Some(inner) = weigh(&entry.path(), until) {
            all.bytes += inner.bytes;
            all.files += inner.files;
            all.newest = all.newest.max(inner.newest);
        }
    }
    Some(all)
}

/// Arquivo extraído de um pacote guarda a data de anos atrás: vale também quando chegou aqui.
fn touched(data: &Metadata) -> SystemTime {
    let changed = data.modified().unwrap_or_else(|_| SystemTime::now());
    data.created().map_or(changed, |born| born.max(changed))
}

/// Devolve o que saiu de fato.
fn remove(path: &Path, found: &Weight, until: Instant) -> (u64, u64) {
    if !found.is_folder {
        return match fs::remove_file(path) {
            Ok(()) => (found.bytes, 1),
            Err(_) => (0, 0),
        };
    }
    // O Windows não muda o nome de pasta com arquivo aberto dentro. Sem este ensaio, sairia a metade
    // que não estava aberta, e o programa quebraria.
    let mut name = path.file_name().unwrap_or_default().to_owned();
    let aside = if name.to_string_lossy().ends_with(ASIDE) {
        path.to_owned()
    } else {
        name.push(ASIDE);
        path.with_file_name(name)
    };
    if aside != path && fs::rename(path, &aside).is_err() {
        return (0, 0);
    }
    if fs::remove_dir_all(&aside).is_ok() {
        return (found.bytes, found.files);
    }
    let left = weigh(&aside, until).map_or((found.bytes, found.files), |w| (w.bytes, w.files));
    (
        found.bytes.saturating_sub(left.0),
        found.files.saturating_sub(left.1),
    )
}

/// O que o Gerenciador de Tarefas anota ao desligar: ímpar é desligado, e depois vem quando.
pub fn is_approved(note: Option<&[u8]>) -> bool {
    note.and_then(|bytes| bytes.first())
        .map_or(true, |first| first % 2 == 0)
}

/// `now` é a hora do Windows: centenas de nanossegundos desde 1601.
pub fn approval(on: bool, now: u64) -> Vec<u8> {
    let mut note = vec![if on { 2 } else { 3 }, 0, 0, 0];
    note.extend_from_slice(&if on { 0 } else { now }.to_le_bytes());
    note
}

/// `"C:\x y\a.exe" /fundo` e `C:\x y\a.exe /fundo`, os dois, para `C:\x y\a.exe`.
pub fn program_of(command: &str) -> String {
    let command = command.trim();
    if let Some(quoted) = command.strip_prefix('"') {
        return quoted.split('"').next().unwrap_or_default().to_owned();
    }
    let low = command.to_ascii_lowercase();
    let end = [".exe", ".bat", ".cmd", ".vbs", ".lnk"]
        .iter()
        .filter_map(|kind| low.find(kind).map(|at| at + kind.len()))
        .min();
    match end {
        Some(end) => command[..end].to_owned(),
        None => command
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned(),
    }
}

/// O mesmo item tem o mesmo nome curto de uma leitura para a outra.
pub fn starter_id(place: &str, name: &str) -> String {
    digest::digest(&digest::SHA256, format!("{place}\n{name}").as_bytes())
        .as_ref()
        .iter()
        .take(12)
        .fold(String::new(), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

pub fn is_ours(program: &str) -> bool {
    let low = program.to_lowercase();
    low.contains("ao-lado") || low.contains("ao lado") || low.contains("aolado")
}

/// As pastas temporárias de cada pessoa e as do Windows.
pub fn windows_heaps(profiles: &[PathBuf], windows: &Path) -> Vec<Heap> {
    vec![
        Heap {
            key: "users",
            folders: profiles
                .iter()
                .map(|p| p.join("AppData").join("Local").join("Temp"))
                .collect(),
            rest: OLD,
        },
        Heap {
            key: "windows",
            folders: vec![windows.join("Temp")],
            rest: OLD,
        },
        Heap {
            key: "prefetch",
            folders: vec![windows.join("Prefetch")],
            rest: Duration::ZERO,
        },
    ]
}

/// O nome de quem usa, pela pasta dele.
pub fn person(profile: &Path) -> String {
    let path = shown(profile);
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smart::tests::{a400, nvme_log};

    struct Fake(PathBuf);
    impl Tuner for Fake {
        fn drives(&mut self) -> Vec<Drive> {
            vec![]
        }
        fn heaps(&mut self) -> Vec<Heap> {
            vec![
                Heap {
                    key: "users",
                    folders: vec![self.0.join("temp"), self.0.join("nao-existe")],
                    rest: Duration::from_millis(300),
                },
                Heap {
                    key: "prefetch",
                    folders: vec![self.0.join("prefetch")],
                    rest: Duration::ZERO,
                },
            ]
        }
        fn starters(&mut self) -> Vec<Starter> {
            vec![]
        }
        fn switch_starter(&mut self, _: &str, _: bool) -> Result<(), String> {
            Ok(())
        }
        fn shield(&mut self) -> Option<Shield> {
            None
        }
        fn free_station(&mut self, _: bool) -> Result<(), String> {
            Ok(())
        }
    }

    fn cleaned(bytes: u64, files: u64) -> Cleaned {
        Cleaned {
            bytes,
            files,
            more: false,
        }
    }

    fn place(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("teste-tune-{name}-{}", std::process::id()));
        fs::remove_dir_all(&root).ok();
        fs::create_dir_all(root.join("temp")).unwrap();
        fs::create_dir_all(root.join("prefetch")).unwrap();
        fs::canonicalize(root).unwrap()
    }

    fn put(path: &Path, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![b'x'; bytes]).unwrap();
    }

    #[test]
    fn prefetch_sai_inteiro_e_so_o_que_foi_pedido() {
        let root = place("prefetch");
        put(&root.join("prefetch/A.pf"), 100);
        put(&root.join("temp/novo.tmp"), 50);
        let mut fake = Fake(root.clone());
        let seen = look(&mut fake);
        assert_eq!((seen.heaps[1].bytes, seen.heaps[1].files), (100, 1));
        // O arquivo de agora há pouco pode estar em uso.
        assert_eq!(seen.heaps[0].bytes, 0);
        assert!(root.join("prefetch/A.pf").exists(), "olhar não apaga");
        let done = clean(&mut fake, &["users".to_owned()]);
        assert_eq!(done, cleaned(0, 0));
        let done = clean(&mut fake, &["prefetch".to_owned()]);
        assert_eq!(done, cleaned(100, 1));
        assert!(root.join("temp/novo.tmp").exists());
        assert!(!root.join("prefetch/A.pf").exists());
    }

    #[test]
    fn apaga_o_velho_e_deixa_o_que_e_novo_ou_do_java() {
        let root = place("idade");
        let temp = root.join("temp");
        put(&temp.join("velho.tmp"), 10);
        put(&temp.join("pacote/a/b.dll"), 20);
        put(&temp.join("misto/velho.dll"), 30);
        put(&temp.join("tomcat.8080.99/work/x"), 50);
        put(&temp.join("resto.ao-lado-limpando/x"), 5);
        std::thread::sleep(Duration::from_millis(400));
        put(&temp.join("misto/novo.log"), 40);
        put(&temp.join("agora.tmp"), 60);
        // Extraído agora de um pacote antigo: a data é velha, e o arquivo não.
        let when = SystemTime::now() - Duration::from_secs(9_000_000);
        let file = fs::File::create(temp.join("extraido.dll")).unwrap();
        file.set_modified(when).unwrap();
        let mut fake = Fake(root);
        assert_eq!(look(&mut fake).heaps[0].bytes, 35);
        let done = clean(&mut fake, &["users".to_owned()]);
        assert_eq!(done, cleaned(35, 3));
        let mut left: Vec<_> = fs::read_dir(&temp)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            ["agora.tmp", "extraido.dll", "misto", "tomcat.8080.99"]
        );
        assert!(temp.join("misto/velho.dll").exists());
    }

    #[cfg(unix)]
    #[test]
    fn atalho_nao_leva_a_limpeza_para_outro_lugar() {
        use std::os::unix::fs::symlink;
        let root = place("atalho");
        put(&root.join("importante/nota.xml"), 10);
        symlink(root.join("importante"), root.join("prefetch/atalho")).unwrap();
        put(&root.join("prefetch/pasta/x.pf"), 5);
        symlink(root.join("importante"), root.join("prefetch/pasta/atalho")).unwrap();
        let all = ["prefetch".to_owned()];
        let done = clean(&mut Fake(root.clone()), &all);
        assert_eq!(done, cleaned(5, 1));
        assert!(root.join("importante/nota.xml").exists());
        // A própria pasta trocada por um atalho: não se mexe em nada.
        fs::remove_dir_all(root.join("prefetch")).unwrap();
        symlink(root.join("importante"), root.join("prefetch")).unwrap();
        let done = clean(&mut Fake(root.clone()), &all);
        assert_eq!(done, cleaned(0, 0));
        assert!(root.join("importante/nota.xml").exists());
    }

    #[test]
    fn diz_o_tipo_e_a_saude_do_disco() {
        let of = |line: &str| {
            let d = drive_from(line).unwrap();
            (d.kind, d.health)
        };
        let good = drive_from("KINGSTON|SSD|Healthy|SATA|0|240057409536|9120|12|0|0|0|1").unwrap();
        assert_eq!((good.kind, good.health), (Kind::Ssd, Health::Good));
        assert_eq!(
            (good.hours, good.wear, good.system),
            (Some(9120), Some(12), true)
        );
        // "Healthy" com bloco ruim não está bom.
        let hd = "SEAGATE|HDD|Healthy|SATA|7200|500107862016|41000||0";
        assert_eq!(of(&format!("{hd}|0|0|1")), (Kind::Hdd, Health::Good));
        assert_eq!(of(&format!("{hd}|2|0|1")), (Kind::Hdd, Health::Worn));
        assert_eq!(of(&format!("{hd}|40|3|1")), (Kind::Hdd, Health::Failing));
        assert_eq!(of("X|SSD|Healthy|SATA|0|1||95|0|0|0|1").1, Health::Worn);
        assert_eq!(of("X|SSD|Warning|SATA|0|1||5|1|0|0|1").1, Health::Failing);
        // Windows antigo, ou controladora que esconde o disco.
        assert_eq!(
            of("X|||RAID|4294967295|1||||||"),
            (Kind::Unknown, Health::Unknown)
        );
        assert_eq!(of("X|Unspecified|Healthy|SATA|5400|1||||||").0, Kind::Hdd);
        assert_eq!(of("X|Unspecified|Healthy|NVMe||1||||||").0, Kind::Ssd);
        assert!(drive_from("PEN|Unspecified|Healthy|USB||1||||||").is_none());
        assert!(drive_from("lixo").is_none());
    }

    #[test]
    fn separa_bloco_ruim_de_falta_de_resposta() {
        let of = |tail: &str| {
            let line = format!("KINGSTON SA400S37240G|SSD|Healthy|SATA|0|240057409536|||0|{tail}");
            drive_from(&line).unwrap()
        };
        let data = BASE64_STANDARD.encode(a400());
        let found = of(&format!(
            "0|39|1|0|KINGSTON SA400S37240G|SAI20103|{data}|2026-12-23"
        ));
        assert_eq!((found.errors, found.blocks, found.stalls), (39, 0, 39));
        assert_eq!(found.health, Health::Good, "uma rajada não gasta o disco");
        assert_eq!((found.bus, found.number), (Bus::Sata, Some(0)));
        assert_eq!((found.wear, found.hours), (Some(18), Some(23_532)));
        let told = serde_json::json!(found);
        assert_eq!(told["bus"], "sata");
        assert_eq!(told["stallDays"], serde_json::json!(["2026-12-23"]));
        assert_eq!(told["smart"]["phy"], 145);
        assert!(told.get("number").is_none());
        // Calado, ou programa do Windows que não deixa ler: fica o que já se sabia.
        let quiet = of("2|3|1|0|KINGSTON SA400S37240G|SAI20103||");
        assert_eq!(quiet.stall_days, Some(vec![]));
        assert_eq!(
            (quiet.smart, quiet.blocks, quiet.health),
            (None, 2, Health::Worn)
        );
        assert_eq!(of("0|0|1|0|X|1|%%%").smart, None);
    }

    #[test]
    fn nvme_no_fim_da_vida_e_dito_por_ele() {
        let line = "WD SN350|SSD|Healthy|NVMe|0|1||3|0|0|0|1|2|WD SN350|1|";
        let mut drive = drive_from(line).unwrap();
        assert_eq!((drive.bus, drive.number), (Bus::Nvme, Some(2)));
        drive.learn(smart::nvme(&nvme_log(0, 7, &[])).unwrap());
        assert_eq!((drive.health, drive.wear), (Health::Good, Some(7)));
        drive.learn(smart::nvme(&nvme_log(0, 91, &[])).unwrap());
        assert_eq!(drive.health, Health::Worn);
        drive.learn(smart::nvme(&nvme_log(0b1000, 91, &[])).unwrap());
        assert_eq!(drive.health, Health::Failing);
    }

    #[test]
    fn anota_igual_ao_gerenciador_de_tarefas() {
        assert!(is_approved(None), "sem anotação, liga");
        assert!(is_approved(Some(&[2, 0, 0, 0])) && is_approved(Some(&[6])));
        assert!(!is_approved(Some(&[3, 0, 0, 0])) && !is_approved(Some(&[7])));
        assert_eq!(approval(true, 99), [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let off = approval(false, 1);
        assert_eq!(off, [3, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        assert!(!is_approved(Some(&off)));
    }

    #[test]
    fn acha_o_programa_no_comando() {
        for (command, program) in [
            (
                r#""C:\Arquivos de Programas\a.exe" --x"#,
                r"C:\Arquivos de Programas\a.exe",
            ),
            (
                r"C:\Program Files\b\b.exe /background",
                r"C:\Program Files\b\b.exe",
            ),
            ("rundll32 x.dll,Run", "rundll32"),
            ("", ""),
        ] {
            assert_eq!(program_of(command), program);
        }
        assert!(is_ours(r"C:\Program Files\Ao Lado\ao-lado.exe"));
        assert!(!is_ours(r"C:\Quality\PDV.exe"));
        assert_ne!(starter_id("a", "b"), starter_id("a", "c"));
        assert_eq!(person(Path::new(r"C:\Users\Caixa 1")), "Caixa 1");
    }
}

//! Os registros antigos do webPosto: quanto ocupam, e apagar os velhos quando uma pessoa pede.
//!
//! Apagar não tem volta. O servidor só diz o prazo. Aqui se decide o que é registro, pelo nome e pela
//! data, os dois juntos: o que não se reconhece fica. Nota, banco e configuração nunca têm um nome destes.

use crate::{
    automation_log::{date_of, days_of, Clock},
    tune::is_plain,
};
use serde::Serialize;
use std::{
    fs::{self, Metadata},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, UNIX_EPOCH},
};

const FOLDER: &str = "LOG";
/// O suporte volta a registros de semanas atrás para achar a causa de um erro.
pub const LEAST_DAYS: i64 = 90;
/// Mais velho que isto é relógio que já esteve errado, e a data não prova nada.
const MOST_DAYS: i64 = 10 * 365;
/// A hora virando, e o fuso ou o relógio acertado, mudam o dia de um arquivo por pouco.
const BEFORE: i64 = 1;
const AFTER: i64 = 2;
/// A pasta, e como começa o nome dos arquivos dela.
const PROGRAMS: [(&str, &str); 7] = [
    ("webpostoleituraautomacao", "webpostoleituraautomacao"),
    ("integra", "logintegraweb"),
    ("webpostofiscalserver", "webpostofiscalserver"),
    ("webpostopayserver", "spring"),
    ("qualitypdv_paf", "qualitypdv_paf"),
    ("pulserweb", "pulserweb"),
    ("webpostopulser", "webpostopulser"),
];
/// Um arquivinho por erro do PDV: são dezenas de milhares, e por isso vêm por último.
const MANY: &str = "pdv";
/// Ano, mês, dia e o arquivo, dentro da pasta do programa.
const DEEPEST: usize = 6;

/// O posto está vendendo, em computador fraco.
pub struct Limits {
    pub time: Duration,
    /// Quantos arquivos ver antes de descansar.
    pub page: u64,
    pub rest: Duration,
}

impl Limits {
    pub fn to_look() -> Self {
        Self {
            time: Duration::from_secs(90),
            page: 200,
            rest: Duration::from_millis(15),
        }
    }
    pub fn to_clean() -> Self {
        Self {
            time: Duration::from_secs(240),
            page: 50,
            ..Self::to_look()
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Sum {
    pub files: u64,
    pub bytes: u64,
}

impl Sum {
    fn add(&mut self, bytes: u64) {
        self.files += 1;
        self.bytes += bytes;
    }
}

/// O que sairia com um prazo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Span {
    pub days: i64,
    /// O último dia que sairia, `AAAA-MM-DD`.
    pub until: String,
    #[serde(flatten)]
    pub sum: Sum,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Look {
    /// Tudo que há na pasta, reconhecido ou não.
    #[serde(flatten)]
    pub sum: Sum,
    /// O que não se reconhece, e por isso nunca sai.
    pub unknown: Sum,
    pub spans: Vec<Span>,
    /// Não deu para ver tudo.
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cleaned {
    #[serde(flatten)]
    pub sum: Sum,
    pub until: String,
    /// Os que o Windows não deixou apagar.
    pub left: u64,
    pub more: bool,
}

/// O dia de hoje aqui. `server` é a hora de quem mandou: com o relógio daqui adiantado, tudo pareceria
/// velho, e vale a menor das duas.
pub fn today(clock: Clock, server: Option<i64>) -> i64 {
    let now = server.map_or(clock.now, |server| server.min(clock.now));
    day_at(now / 1_000 + clock.offset)
}

fn day_at(seconds: i64) -> i64 {
    seconds.div_euclid(86_400)
}

fn may_use(days: i64) -> Result<(), String> {
    if (LEAST_DAYS..=MOST_DAYS).contains(&days) {
        return Ok(());
    }
    Err(format!(
        "Os registros dos últimos {LEAST_DAYS} dias não são apagados."
    ))
}

pub fn look(
    root: &Path,
    days: &[i64],
    (today, offset): (i64, i64),
    limits: &Limits,
    stop: &AtomicBool,
) -> Result<Look, String> {
    for days in days {
        may_use(*days)?;
    }
    let mut found = Look {
        sum: Sum::default(),
        unknown: Sum::default(),
        spans: days
            .iter()
            .map(|days| Span {
                days: *days,
                until: date_of(today - days - 1),
                sum: Sum::default(),
            })
            .collect(),
        more: false,
    };
    found.more = walk(root, limits, stop, |_, parts, data| {
        found.sum.add(data.len());
        match day_of(parts, data, offset) {
            Some(day) => {
                for span in &mut found.spans {
                    if is_old(day, today, span.days) {
                        span.sum.add(data.len());
                    }
                }
            }
            None => found.unknown.add(data.len()),
        }
    })?;
    Ok(found)
}

pub fn clean(
    root: &Path,
    days: i64,
    (today, offset): (i64, i64),
    limits: &Limits,
    stop: &AtomicBool,
) -> Result<Cleaned, String> {
    may_use(days)?;
    let mut done = Cleaned {
        sum: Sum::default(),
        until: date_of(today - days - 1),
        left: 0,
        more: false,
    };
    done.more = walk(root, limits, stop, |path, parts, data| {
        let old = |data: &Metadata| {
            day_of(parts, data, offset).map_or(false, |day| is_old(day, today, days))
        };
        if !old(data) {
            return;
        }
        // De novo, no próprio arquivo: a lista da pasta atrasa, e ele pode ter virado outra coisa.
        let Some(data) = fs::symlink_metadata(path).ok().filter(|d| d.is_file()) else {
            return;
        };
        if !old(&data) {
            return;
        }
        match fs::remove_file(path) {
            Ok(()) => done.sum.add(data.len()),
            Err(_) => done.left += 1,
        }
    })?;
    Ok(done)
}

fn is_old(day: i64, today: i64, days: i64) -> bool {
    day < today - days && day > today - MOST_DAYS
}

/// Anda pela pasta de registros, sem seguir atalho. Devolve se ficou algo sem ver.
fn walk(
    root: &Path,
    limits: &Limits,
    stop: &AtomicBool,
    mut each: impl FnMut(&Path, &[String], &Metadata),
) -> Result<bool, String> {
    let top = root.join(FOLDER);
    if !is_plain(&top) {
        return Err("Não achei a pasta de registros do webPosto.".to_owned());
    }
    let until = Instant::now() + limits.time;
    let mut more = false;
    let mut seen = 0_u64;
    let mut folders: Vec<(PathBuf, Vec<String>)> = vec![(top, vec![])];
    while let Some((folder, parts)) = folders.pop() {
        // Trocada por um atalho depois de vista: o de dentro é de outro lugar.
        if !is_plain(&folder) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&folder) else {
            more = true;
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen % limits.page == 0 {
                std::thread::sleep(limits.rest);
            }
            if stop.load(Ordering::Relaxed) || Instant::now() > until {
                return Ok(true);
            }
            // Não segue atalho.
            let Ok(data) = entry.metadata() else {
                continue;
            };
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let mut parts = parts.clone();
            parts.push(name.to_lowercase());
            if data.is_file() {
                each(&entry.path(), &parts, &data);
            } else if data.is_dir() && parts.len() < DEEPEST {
                // O último da pilha é o próximo: a dos arquivinhos espera no fundo.
                let at = if parts == [MANY] { 0 } else { folders.len() };
                folders.insert(at, (entry.path(), parts));
            }
        }
    }
    Ok(more)
}

/// O dia deste registro. `None`: não é um que se reconheça, ou o nome e a data não combinam.
fn day_of(parts: &[String], data: &Metadata, offset: i64) -> Option<i64> {
    let changed = data.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let changed = day_at(changed.as_secs() as i64 + offset);
    match told(parts)? {
        Told::Nothing => Some(changed),
        Told::Day(day) => (day - BEFORE..=day + AFTER)
            .contains(&changed)
            .then(|| day.max(changed)),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Told {
    Day(i64),
    /// Numerado: o nome diz que o arquivo encheu e foi guardado, e não quando.
    Nothing,
}

/// O que o caminho diz, já em minúsculas, a partir da pasta de registros.
fn told(parts: &[String]) -> Option<Told> {
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let (folder, rest) = parts.split_first()?;
    let (file, folders) = rest.split_last()?;
    if *folder == MANY {
        let name = file
            .strip_suffix(".txt")
            .or_else(|| file.strip_suffix(".log"))?;
        return day_in(name).map(Told::Day);
    }
    let (_, stem) = PROGRAMS.iter().find(|(name, _)| name == folder)?;
    let tail = file.strip_prefix(stem)?;
    match folders {
        [] => rolled(tail),
        [year, month, date] => {
            let day = day_from(year, month, date)?;
            let number = tail.strip_suffix(".txt")?;
            let number = number.strip_prefix('_').unwrap_or(number);
            (is_number(number) && number.starts_with(year)).then_some(Told::Day(day))
        }
        _ => None,
    }
}

/// `.12.log.zip`, e no Pay `.log.2026-12-30.0.gz`. O arquivo vivo não tem número.
fn rolled(tail: &str) -> Option<Told> {
    let pieces: Vec<_> = tail.strip_prefix('.')?.split('.').collect();
    match pieces[..] {
        [number, "log", "zip" | "gz"] if is_number(number) => Some(Told::Nothing),
        ["log", day, number, "gz"] if is_number(number) => days_of(day).map(Told::Day),
        _ => None,
    }
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.len() <= 14 && text.bytes().all(|b| b.is_ascii_digit())
}

/// A única data escrita no nome. Duas diferentes, ou uma que se lê de dois jeitos, não dizem nada.
fn day_in(name: &str) -> Option<i64> {
    let pieces: Vec<&str> = name
        .split(|c: char| !c.is_ascii_digit())
        .filter(|piece| !piece.is_empty())
        .collect();
    // Junto, com ou sem a hora depois.
    let whole = pieces
        .iter()
        .filter(|piece| matches!(piece.len(), 8 | 10 | 12 | 14 | 17))
        .flat_map(|p| {
            [
                day_from(&p[..4], &p[4..6], &p[6..8]),
                day_from(&p[4..8], &p[2..4], &p[..2]),
            ]
        });
    // Separado por dois sinais iguais: o que vem depois costuma ser a hora.
    let apart = (0..name.len()).flat_map(|at| {
        let cut = |from: usize, to: usize| name.get(at + from..at + to);
        let alone = |text: Option<&str>| !text.is_some_and(is_number);
        let bounded = alone(name.get(at.wrapping_sub(1)..at)) && alone(cut(10, 11));
        let same =
            |a: usize, b: usize| bounded && cut(a, a + 1) == cut(b, b + 1) && alone(cut(a, a + 1));
        let day = |year: Option<&str>, month: Option<&str>, date: Option<&str>| {
            day_from(year?, month?, date?)
        };
        [
            day(cut(0, 4), cut(5, 7), cut(8, 10)).filter(|_| same(4, 7)),
            day(cut(6, 10), cut(3, 5), cut(0, 2)).filter(|_| same(2, 5)),
        ]
    });
    let mut days: Vec<i64> = whole.chain(apart).flatten().collect();
    days.sort_unstable();
    days.dedup();
    match days[..] {
        [day] => Some(day),
        _ => None,
    }
}

/// Mês e dia com ou sem o zero à esquerda.
fn day_from(year: &str, month: &str, date: &str) -> Option<i64> {
    let short = |text: &str| is_number(text) && text.len() <= 2;
    if year.len() != 4 || !year.starts_with("20") || !short(month) || !short(date) {
        return None;
    }
    days_of(&format!("{year}-{month:0>2}-{date:0>2}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    /// 02/01/2027, e Brasília.
    const TODAY: i64 = 20_820;
    const WHERE: (i64, i64) = (TODAY, -3 * 3_600);

    fn quick() -> Limits {
        Limits {
            time: Duration::from_secs(20),
            page: 1_000,
            rest: Duration::ZERO,
        }
    }

    struct Place(PathBuf);
    impl Place {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("ao-lado-velhos-{name}-{}", std::process::id()));
            fs::remove_dir_all(&root).ok();
            fs::create_dir_all(root.join("LOG")).unwrap();
            Self(fs::canonicalize(root).unwrap())
        }
        /// Escrito pela última vez ao meio-dia de `day`.
        fn put(&self, name: &str, day: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, [b'x'; 10]).unwrap();
            let noon = days_of(day).unwrap() * 86_400 + 15 * 3_600;
            let when = SystemTime::UNIX_EPOCH + Duration::from_secs(noon as u64);
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(when).unwrap();
            path
        }
        fn look(&self, days: &[i64]) -> Look {
            look(&self.0, days, WHERE, &quick(), &AtomicBool::new(false)).unwrap()
        }
        fn clean(&self, days: i64) -> Cleaned {
            clean(&self.0, days, WHERE, &quick(), &AtomicBool::new(false)).unwrap()
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    const OLD: [(&str, &str); 10] = [
        (
            "LOG/webPostoLeituraAutomacao/webPostoLeituraAutomacao.7.log.zip",
            "2026-05-01",
        ),
        (
            "LOG/webPostoLeituraAutomacao/2026/5/1/webPostoLeituraAutomacao_20265113.txt",
            "2026-05-01",
        ),
        (
            "LOG/Integra/2026/05/01/LogIntegraWeb2026050113.txt",
            "2026-05-01",
        ),
        (
            "LOG/webPostoFiscalServer/2026/05/01/webPostoFiscalServer_2026050113.txt",
            "2026-05-02",
        ),
        (
            "LOG/webPostoPayServer/spring.log.2026-05-01.0.gz",
            "2026-05-02",
        ),
        ("LOG/QualityPDV_PAF/QualityPDV_PAF.12.log.gz", "2026-05-01"),
        ("LOG/PulserWeb/PulserWeb.3.log.zip", "2026-05-01"),
        ("LOG/PDV/Excecao_20260501_101500.txt", "2026-05-01"),
        ("LOG/PDV/erro 01-05-2026 10-15-00.log", "2026-05-01"),
        ("LOG/PDV/20260501101500123.txt", "2026-05-01"),
    ];

    #[test]
    fn apaga_so_registro_velho_de_nome_conhecido() {
        let place = Place::new("velho");
        let old: Vec<_> = OLD.iter().map(|(name, day)| place.put(name, day)).collect();
        let kept: Vec<_> = [
            // O vivo, mesmo parado há meses: outra versão do programa pode voltar a ele.
            (
                "LOG/webPostoFiscalServer/webPostoFiscalServer.log",
                "2026-05-01",
            ),
            ("LOG/webPostoPayServer/spring.log", "2026-05-01"),
            // De hoje, e de há pouco.
            ("LOG/PulserWeb/PulserWeb.4.log.zip", "2027-01-02"),
            (
                "LOG/Integra/2027/01/02/LogIntegraWeb2027010209.txt",
                "2027-01-02",
            ),
            (
                "LOG/Integra/2026/12/01/LogIntegraWeb2026120109.txt",
                "2026-12-01",
            ),
            // O nome diz um dia, e o arquivo outro.
            (
                "LOG/Integra/2026/05/02/LogIntegraWeb2026050209.txt",
                "2026-12-30",
            ),
            (
                "LOG/Integra/2026/05/03/LogIntegraWeb2026050309.txt",
                "2025-01-01",
            ),
            ("LOG/PDV/Excecao_20261230.txt", "2026-05-01"),
            // Nome parecido.
            (
                "LOG/Integra/2026/05/01/LogIntegraWeb2026050113.txt.xml",
                "2026-05-01",
            ),
            ("LOG/Integra/2026/05/01/certificado.pfx", "2026-05-01"),
            (
                "LOG/Integra/2026/05/01/LogIntegraWeb_nota.txt",
                "2026-05-01",
            ),
            (
                "LOG/Integra/2026/13/01/LogIntegraWeb2026130113.txt",
                "2026-05-01",
            ),
            (
                "LOG/Integra/2026/05/01/dentro/LogIntegraWeb2026050113.txt",
                "2026-05-01",
            ),
            ("LOG/QualityPDV_PAF/QualityPDV_PAF.log.zip", "2026-05-01"),
            (
                "LOG/QualityPDV_PAF/QualityPDV_PAF.12.log.zip.bak",
                "2026-05-01",
            ),
            ("LOG/QualityPDV_PAF/PulserWeb.12.log.zip", "2026-05-01"),
            ("LOG/webPostoPDV/backup.1.log.zip", "2026-05-01"),
            ("LOG/webPostoLeituraAutomacao.1.log.zip", "2026-05-01"),
            // Nota, com a data no meio dos 44 números, e sem data nenhuma.
            ("LOG/PDV/20260501101500.xml", "2026-05-01"),
            (
                "LOG/PDV/24260501234567000189650010000012341000012345.txt",
                "2026-05-01",
            ),
            ("LOG/PDV/excecao.txt", "2026-05-01"),
            ("LOG/PDV/de 20260501 a 20260502.txt", "2026-05-01"),
            // Relógio que já esteve errado.
            ("LOG/PulserWeb/PulserWeb.5.log.zip", "2009-01-01"),
            // Fora da pasta de registros.
            ("Conf/PulserWeb.1.log.zip", "2026-05-01"),
            ("Certificado/PDV/20260501.txt", "2026-05-01"),
            ("XML/PDV/20260501.txt", "2026-05-01"),
        ]
        .iter()
        .map(|(name, day)| place.put(name, day))
        .collect();

        let seen = place.look(&[90, 365]);
        assert_eq!(
            seen.spans[0].sum,
            Sum {
                files: 10,
                bytes: 100
            }
        );
        assert_eq!(seen.spans[0].until, "2026-10-03");
        assert_eq!(seen.spans[1].sum, Sum::default());
        assert_eq!(seen.sum.files, 10 + 23);
        assert!(!seen.more);
        assert!(old.iter().all(|path| path.exists()), "olhar não apaga");

        let done = place.clean(90);
        assert_eq!((done.sum.files, done.left, done.more), (10, 0, false));
        assert!(old.iter().all(|path| !path.exists()));
        for path in &kept {
            assert!(path.exists(), "{}", path.display());
        }
        assert_eq!(place.clean(90).sum, Sum::default());
    }

    #[test]
    fn o_prazo_conta_o_dia_inteiro_e_nunca_e_menor_que_noventa() {
        let place = Place::new("prazo");
        let last = place.put("LOG/PulserWeb/PulserWeb.1.log.zip", "2026-10-03");
        let first = place.put("LOG/PulserWeb/PulserWeb.2.log.zip", "2026-10-04");
        for days in [89, 0, -1, i64::MAX] {
            let stop = AtomicBool::new(false);
            assert!(clean(&place.0, days, WHERE, &quick(), &stop).is_err());
            assert!(look(&place.0, &[90, days], WHERE, &quick(), &stop).is_err());
        }
        assert_eq!(place.clean(90).sum.files, 1);
        assert!(!last.exists() && first.exists());
    }

    #[test]
    fn relogio_adiantado_nao_envelhece_ninguem() {
        let server = 1_798_880_400_000;
        let at = |now| Clock {
            now,
            offset: -3 * 3_600,
        };
        let right = today(at(server), Some(server));
        assert_eq!(right, TODAY);
        let years = 5 * 365 * 86_400_000;
        assert_eq!(today(at(server + years), Some(server)), right);
        // Atrasado: apaga menos do que podia, e nunca mais.
        assert!(today(at(server - years), Some(server)) < right);
    }

    #[cfg(unix)]
    #[test]
    fn atalho_nao_leva_para_outro_lugar() {
        use std::os::unix::fs::symlink;
        let place = Place::new("atalho");
        let other = place.put("fora/2026/05/01/LogIntegraWeb2026050113.txt", "2026-05-01");
        let zip = place.put("fora/PulserWeb.1.log.zip", "2026-05-01");
        symlink(place.0.join("fora"), place.0.join("LOG/Integra")).unwrap();
        fs::create_dir_all(place.0.join("LOG/PulserWeb")).unwrap();
        symlink(&zip, place.0.join("LOG/PulserWeb/PulserWeb.1.log.zip")).unwrap();
        assert_eq!(place.clean(90).sum, Sum::default());
        assert!(other.exists() && zip.exists());
        // A própria pasta de registros trocada.
        fs::remove_dir_all(place.0.join("LOG")).unwrap();
        symlink(place.0.join("fora"), place.0.join("LOG")).unwrap();
        let stop = AtomicBool::new(false);
        assert!(clean(&place.0, 90, WHERE, &quick(), &stop).is_err());
        assert!(zip.exists());
    }

    #[test]
    fn a_pasta_dos_arquivinhos_fica_por_ultimo_e_o_prazo_diz_que_faltou() {
        let place = Place::new("muitos");
        for number in 0..300 {
            place.put(&format!("LOG/PDV/20260501 {number:04}x.txt"), "2026-05-01");
        }
        place.put("LOG/PulserWeb/PulserWeb.1.log.zip", "2026-05-01");
        let mut first = None;
        walk(
            &place.0,
            &quick(),
            &AtomicBool::new(false),
            |_, parts, _| {
                first.get_or_insert(parts[0].clone());
            },
        )
        .unwrap();
        assert_eq!(first.as_deref(), Some("pulserweb"));
        let slow = Limits {
            time: Duration::from_millis(30),
            page: 10,
            rest: Duration::from_millis(10),
        };
        let seen = look(&place.0, &[90], WHERE, &slow, &AtomicBool::new(false)).unwrap();
        assert!(seen.more && seen.sum.files < 301);
        let stopped = place.look(&[90]);
        assert_eq!((stopped.sum.files, stopped.more), (301, false));
        assert!(
            look(&place.0, &[90], WHERE, &quick(), &AtomicBool::new(true))
                .unwrap()
                .more
        );
    }
}

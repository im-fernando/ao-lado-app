//! O que a automação das bombas mandou num dia e o que o webPosto gravou, lido do registro da
//! Leitura Automação. Só lê arquivo deste computador: nada aqui conversa com a automação.
//!
//! O registro tem cartão, CPF e cliente. A ordem de lá escolhe só o dia e o bico, e o que sai é só o
//! que está em [`Entry`]. Ninguém confirmou o que é cada campo da linha crua: quem diz é o `INSERT`
//! que vem depois dela, que tem nomes. Campo que não se descobre assim não vira palpite.

use crate::{log_files, unzip};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, UNIX_EPOCH},
};

pub const FOLDER: &str = r"LOG\webPostoLeituraAutomacao";
const NAME: &str = "webPostoLeituraAutomacao.";
const LIVE: &str = "webPostoLeituraAutomacao.log";
/// Outra versão do programa grava um destes por hora, em pastas de ano, mês e dia.
const HOURLY: &str = "webPostoLeituraAutomacao_";
pub const STOPPED: &str = "Leitura parada.";

const SECOND: i64 = 1_000;
const DAY: i64 = 86_400;
/// O abastecimento que termina antes da meia-noite pode ser gravado depois dela.
const AFTER: i64 = 30 * 60;
/// Num posto funcionando o maior silêncio foi de 30 s. Mais que isto é período sem registro.
const SILENCE: i64 = 5 * 60;
/// O `INSERT` vem logo depois da linha crua.
const NEAR: i64 = 60;
const MAX_LINE: usize = 16 * 1024;
const MAX_ENTRIES: usize = 2_000;
/// Um posto movimentado passa pouco de mil por dia.
const MAX_ARRIVED: usize = 4_000;
const MAX_HOLDERS: usize = 20;
const GENERATED: &str = "gerado pelo sistema";

/// O posto está vendendo, em computador fraco.
pub struct Limits {
    /// De cada arquivo, fechado e aberto.
    pub packed: u64,
    pub open: u64,
    /// De tudo que se abre.
    pub total: u64,
    pub lines: usize,
    pub time: Duration,
    /// Entre um arquivo e outro.
    pub rest: Duration,
    /// Descansa tanto quanto trabalha: no máximo meio núcleo.
    pub gentle: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            packed: 8 << 20,
            open: 40 << 20,
            total: 400 << 20,
            lines: 4_000_000,
            time: Duration::from_secs(75),
            rest: Duration::from_millis(150),
            gentle: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    day: String,
    next: String,
    /// Meia-noite, em segundos desde 1970 no relógio do posto.
    start: i64,
    pump: Option<String>,
}

/// A hora deste computador.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    /// Milissegundos desde 1970, em UTC.
    pub now: i64,
    /// Quanto somar para ter a hora daqui, em segundos.
    pub offset: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Values {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pump: Option<String>,
    /// Daqui para baixo, em milésimos.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub litres: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial: Option<i64>,
    #[serde(rename = "final", skip_serializing_if = "Option::is_none")]
    pub last: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Saved {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control: Option<i64>,
    #[serde(flatten)]
    pub values: Values,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<i64>,
    /// `AAAA-MM-DD`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// `HH:MM:SS`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
    pub generated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// A hora em que foi escrito no registro.
    pub at: String,
    /// Quantas vezes a linha chegou. Zero: não há linha da automação.
    pub times: u32,
    /// O que chegou, quando não foi salvo ou foi salvo diferente.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub came: Option<Values>,
    /// Quantas vezes o webPosto mandou gravar.
    pub saves: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<Saved>,
}

/// Quem tomou abastecimento na automação: preso com outro programa, ele não cai no PDV. Só informa:
/// daqui ninguém toma nem solta.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Holder {
    /// O número do programa na automação.
    pub by: i64,
    pub times: u32,
    /// `HH:MM`.
    pub first: String,
    pub last: String,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Found {
    /// Falso: este computador não lê a automação.
    pub found: bool,
    /// Falso: a linha da automação não veio num formato que se entenda.
    pub known: bool,
    /// Quantos `INSERT` não deu para entender.
    pub unread: usize,
    pub files: usize,
    /// Arquivos que não abriram.
    pub broken: usize,
    pub bytes: u64,
    pub millis: u64,
    /// Parou antes do fim, pelo limite de tempo ou de tamanho.
    pub partial: bool,
    /// Horas sem nada escrito, `HH:MM`. Ali não se sabe o que aconteceu.
    pub gaps: Vec<[String; 2]>,
    /// Só quando o registro diz com todas as letras. Na linha crua há números que podem ser o dono,
    /// mas ninguém confirmou qual.
    pub holders: Vec<Holder>,
    pub entries: Vec<Entry>,
}

impl Ask {
    pub fn new(day: &str, pump: &str) -> Result<Self, String> {
        let days = days_of(day).ok_or("Dia inválido.")?;
        let pump = pump.trim();
        if pump.len() > 3 || !pump.chars().all(|c| c.is_ascii_digit()) {
            return Err("Bico inválido.".to_owned());
        }
        Ok(Self {
            day: day.to_owned(),
            next: date_of(days + 1),
            start: days * DAY,
            pump: (!pump.is_empty()).then(|| bare(pump)),
        })
    }
}

/// "03" e "3" são o mesmo bico.
fn bare(pump: &str) -> String {
    let short = pump.trim().trim_start_matches('0');
    if short.is_empty() { "0" } else { short }.to_owned()
}

/// Dias desde 1970 de `AAAA-MM-DD`.
pub(crate) fn days_of(day: &str) -> Option<i64> {
    let shape = day.len() == 10
        && day.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        });
    if !shape {
        return None;
    }
    let part = |from: usize, to: usize| day[from..to].parse::<i64>().ok();
    let (year, month, date) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    if year < 1970 || !(1..=12).contains(&month) || date < 1 {
        return None;
    }
    // De março a fevereiro, o dia a mais cai no fim.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + date - 1 - 719_468;
    // 31 de fevereiro viraria março.
    (date_of(days) == day).then_some(days)
}

pub(crate) fn date_of(days: i64) -> String {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let m = (5 * doy + 2) / 153;
    let date = doy - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{date:02}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Num {
    /// Milésimos.
    milli: i64,
    places: u8,
}

impl Num {
    fn read(text: &str) -> Option<Self> {
        let text = text.trim();
        let (sign, digits) = match text.strip_prefix('-') {
            Some(rest) => (-1, rest),
            None => (1, text),
        };
        let (whole, part) = digits.rsplit_once([',', '.']).unwrap_or((digits, ""));
        let numeric = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        if whole.is_empty() || whole.len() > 12 || !numeric(whole) || !numeric(part) {
            return None;
        }
        let mut milli = whole.parse::<i64>().ok()? * 1_000;
        for (i, digit) in part.bytes().take(3).enumerate() {
            milli += i64::from(digit - b'0') * [100, 10, 1][i];
        }
        Some(Self {
            milli: milli * sign,
            places: part.len().min(3) as u8,
        })
    }

    /// A linha pode ter menos casas que o banco. Número inteiro só é igual a ele mesmo.
    fn same(self, other: Num) -> bool {
        let slack = match self.places.min(other.places) {
            0 => 1,
            1 => 100,
            2 => 10,
            _ => 2,
        };
        (self.milli - other.milli).abs() < slack
    }
}

/// `2026-12-30 10:11:12` no começo da linha, e o resto dela.
fn stamped(line: &[u8]) -> Option<(&str, &[u8])> {
    let head = line.get(..19)?;
    let shape = head.iter().enumerate().all(|(i, b)| match i {
        4 | 7 => *b == b'-',
        10 => matches!(b, b' ' | b'T'),
        13 | 16 => *b == b':',
        _ => b.is_ascii_digit(),
    });
    let text = std::str::from_utf8(head).ok().filter(|_| shape)?;
    let rest = &line[19..];
    let skip = rest
        .iter()
        .position(|b| !matches!(b, b'.' | b',') && !b.is_ascii_digit())
        .unwrap_or(rest.len());
    Some((text, &rest[skip..]))
}

fn seconds(stamp: &str) -> Option<i64> {
    let part = |from: usize| stamp.get(from..from + 2)?.parse::<i64>().ok();
    Some(part(11)? * 3600 + part(14)? * 60 + part(17)?)
}

struct Arrived {
    at: String,
    /// A hora de cada vez que chegou, em segundos do dia.
    seconds: Vec<i64>,
    /// Não sai deste computador: um dos campos é o cartão.
    fields: Vec<String>,
    body: String,
    saves: Vec<usize>,
}

struct Insert {
    at: String,
    seconds: i64,
    saved: Saved,
    litres: Option<Num>,
    total: Option<Num>,
    /// Não sai deste computador: o texto cru tem o cartão.
    raw: String,
    linked: bool,
}

/// A linha da automação, pelo feitio: muitos campos curtos entre `;`, um deles data e hora.
fn arrival(rest: &[u8]) -> Option<(Vec<String>, String)> {
    if rest.len() > 600 || rest.iter().filter(|b| **b == b';').count() < 15 {
        return None;
    }
    let text = std::str::from_utf8(rest).ok()?.trim();
    let mut fields: Vec<_> = text.split(';').map(|f| f.trim().to_owned()).collect();
    // Pode haver uma palavra antes do primeiro número.
    let first = fields[0]
        .rsplit(char::is_whitespace)
        .next()
        .unwrap_or("")
        .to_owned();
    Num::read(&first)?;
    fields[0] = first;
    let plain = fields.iter().all(|f| {
        f.len() <= 40
            && f.chars()
                .all(|c| c.is_ascii_alphanumeric() || " ,.:/-".contains(c))
    });
    let dated = |f: &String| {
        f.len() == 19
            && f.bytes().enumerate().all(|(i, b)| match i {
                2 | 5 => b == b'/',
                10 => b == b' ',
                13 | 16 => b == b':',
                _ => b.is_ascii_digit(),
            })
    };
    (plain && fields.iter().any(dated)).then(|| (fields, squeeze(text)))
}

/// `Tomado por: 53`, `LockedBy=53`. Negativo e zero querem dizer ninguém.
fn holder(rest: &[u8]) -> Option<i64> {
    const LABELS: [&[u8]; 4] = [
        b"lockedby",
        b"locked by",
        b"tomado por",
        b"tomado pelo cliente",
    ];
    let at = LABELS.iter().find_map(|label| {
        rest.windows(label.len())
            .position(|w| w.eq_ignore_ascii_case(label))
            .map(|at| at + label.len())
    })?;
    let tail = std::str::from_utf8(rest.get(at..rest.len().min(at + 12))?).ok()?;
    let number = tail.trim_start_matches([' ', ':', '=', '[', '"']);
    let digits: String = number.chars().take_while(char::is_ascii_digit).collect();
    // Número comprido não é de programa: pode ser cartão.
    (digits.len() <= 5)
        .then(|| digits.parse().ok())
        .flatten()
        .filter(|by| *by > 0)
}

fn squeeze(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn find(text: &str, what: &str) -> Option<usize> {
    let (text, what) = (text.as_bytes(), what.as_bytes());
    text.windows(what.len())
        .position(|w| w.eq_ignore_ascii_case(what))
}

/// O que vem entre parênteses, e se eles se fecham. Vírgula dentro de aspas ou de função não separa.
fn listed(text: &str) -> Option<(Vec<String>, &str, bool)> {
    let text = text.trim_start().strip_prefix('(')?;
    let mut items = vec![String::new()];
    let (mut quoted, mut depth) = (false, 0);
    for (at, c) in text.char_indices() {
        match c {
            '\'' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted && depth == 0 => return Some((items, &text[at + 1..], true)),
            ')' if !quoted => depth -= 1,
            ',' if !quoted && depth == 0 => {
                items.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(last) = items.last_mut() {
            last.push(c);
        }
    }
    // Linha cortada: o último pode estar pela metade.
    items.pop();
    Some((items, "", false))
}

/// `'abc'`, `'abc'::text` e `to_date('abc', 'x')` valem abc.
fn literal(value: &str) -> Option<String> {
    let value = value.trim();
    let Some(open) = value.find('\'') else {
        let plain = value.split("::").next().unwrap_or("").trim();
        return (!plain.is_empty() && !plain.eq_ignore_ascii_case("null")).then(|| plain.into());
    };
    let mut text = String::new();
    let mut rest = value[open + 1..].chars().peekable();
    while let Some(c) = rest.next() {
        if c == '\'' && rest.next_if_eq(&'\'').is_none() {
            break;
        }
        text.push(c);
    }
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn date(text: &str) -> Option<String> {
    let head = text.get(..10)?;
    let found = match head.as_bytes()[2] {
        b'/' => format!("{}-{}-{}", head.get(6..)?, head.get(3..5)?, head.get(..2)?),
        _ => head.to_owned(),
    };
    days_of(&found).map(|_| found)
}

fn time(text: &str) -> Option<String> {
    let at = text.find(':')?.checked_sub(2)?;
    let found = text.get(at..at + 5)?;
    let tail = text
        .get(at + 5..at + 8)
        .filter(|t| t.starts_with(':'))
        .unwrap_or(":00");
    let found = format!("{found}{tail}");
    let shape = found
        .bytes()
        .enumerate()
        .all(|(i, b)| (b == b':') == matches!(i, 2 | 5) && (b == b':' || b.is_ascii_digit()));
    shape.then_some(found)
}

enum Sql {
    /// De outra tabela: pode ter CPF, e nem se olha.
    Other,
    Unread,
    Fueling(Box<Insert>),
}

fn insert(sql: &str, at: &str, seconds: i64) -> Sql {
    const TABLE: &str = "insert into abastecimentos";
    let Some(rest) = find(sql, TABLE).map(|from| &sql[from + TABLE.len()..]) else {
        return Sql::Other;
    };
    if !rest.starts_with(|c: char| c.is_whitespace() || c == '(') {
        return Sql::Other;
    }
    let values = listed(rest).and_then(|(columns, after, closed)| {
        let from = find(after, "values").filter(|_| closed)?;
        let (values, _, closed) = listed(&after[from + 6..])?;
        let fits = match closed {
            true => values.len() == columns.len(),
            false => values.len() < columns.len(),
        };
        fits.then(|| {
            let names = columns.iter().map(|c| c.trim().to_ascii_lowercase());
            names.zip(values).collect::<HashMap<_, _>>()
        })
    });
    let Some(values) = values else {
        return Sql::Unread;
    };
    let get = |name: &str| values.get(name).and_then(|v| literal(v));
    let number = |name: &str| get(name).and_then(|v| Num::read(&v));
    let milli = |name: &str| number(name).map(|n| n.milli);
    let raw = get("string_full").unwrap_or_default();
    let saved = Saved {
        control: number("controle")
            .filter(|n| n.places == 0 && n.milli > 0)
            .map(|n| n.milli / 1_000),
        values: Values {
            pump: get("bomba").filter(|p| p.len() <= 4).map(|p| bare(&p)),
            litres: milli("litros"),
            total: milli("total"),
            initial: milli("ei"),
            last: milli("encerrante").or_else(|| milli("encerrante_automacao")),
        },
        price: milli("pu"),
        date: get("data").and_then(|d| date(&d)),
        time: get("hora").and_then(|h| time(&h)),
        generated: find(&raw, GENERATED).is_some(),
    };
    if saved.values.pump.is_none() || saved.values.last.is_none() {
        return Sql::Unread;
    }
    Sql::Fueling(Box::new(Insert {
        at: at.to_owned(),
        seconds,
        saved,
        litres: number("litros"),
        total: number("total"),
        raw: squeeze(&raw),
        linked: false,
    }))
}

/// O que um arquivo acrescentou. Só entra se ele for lido até o fim sem defeito.
#[derive(Default)]
struct Page {
    arrived: Vec<(String, i64, Vec<String>, String)>,
    inserts: Vec<Insert>,
    unread: usize,
    /// Quem tomou, e em que segundo do dia.
    holders: Vec<(i64, i64)>,
    /// Em segundos do dia.
    last: i64,
    gaps: Vec<[i64; 2]>,
}

struct Reader<'a> {
    ask: &'a Ask,
    limits: &'a Limits,
    stop: &'a AtomicBool,
    started: Instant,
    worked: Instant,
    bytes: u64,
    lines: usize,
}

enum End {
    Done,
    /// O zip, ou o arquivo, tem defeito.
    Broken,
    /// Um dos limites.
    Full,
    Stopped,
}

impl Reader<'_> {
    /// Chame a cada pedaço: confere os limites e dá a vez ao resto do computador.
    fn breathe(&mut self) -> Option<End> {
        if self.stop.load(Ordering::Relaxed) {
            return Some(End::Stopped);
        }
        if self.started.elapsed() > self.limits.time
            || self.bytes > self.limits.total
            || self.lines > self.limits.lines
        {
            return Some(End::Full);
        }
        if self.limits.gentle {
            std::thread::sleep(self.worked.elapsed());
        }
        self.worked = Instant::now();
        None
    }

    fn page(&mut self, data: impl Read, page: &mut Page) -> End {
        const PIECE: u64 = 256 * 1024;
        let mut data = BufReader::with_capacity(64 * 1024, data);
        let mut line = Vec::with_capacity(4 * 1024);
        let mut pending: Option<(String, i64, String)> = None;
        let mut next_breath = self.bytes + PIECE;
        loop {
            line.clear();
            let got = (&mut data)
                .take(MAX_LINE as u64)
                .read_until(b'\n', &mut line);
            let Ok(got) = got else {
                return End::Broken;
            };
            self.bytes += got as u64;
            self.lines += 1;
            if self.bytes >= next_breath {
                next_breath = self.bytes + PIECE;
                if let Some(end) = self.breathe() {
                    return end;
                }
            }
            let stamp = stamped(&line);
            if got == 0 || stamp.is_some() {
                if let Some((at, seconds, sql)) = pending.take() {
                    match insert(&sql, &at, seconds) {
                        Sql::Fueling(one) => page.inserts.push(*one),
                        Sql::Unread => page.unread += 1,
                        Sql::Other => {}
                    }
                }
            }
            if got == 0 {
                return End::Done;
            }
            let Some((at, rest)) = stamp else {
                // Comando de mais de uma linha.
                if let Some((_, _, sql)) = pending.as_mut().filter(|p| p.2.len() < MAX_LINE) {
                    sql.push_str(&String::from_utf8_lossy(&line));
                }
                continue;
            };
            let Some(seconds) = seconds(at) else { continue };
            let seconds = if at.starts_with(&self.ask.day) {
                if seconds - page.last > SILENCE {
                    page.gaps.push([page.last, seconds]);
                }
                page.last = page.last.max(seconds);
                seconds
            } else if at.starts_with(&self.ask.next) && seconds < AFTER {
                seconds + DAY
            } else {
                continue;
            };
            let head = &rest[..rest.len().min(200)];
            if head.windows(6).any(|w| w.eq_ignore_ascii_case(b"INSERT")) {
                let sql = String::from_utf8_lossy(rest).into_owned();
                pending = Some((at.to_owned(), seconds, sql));
            } else if let Some((fields, body)) = arrival(rest) {
                page.arrived.push((at.to_owned(), seconds, fields, body));
            } else if let Some(by) = holder(head).filter(|_| seconds < DAY) {
                page.holders.push((by, seconds));
            }
        }
    }
}

struct File {
    path: PathBuf,
    /// Segundos desde 1970, na hora do posto.
    changed: i64,
    size: u64,
}

/// Os fechados, do mais antigo para o mais novo. Só o nome exato do webPosto.
fn files(folder: &Path, offset: i64) -> Vec<File> {
    named(folder, NAME, ".log.zip", offset)
}

/// Os de um dia, hora por hora. Quem diz o dia é a pasta: o nome não tem zero à esquerda.
fn hours(folder: &Path, day: &str, offset: i64) -> Vec<File> {
    let folder = day.split('-').fold(folder.to_owned(), |f, p| f.join(p));
    let mut found = named(&folder, HOURLY, ".txt", offset);
    for file in &mut found {
        // A lista da pasta atrasa enquanto o webPosto mantém o arquivo aberto.
        if let Some(changed) = changed(&file.path, offset) {
            file.changed = changed;
        }
    }
    // Empatou, vale a hora: dentro da mesma pasta, só ela muda no nome.
    found.sort_by(|a, b| {
        let key = |f: &File| (f.changed, f.path.as_os_str().len());
        key(a).cmp(&key(b)).then_with(|| a.path.cmp(&b.path))
    });
    found
}

/// Segundos desde 1970, na hora do posto.
fn changed(path: &Path, offset: i64) -> Option<i64> {
    let since = log_files::modified(path)?.duration_since(UNIX_EPOCH).ok()?;
    Some(since.as_secs() as i64 + offset)
}

fn named(folder: &Path, start: &str, end: &str, offset: i64) -> Vec<File> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return vec![];
    };
    let mut found: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let number = name.strip_prefix(start)?.strip_suffix(end)?;
            if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            // Sem seguir atalho.
            let data = entry.metadata().ok().filter(|d| d.is_file())?;
            let since = data.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            Some(File {
                path: entry.path(),
                changed: since.as_secs() as i64 + offset,
                size: data.len(),
            })
        })
        .collect();
    found.sort_by_key(|f| f.changed);
    found
}

/// Cada arquivo vai do fim do anterior até a hora em que foi fechado.
fn of_day(all: &[File], ask: &Ask) -> Vec<(i64, u64)> {
    let end = ask.start + DAY + AFTER;
    let mut before = None;
    let mut chosen = vec![];
    for file in all {
        // Do mais antigo não se sabe o começo.
        let from = before.replace(file.changed).unwrap_or(file.changed - DAY);
        if file.changed >= ask.start && from <= end {
            chosen.push((file.changed, file.size));
        }
    }
    chosen
}

/// Abre, traz para a memória e larga: o webPosto precisa renomear estes arquivos.
fn load(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let mut data = vec![];
    let file = std::fs::File::open(path).ok()?;
    file.take(limit + 1).read_to_end(&mut data).ok()?;
    (data.len() as u64 <= limit).then_some(data)
}

enum Source {
    /// Quando fechou, e o tamanho.
    Zip(i64, u64),
    Hour(PathBuf),
    Live,
}

pub fn read(
    folder: &Path,
    ask: &Ask,
    clock: Clock,
    limits: &Limits,
    stop: &AtomicBool,
) -> Result<Found, String> {
    let now = clock.now / SECOND + clock.offset;
    if ask.start > now {
        return Err("Este dia ainda não chegou.".to_owned());
    }
    let started = Instant::now();
    let all = files(folder, clock.offset);
    let live = folder.join(LIVE);
    let mut hourly = hours(folder, &ask.day, clock.offset);
    // Do dia seguinte interessa só a primeira hora.
    hourly.extend(hours(folder, &ask.next, clock.offset).into_iter().next());
    let by_hour = !hourly.is_empty() || log_files::newest(folder).is_some();
    if all.is_empty() && !live.is_file() && !by_hour {
        return Ok(Found::default());
    }
    let chosen = of_day(&all, ask);
    let newest = all.last().map_or(0, |f| f.changed);
    let mut found = Found {
        found: true,
        ..Found::default()
    };
    let mut reader = Reader {
        ask,
        limits,
        stop,
        started,
        worked: started,
        bytes: 0,
        lines: 0,
    };
    // Antes dos outros: se ele fechar no meio da leitura, o que tinha já está aqui.
    let live_changed = changed(&live, clock.offset);
    // Onde se grava por hora, este pode ser sobra de outra versão, ou nem existir.
    let wants_live = newest <= ask.start + DAY + AFTER
        && (!by_hour || live_changed.is_some_and(|at| at >= ask.start));
    let mut live = wants_live.then(|| load(&live, limits.open)).flatten();
    if wants_live && live.is_none() {
        found.broken += 1;
    }
    let mut day = Page::default();
    let mut full = false;
    let mut all = Some(all);
    let live_at = live_changed.filter(|_| !hourly.is_empty());
    let mut sources: Vec<_> = chosen
        .into_iter()
        .map(|(changed, size)| (changed, Source::Zip(changed, size)))
        .chain(
            hourly
                .into_iter()
                .map(|f| (f.changed, Source::Hour(f.path))),
        )
        .chain([(live_at.unwrap_or(i64::MAX), Source::Live)])
        .collect();
    // No dia em que o programa foi atualizado há dos dois jeitos.
    sources.sort_by_key(|(changed, _)| *changed);
    for (_, source) in sources {
        let packed;
        let end;
        let mut page = Page {
            last: day.last,
            ..Page::default()
        };
        if let Source::Zip(changed, size) = source {
            // Um arquivo novo muda o número de todos: quem diz qual é qual são a data e o tamanho.
            let list = all.take().unwrap_or_else(|| files(folder, clock.offset));
            let file = list
                .iter()
                .find(|f| f.changed == changed && f.size == size)
                .and_then(|f| load(&f.path, limits.packed));
            packed = file.unwrap_or_default();
            end = match unzip::first(&packed, limits.open) {
                Ok(mut data) => {
                    let mut head = vec![];
                    let same = (&mut data).take(256).read_to_end(&mut head).is_ok()
                        && head.len() > 19
                        && live.as_ref().map_or(false, |l| l.starts_with(&head));
                    if same {
                        // Fechou entre uma olhada e outra, e é o mesmo texto.
                        live = None;
                    }
                    reader.page(head.as_slice().chain(data), &mut page)
                }
                Err(_) => End::Broken,
            };
        } else if let Source::Hour(path) = source {
            end = match load(&path, limits.open) {
                Some(data) => reader.page(data.as_slice(), &mut page),
                None => End::Broken,
            };
        } else if let Some(data) = live.take() {
            end = reader.page(data.as_slice(), &mut page);
        } else {
            continue;
        }
        match end {
            End::Stopped => return Err(STOPPED.to_owned()),
            End::Broken => {
                found.broken += 1;
                continue;
            }
            End::Full => full = true,
            End::Done => {}
        }
        found.files += 1;
        day.arrived.append(&mut page.arrived);
        day.inserts.append(&mut page.inserts);
        day.gaps.append(&mut page.gaps);
        day.holders.append(&mut page.holders);
        day.unread += page.unread;
        day.last = page.last;
        if full {
            break;
        }
        std::thread::sleep(limits.rest);
        reader.worked = Instant::now();
        if stop.load(Ordering::Relaxed) {
            return Err(STOPPED.to_owned());
        }
    }
    let close = (now - ask.start).min(DAY);
    if close - day.last > SILENCE {
        day.gaps.push([day.last, close]);
    }
    let clock = |s: i64| format!("{:02}:{:02}", s / 3600, s % 3600 / 60);
    found.gaps = day.gaps.iter().map(|gap| gap.map(clock)).collect();
    for (by, seconds) in day.holders {
        if let Some(same) = found.holders.iter_mut().find(|h| h.by == by) {
            same.times += 1;
            same.last = clock(seconds);
        } else if found.holders.len() < MAX_HOLDERS {
            found.holders.push(Holder {
                by,
                times: 1,
                first: clock(seconds),
                last: clock(seconds),
            });
        }
    }
    found.unread = day.unread;
    let cut = day.arrived.len().max(day.inserts.len()) > MAX_ARRIVED;
    day.arrived.truncate(MAX_ARRIVED);
    day.inserts.truncate(MAX_ARRIVED);
    (found.entries, found.known) = entries(ask, day.arrived, day.inserts);
    let cut = cut || found.entries.len() > MAX_ENTRIES;
    found.entries.truncate(MAX_ENTRIES);
    found.partial = full || cut;
    found.bytes = reader.bytes;
    found.millis = started.elapsed().as_millis() as u64;
    Ok(found)
}

/// Junta cada linha que chegou com o `INSERT` dela.
fn entries(
    ask: &Ask,
    lines: Vec<(String, i64, Vec<String>, String)>,
    mut inserts: Vec<Insert>,
) -> (Vec<Entry>, bool) {
    let mut arrived: Vec<Arrived> = vec![];
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (at, seconds, fields, body) in lines {
        if let Some(same) = seen.get(&body) {
            arrived[*same].seconds.push(seconds);
            continue;
        }
        seen.insert(body.clone(), arrived.len());
        arrived.push(Arrived {
            at,
            seconds: vec![seconds],
            fields,
            body,
            saves: vec![],
        });
    }
    for (index, insert) in inserts.iter_mut().enumerate() {
        if insert.saved.generated {
            continue;
        }
        // Primeiro pelo próprio texto, que o webPosto guarda junto.
        let by_text = (insert.raw.len() >= 20)
            .then(|| {
                seen.get(&insert.raw).copied().or_else(|| {
                    arrived.iter().position(|a| {
                        a.body.contains(&insert.raw) || insert.raw.contains(a.body.as_str())
                    })
                })
            })
            .flatten();
        let has = |a: &Arrived, wanted: Option<Num>| {
            wanted.map_or(false, |wanted| {
                a.fields
                    .iter()
                    .filter_map(|f| Num::read(f))
                    .any(|n| n.places > 0 && n.same(wanted))
            })
        };
        let found = by_text.or_else(|| {
            arrived.iter().rposition(|a| {
                let near = |s: &i64| (0..=NEAR).contains(&(insert.seconds - s));
                a.seconds.iter().any(near)
                    && a.saves.len() < a.seconds.len()
                    && has(a, insert.litres)
                    && has(a, insert.total)
            })
        });
        if let Some(found) = found {
            arrived[found].saves.push(index);
            insert.linked = true;
        }
    }
    let common = inserts.iter().filter(|i| !i.saved.generated).count();
    let linked = inserts.iter().filter(|i| i.linked).count();
    // Poucas linhas acharam o seu INSERT: o formato não é o que parece, e nada se afirma dele.
    let known = linked > 0 && linked * 2 >= common;
    if !known {
        arrived.clear();
    }
    let fields = Fields::learn(&arrived, &inserts);
    let mut all: Vec<Entry> = vec![];
    for a in &arrived {
        let came = fields.read(a);
        let saved = a.saves.first().map(|i| inserts[*i].saved.clone());
        all.push(Entry {
            at: a.at.clone(),
            times: a.seconds.len() as u32,
            came: match &saved {
                Some(saved) => differs(&came, &saved.values).then_some(came),
                None => Some(came),
            },
            saves: a.saves.len() as u32,
            saved,
        });
    }
    let mut alone: HashMap<_, usize> = HashMap::new();
    for insert in inserts.iter().filter(|i| !known || !i.linked) {
        let v = &insert.saved.values;
        let key = (insert.saved.control, v.pump.clone(), v.last);
        if let Some(same) = alone.get(&key).copied() {
            all[same].saves += 1;
            continue;
        }
        alone.insert(key, all.len());
        all.push(Entry {
            at: insert.at.clone(),
            times: 0,
            came: None,
            saves: 1,
            saved: Some(insert.saved.clone()),
        });
    }
    all.retain(|entry| {
        let day = entry.saved.as_ref().and_then(|s| s.date.as_ref());
        let here = entry.at.starts_with(&ask.day) || day == Some(&ask.day);
        let pumps = [
            entry.saved.as_ref().and_then(|s| s.values.pump.as_ref()),
            entry.came.as_ref().and_then(|c| c.pump.as_ref()),
        ];
        // Chegou, não foi salvo e não se sabe o bico: aparece em qualquer um.
        let mine = ask.pump.is_none()
            || pumps.contains(&ask.pump.as_ref())
            || pumps.iter().all(Option::is_none);
        here && mine
    });
    all.sort_by(|a, b| a.at.cmp(&b.at));
    (all, known)
}

fn differs(came: &Values, saved: &Values) -> bool {
    // A linha pode ter uma casa só no encerrante.
    let other = |a: Option<i64>, b: Option<i64>, slack: i64| {
        a.zip(b).map_or(false, |(a, b)| (a - b).abs() >= slack)
    };
    came.pump
        .as_ref()
        .zip(saved.pump.as_ref())
        .map_or(false, |(a, b)| a != b)
        || other(came.litres, saved.litres, 10)
        || other(came.total, saved.total, 10)
        || other(came.initial, saved.initial, 100)
        || other(came.last, saved.last, 100)
}

/// Em que lugar da linha crua está cada coisa, descoberto comparando com o que foi salvo.
#[derive(Default)]
struct Fields {
    litres: Option<usize>,
    total: Option<usize>,
    initial: Option<usize>,
    last: Option<usize>,
    /// Um ou dois campos que, juntos, dizem o bico, e que bico é cada combinação.
    pump: Option<([usize; 2], BTreeMap<String, String>)>,
}

impl Fields {
    fn learn(arrived: &[Arrived], inserts: &[Insert]) -> Self {
        let pairs: Vec<(&Arrived, &Saved)> = arrived
            .iter()
            .filter_map(|a| Some((a, &inserts[*a.saves.first()?].saved)))
            .collect();
        let width = pairs.iter().map(|(a, _)| a.fields.len()).min().unwrap_or(0);
        // Três iguais podem ser acaso: pede quase todos, e valores variados.
        let place = |of: fn(&Values) -> Option<i64>| {
            (0..width)
                .filter_map(|i| {
                    let hits: Vec<i64> = pairs
                        .iter()
                        .filter_map(|(a, s)| {
                            let wanted = of(&s.values)?;
                            let field = Num::read(&a.fields[i]).filter(|n| n.places > 0)?;
                            let wanted = Num {
                                milli: wanted,
                                places: 3,
                            };
                            field.same(wanted).then_some(wanted.milli)
                        })
                        .collect();
                    let varied = hits.iter().collect::<BTreeSet<_>>().len() >= 3;
                    (varied && hits.len() * 10 >= pairs.len() * 9).then_some((hits.len(), i))
                })
                .max_by_key(|(hits, i)| (*hits, usize::MAX - i))
                .map(|(_, i)| i)
        };
        Self {
            litres: place(|v| v.litres),
            total: place(|v| v.total),
            initial: place(|v| v.initial),
            last: place(|v| v.last),
            pump: pump_place(&pairs, width),
        }
    }

    fn read(&self, line: &Arrived) -> Values {
        let milli = |place: Option<usize>| {
            place
                .and_then(|i| line.fields.get(i))
                .and_then(|f| Num::read(f))
                .map(|n| n.milli)
        };
        Values {
            pump: self
                .pump
                .as_ref()
                .and_then(|(at, names)| names.get(&key(line, *at)).cloned()),
            litres: milli(self.litres),
            total: milli(self.total),
            initial: milli(self.initial),
            last: milli(self.last),
        }
    }
}

fn key(line: &Arrived, [a, b]: [usize; 2]) -> String {
    let field = |i: usize| line.fields.get(i).map_or("", String::as_str);
    format!("{} {}", field(a), field(b))
}

/// O bico na automação pode ter outro número, ou ser "bomba e mangueira". Vale o campo, ou o par, em
/// que cada valor é sempre o mesmo bico, e cada bico sempre o mesmo valor.
fn pump_place(
    pairs: &[(&Arrived, &Saved)],
    width: usize,
) -> Option<([usize; 2], BTreeMap<String, String>)> {
    let short: Vec<usize> = (0..width)
        .filter(|i| {
            pairs.iter().all(|(a, _)| {
                let f = &a.fields[*i];
                (1..=3).contains(&f.len()) && f.bytes().all(|b| b.is_ascii_digit())
            })
        })
        .collect();
    let alone = short.iter().map(|i| [*i, *i]);
    let joined = short
        .iter()
        .enumerate()
        .flat_map(|(n, a)| short[n + 1..].iter().map(move |b| [*a, *b]));
    alone.chain(joined).find_map(|at| {
        let mut names: BTreeMap<String, String> = BTreeMap::new();
        for (line, saved) in pairs {
            let pump = saved.values.pump.clone()?;
            if *names.entry(key(line, at)).or_insert_with(|| pump.clone()) != pump {
                return None;
            }
        }
        let pumps: BTreeSet<_> = names.values().collect();
        // Cada bico precisa ter aparecido mais de uma vez, em média: senão qualquer contador serve.
        (pumps.len() >= 2 && pumps.len() == names.len() && pairs.len() >= names.len() * 2)
            .then(|| (at, names.clone()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unzip::tests::pack;
    use std::time::SystemTime;

    const COLUMNS: &str = "controle,total,qtdecbc,pu,tempo,bomba,codpro,data,hora,string_full,\
        regcbc,encerrante,idfrentista,idcliente,ei,litros,codcb";
    const CARD: &str = "3AFE57A0";

    /// Litros e encerrante em milésimos. `bico`: o de lá; na automação é bomba e mangueira.
    #[derive(Clone)]
    struct Fuel {
        at: &'static str,
        control: i64,
        bico: i64,
        litres: i64,
        initial: i64,
    }
    fn fuel(at: &'static str, control: i64, bico: i64, litres: i64, initial: i64) -> Fuel {
        Fuel {
            at,
            control,
            bico,
            litres,
            initial,
        }
    }
    fn places(milli: i64, places: usize, sep: char) -> String {
        let text = format!("{}{sep}{:03}", milli / 1_000, milli % 1_000);
        text[..text.len() - 3 + places].to_owned()
    }
    impl Fuel {
        fn total(&self) -> i64 {
            self.litres * 5
        }
        /// No formato visto num posto com EZTech, com números inventados.
        fn raw(&self) -> String {
            let last = self.initial + self.litres;
            format!(
                "{:06};{};{};1;5,00;3;{};42;7;30/12/2026 {};1;2;{};1;{};{};4;{};-1;42;-1;{CARD};12;1234567890123456;",
                self.control + 500, (self.bico + 1) / 2, 2 - self.bico % 2,
                places(self.litres, 2, ','), self.at, places(self.total(), 2, ','),
                places(self.litres, 2, ','), places(last, 1, ','), places(self.initial, 2, ','),
            )
        }
        fn insert(&self, string_full: &str) -> String {
            format!(
                "SQL-INSERT: INSERT INTO abastecimentos ( {COLUMNS}) VALUES ({},{},1,5.000,'00:01:00','{:02}',1,\
                 '2026-12-30','{}','{string_full}',1,{},'12','98765432100',{},{},'04')",
                self.control, places(self.total(), 2, '.'), self.bico, self.at,
                places(self.initial + self.litres, 3, '.'), places(self.initial, 3, '.'),
                places(self.litres, 3, '.'),
            )
        }
        fn both(&self) -> String {
            let raw = self.raw();
            format!(
                "2026-12-30 {at}.100 {raw}\r\n2026-12-30 {at}.230 {}\r\n",
                self.insert(&raw),
                at = self.at
            )
        }
    }
    fn busy() -> Vec<Fuel> {
        vec![
            fuel("10:00:05", 1, 3, 10_500, 1_000_000),
            fuel("10:01:05", 2, 4, 20_250, 2_000_000),
            fuel("10:02:05", 3, 3, 7_130, 1_010_500),
            fuel("10:03:05", 4, 4, 33_400, 2_020_250),
            fuel("10:04:05", 5, 5, 12_345, 3_000_000),
            fuel("10:05:05", 6, 5, 41_210, 3_012_345),
        ]
    }

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("ao-lado-auto-{}-{name}", std::process::id()));
            std::fs::remove_dir_all(&path).ok();
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        /// `closed`: a hora do posto em que foi fechado.
        fn put(&self, name: &str, data: &[u8], day: &str, hour: i64) {
            let path = self.0.join(name);
            std::fs::write(&path, data).unwrap();
            let at = days_of(day).unwrap() * DAY + hour * 3600 - OFFSET;
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(UNIX_EPOCH + Duration::from_secs(at as u64))
                .unwrap();
        }
        fn zip(&self, number: usize, text: &str, day: &str, hour: i64) {
            let data = pack(text.as_bytes(), text.len() as u32);
            self.put(&format!("{NAME}{number}.log.zip"), &data, day, hour);
        }
        fn read(&self, pump: &str) -> Found {
            self.try_read(pump, &quick(), &AtomicBool::new(false))
                .unwrap()
        }
        fn try_read(
            &self,
            pump: &str,
            limits: &Limits,
            stop: &AtomicBool,
        ) -> Result<Found, String> {
            read(
                &self.0,
                &Ask::new("2026-12-30", pump).unwrap(),
                clock(),
                limits,
                stop,
            )
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }
    const OFFSET: i64 = -3 * 3600;
    fn clock() -> Clock {
        // Meio-dia de 31/12.
        Clock {
            now: (days_of("2026-12-31").unwrap() * DAY + 12 * 3600 - OFFSET) * SECOND,
            offset: OFFSET,
        }
    }
    fn quick() -> Limits {
        Limits {
            rest: Duration::ZERO,
            gentle: false,
            ..Limits::default()
        }
    }
    /// O dia inteiro com uma linha por minuto, e os abastecimentos no lugar.
    fn day(extra: &str) -> String {
        let mut lines: Vec<String> = (0..1440)
            .map(|m| format!("2026-12-30 {:02}:{:02}:00.000 Lendo status", m / 60, m % 60))
            .collect();
        lines.extend(extra.lines().map(str::to_owned));
        lines.sort_by(|a, b| a[..19].cmp(&b[..19]));
        lines.join("\r\n") + "\r\n"
    }
    fn all(list: &[Fuel]) -> String {
        list.iter().map(Fuel::both).collect()
    }

    #[test]
    fn datas_vao_e_voltam() {
        for day in ["1970-01-01", "2024-02-29", "2026-12-31", "2027-01-01"] {
            assert_eq!(date_of(days_of(day).unwrap()), day);
        }
        assert_eq!(days_of("2027-01-01"), Some(20_819));
        for wrong in ["2026-02-30", "2026-13-01", "30/12/2026", "", "2026-1-011"] {
            assert!(Ask::new(wrong, "").is_err(), "{wrong}");
        }
        for wrong in ["../x", "3;4", "1234", "a"] {
            assert!(Ask::new("2026-12-30", wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn junta_o_que_chegou_com_o_que_foi_salvo() {
        let folder = Folder::new("junta");
        let mut list = busy();
        let lost = fuel("11:00:05", 9, 4, 5_070, 2_053_650);
        let lost = format!("2026-12-30 11:00:05.100 {}\n", lost.raw());
        // Salvo com outro valor, e a linha que chegou duas vezes.
        let changed = list.pop().unwrap();
        let twice = list[0].both() + &format!("2026-12-30 10:00:09.000 {}\n", list[0].raw());
        let wrong = Fuel {
            litres: 40_000,
            ..changed.clone()
        };
        let more: Vec<_> = (0..12)
            .map(|i| {
                fuel(
                    "12:00:05",
                    20 + i,
                    3 + i % 3,
                    1_110 * (i + 1),
                    5_000_000 + i * 50_000,
                )
            })
            .collect();
        let odd = format!(
            "2026-12-30 10:05:05.100 {}\n2026-12-30 10:05:05.200 {}\n",
            changed.raw(),
            wrong.insert(&changed.raw())
        );
        folder.zip(
            1,
            &day(&(twice + &all(&list[1..]) + &odd + &lost + &all(&more))),
            "2026-12-31",
            1,
        );
        let found = folder.read("");
        assert!(
            found.known && found.gaps.is_empty() && !found.partial,
            "{found:?}"
        );
        assert_eq!(found.entries.len(), 19);
        let first = &found.entries[0];
        assert_eq!((first.times, first.saves, &first.came), (2, 1, &None));
        let saved = first.saved.as_ref().unwrap();
        assert_eq!((saved.control, saved.price), (Some(1), Some(5_000)));
        assert_eq!(saved.date.as_deref(), Some("2026-12-30"));
        assert_eq!(saved.time.as_deref(), Some("10:00:05"));
        let odd = &found.entries[5];
        assert_eq!(odd.came.as_ref().unwrap().litres, Some(41_210));
        assert_eq!(odd.saved.as_ref().unwrap().values.litres, Some(40_000));
        let lost = &found.entries[6];
        assert_eq!((lost.at.as_str(), lost.saves), ("2026-12-30 11:00:05", 0));
        // O bico saiu de bomba 2, mangueira 2, sem ninguém dizer que é assim.
        assert_eq!(
            lost.came,
            Some(Values {
                pump: Some("4".into()),
                litres: Some(5_070),
                total: Some(25_350),
                initial: Some(2_053_650),
                last: Some(2_058_700),
            })
        );
        let only = folder.read("04");
        assert!(only.entries.len() == 7 && only.entries.iter().any(|e| e.saved.is_none()));
    }

    #[test]
    fn nada_de_cartao_cpf_ou_outra_linha_sai_daqui() {
        let folder = Folder::new("segredo");
        let private = "2026-12-30 09:00:00.000 SQL-INSERT: INSERT INTO pedido (codi,cpf) VALUES (1,'11122233344')\n\
            2026-12-30 09:00:01.000 SQL-INSERT: INSERT INTO abastecimentos_x (bomba) VALUES ('SEGREDO')\n\
            2026-12-30 09:00:02.000 Cliente MARIA SEGREDO\n";
        let lost = format!(
            "2026-12-30 11:00:05.100 {}\n",
            fuel("11:00:05", 9, 4, 5_070, 1).raw()
        );
        folder.zip(1, &day(&(all(&busy()) + private + &lost)), "2026-12-31", 1);
        let found = folder.read("");
        assert_eq!(found.entries.len(), 7);
        let sent = serde_json::to_value(&found).unwrap();
        let text = sent.to_string();
        for secret in [
            CARD,
            "98765432100",
            "11122233344",
            "1234567890123456",
            "SEGREDO",
            "MARIA",
            "string",
            ";",
        ] {
            assert!(!text.contains(secret), "{secret}");
        }
        let allowed = [
            "at",
            "times",
            "came",
            "saves",
            "saved",
            "pump",
            "litres",
            "total",
            "initial",
            "final",
            "control",
            "price",
            "date",
            "time",
            "generated",
        ];
        for entry in sent["entries"].as_array().unwrap() {
            let inner = ["came", "saved"]
                .iter()
                .filter_map(|k| entry[k].as_object());
            for key in entry
                .as_object()
                .into_iter()
                .chain(inner)
                .flat_map(|o| o.keys())
            {
                assert!(allowed.contains(&key.as_str()), "{key}");
            }
        }
    }

    #[test]
    fn gerado_e_comando_em_varias_linhas() {
        let folder = Folder::new("gerado");
        let made = fuel("11:00:05", 9, 4, 5_070, 1)
            .insert("(Gerado pelo Sistema - 30/12/2026 11:00:05)")
            .replace(") VALUES", ")\r\n  VALUES");
        let text = all(&busy()) + "2026-12-30 11:00:05.000 " + &made + "\r\n";
        // A continuação não tem hora: fica fora do preenchimento do dia.
        folder.zip(1, &text, "2026-12-31", 1);
        let found = folder.read("");
        let last = found.entries.last().unwrap();
        assert!(last.times == 0 && last.saved.as_ref().unwrap().generated);
        assert!(found.known);
        assert_eq!(
            found.gaps,
            [["00:00", "10:00"], ["10:05", "11:00"], ["11:00", "24:00"]]
                .map(|g| g.map(String::from))
        );
    }

    #[test]
    fn diz_quem_tomou_so_quando_esta_escrito() {
        let folder = Folder::new("dono");
        let text = all(&busy())
            + "2026-12-30 10:10:00.000 Abastecimento tomado por: 53\n\
               2026-12-30 10:20:00.000 Delivery LockedBy=53 State=1\n\
               2026-12-30 10:30:00.000 Delivery LockedBy=-1 State=1\n\
               2026-12-30 10:40:00.000 tomado por 1234567890123456\n";
        folder.zip(1, &day(&text), "2026-12-31", 1);
        let found = folder.read("");
        assert_eq!(
            found.holders,
            [Holder {
                by: 53,
                times: 2,
                first: "10:10".into(),
                last: "10:20".into()
            }]
        );
        // Os números sem nome da linha crua não viram dono.
        folder.zip(1, &day(&all(&busy())), "2026-12-31", 1);
        assert!(folder.read("").holders.is_empty());
    }

    #[test]
    fn formato_desconhecido_nao_vira_palpite() {
        let folder = Folder::new("desconhecido");
        let hidden: Vec<_> = busy()
            .iter()
            .map(|f| {
                format!(
                    "2026-12-30 {}.000 (00105000123400{})\n2026-12-30 {}.100 {}\n",
                    f.at,
                    f.control,
                    f.at,
                    f.insert("x")
                )
            })
            .collect();
        folder.zip(1, &day(&hidden.concat()), "2026-12-31", 1);
        let found = folder.read("");
        assert!(!found.known && found.entries.len() == 6);
        assert!(found.entries.iter().all(|e| e.times == 0));
        // Parece com a da EZTech, mas os números não são os que foram salvos.
        let strange: Vec<_> = busy()
            .iter()
            .map(|f| {
                let other = Fuel {
                    litres: f.litres + 3_330,
                    ..f.clone()
                };
                format!(
                    "2026-12-30 {}.000 {}\n2026-12-30 {}.100 {}\n",
                    f.at,
                    other.raw(),
                    f.at,
                    f.insert("")
                )
            })
            .collect();
        folder.zip(1, &day(&strange.concat()), "2026-12-31", 1);
        let found = folder.read("");
        assert!(!found.known && found.entries.iter().all(|e| e.came.is_none()));
        // Comando com parâmetro no lugar do valor.
        folder.zip(1, &day("2026-12-30 10:00:00.000 INSERT INTO abastecimentos (controle,bomba) VALUES (:a,:b)"), "2026-12-31", 1);
        let found = folder.read("");
        assert_eq!((found.unread, found.entries.len()), (1, 0));
    }

    #[test]
    fn abre_so_os_arquivos_do_dia_e_conta_o_que_falta() {
        let folder = Folder::new("dia");
        let hour = |from: usize, to: usize| -> String {
            (from * 60..to * 60)
                .map(|m| format!("2026-12-30 {:02}:{:02}:30.000 Lendo\n", m / 60, m % 60))
                .collect::<Vec<_>>()
                .concat()
        };
        folder.zip(9, "2026-12-28 10:00:00 velho\n", "2026-12-28", 12);
        folder.zip(8, "2026-12-29 10:00:00 velho\n", "2026-12-29", 23);
        folder.zip(7, &hour(0, 8), "2026-12-30", 8);
        // Estragado: das 8 às 12 não se sabe.
        let text = hour(8, 12);
        let mut broken = pack(text.as_bytes(), text.len() as u32);
        broken[60] ^= 0xFF;
        folder.put(&format!("{NAME}6.log.zip"), &broken, "2026-12-30", 12);
        folder.zip(5, &hour(12, 24), "2026-12-31", 1);
        folder.zip(4, "2026-12-31 08:00:00 novo\n", "2026-12-31", 9);
        folder.put(LIVE, b"2026-12-31 11:00:00 agora\n", "2026-12-31", 11);
        // Nomes que não são do webPosto.
        for name in [
            "webPostoLeituraAutomacao.x.log.zip",
            "outro.1.log.zip",
            "webPostoLeituraAutomacao.1.log",
        ] {
            folder.put(name, b"x", "2026-12-30", 10);
        }
        let found = folder.read("");
        assert_eq!((found.files, found.broken), (2, 1));
        assert_eq!(found.gaps, [["07:59", "12:00"].map(String::from)]);
    }

    #[test]
    fn hoje_le_o_aberto_e_nao_conta_duas_vezes_o_que_acabou_de_fechar() {
        let folder = Folder::new("hoje");
        let text = all(&busy());
        folder.zip(1, &text, "2026-12-30", 11);
        folder.put(LIVE, text.as_bytes(), "2026-12-30", 11);
        let now = Clock {
            now: (days_of("2026-12-30").unwrap() * DAY + 10 * 3600 + 6 * 60 - OFFSET) * SECOND,
            offset: OFFSET,
        };
        let ask = Ask::new("2026-12-30", "").unwrap();
        let found = read(&folder.0, &ask, now, &quick(), &AtomicBool::new(false)).unwrap();
        assert!(found.entries.iter().all(|e| e.times == 1));
        assert_eq!(
            found.gaps,
            [["00:00", "10:00"].map(String::from)],
            "o resto do dia não faltou"
        );
        let tomorrow = Ask::new("2026-12-31", "").unwrap();
        assert!(read(&folder.0, &tomorrow, now, &quick(), &AtomicBool::new(false)).is_err());
        let none = read(
            Path::new("/nao/existe"),
            &ask,
            now,
            &quick(),
            &AtomicBool::new(false),
        );
        assert_eq!(none.unwrap(), Found::default());
    }

    impl Folder {
        /// O arquivo de uma hora, com a data de quando ela acabou.
        fn hour(&self, day: &str, hour: i64, text: &str) {
            let path = day.split('-').fold(self.0.clone(), |f, p| f.join(p));
            std::fs::create_dir_all(path).unwrap();
            let short: String = day.split('-').map(|p| p.trim_start_matches('0')).collect();
            let name = format!("{}/{HOURLY}{short}{hour}.txt", day.replace('-', "/"));
            self.put(&name, text.as_bytes(), day, hour + 1);
        }
        fn hours(&self, day: &str, text: &str, range: std::ops::Range<i64>) {
            for hour in range {
                let of = |line: &&str| line[11..13].parse() == Ok(hour);
                let lines: Vec<_> = text.lines().filter(of).collect();
                self.hour(day, hour, &(lines.join("\r\n") + "\r\n"));
            }
        }
    }

    #[test]
    fn le_o_dia_gravado_hora_por_hora() {
        let folder = Folder::new("horas");
        folder.hours("2026-12-30", &day(&all(&busy())), 0..24);
        // Terminou às 23:59 e foi gravado depois da meia-noite.
        let late = fuel("23:59:50", 7, 3, 9_870, 1_017_630);
        let text = format!(
            "2026-12-31 00:00:10.000 {}\r\n2026-12-31 00:50:00.000 Lendo\r\n",
            late.insert("")
        );
        folder.hour("2026-12-31", 0, &text);
        folder.hour("2026-12-31", 9, "2026-12-31 09:00:00.000 Lendo\r\n");
        // Nomes que não são do webPosto.
        for name in ["webPostoLeituraAutomacao_x.txt", "outro_1.txt"] {
            folder.put(&format!("2026/12/30/{name}"), b"x", "2026-12-30", 10);
        }
        let found = folder.read("");
        assert_eq!((found.files, found.broken), (25, 0));
        assert!(found.known && found.gaps.is_empty() && !found.partial);
        assert_eq!(found.entries.len(), 7);
        assert_eq!(found.entries[6].saved.as_ref().unwrap().control, Some(7));
        // A hora que sumiu aparece como buraco, e não como dia vazio.
        std::fs::remove_file(
            folder
                .0
                .join("2026/12/30/webPostoLeituraAutomacao_2026123013.txt"),
        )
        .unwrap();
        assert_eq!(folder.read("").gaps, [["12:59", "14:00"].map(String::from)]);
        std::fs::remove_dir_all(folder.0.join("2026/12/30")).unwrap();
        let found = folder.read("");
        assert!(found.found && found.broken == 0);
        assert_eq!(found.gaps, [["00:00", "24:00"].map(String::from)]);
    }

    #[test]
    fn o_mesmo_nome_em_dias_diferentes_nao_se_mistura() {
        let folder = Folder::new("ambiguo");
        // Os três se chamam 20271111.
        for (day, hour) in [("2027-01-01", 11), ("2027-01-11", 1), ("2027-11-01", 1)] {
            folder.hour(
                day,
                hour,
                &format!("{day} {hour:02}:30:00.000 tomado por: {hour}\n"),
            );
        }
        let now = Clock {
            now: (days_of("2027-12-01").unwrap() * DAY) * SECOND,
            offset: OFFSET,
        };
        for (day, by) in [("2027-01-01", 11), ("2027-01-11", 1), ("2027-11-01", 1)] {
            let ask = Ask::new(day, "").unwrap();
            let found = read(&folder.0, &ask, now, &quick(), &AtomicBool::new(false)).unwrap();
            assert_eq!((found.files, found.holders.len()), (1, 1), "{day}");
            assert_eq!(found.holders[0].by, by, "{day}");
        }
    }

    #[test]
    fn no_dia_da_atualizacao_junta_os_dois_jeitos_e_ignora_a_sobra() {
        let folder = Folder::new("os-dois");
        let text = day(&all(&busy()));
        let (before, after) = text.split_at(text.find("2026-12-30 10:03").unwrap());
        folder.put(LIVE, before.as_bytes(), "2026-12-30", 10);
        folder.hours("2026-12-30", after, 10..24);
        let found = folder.read("");
        assert!(found.known && found.gaps.is_empty(), "{found:?}");
        assert_eq!((found.files, found.entries.len()), (15, 6));
        // No dia seguinte, o arquivo único já é sobra.
        folder.hour("2026-12-31", 8, "2026-12-31 08:00:00.000 Lendo\n");
        let ask = Ask::new("2026-12-31", "").unwrap();
        let found = read(&folder.0, &ask, clock(), &quick(), &AtomicBool::new(false)).unwrap();
        assert_eq!((found.files, found.broken), (1, 0));
        // E as pastas que sobraram não mudam quem grava num arquivo só.
        let folder = Folder::new("sobra");
        folder.hour("2026-10-01", 8, "2026-10-01 08:00:00.000 Lendo\n");
        folder.put(LIVE, text.as_bytes(), "2026-12-31", 11);
        let found = folder.read("");
        assert!(found.gaps.is_empty());
        assert_eq!((found.files, found.entries.len()), (1, 6));
    }

    #[test]
    fn para_nos_limites_e_quando_mandam() {
        let folder = Folder::new("limites");
        folder.zip(1, &day(&"x".repeat(600_000)), "2026-12-31", 1);
        let small = Limits {
            total: 300_000,
            ..quick()
        };
        let found = folder
            .try_read("", &small, &AtomicBool::new(false))
            .unwrap();
        assert!(found.partial && found.bytes < 700_000);
        let late = Limits {
            time: Duration::ZERO,
            ..quick()
        };
        assert!(
            folder
                .try_read("", &late, &AtomicBool::new(false))
                .unwrap()
                .partial
        );
        assert_eq!(
            folder
                .try_read("", &quick(), &AtomicBool::new(true))
                .unwrap_err(),
            STOPPED
        );
        // Zip que abre mais do que pode: nem começa.
        let bomb = Limits {
            open: 1_000,
            ..quick()
        };
        assert_eq!(
            folder
                .try_read("", &bomb, &AtomicBool::new(false))
                .unwrap()
                .broken,
            1
        );
    }

    /// 24 arquivos de 6,3 MB, com as linhas curtas da versão que grava por hora.
    #[test]
    #[ignore]
    fn custo_de_um_dia_por_hora() {
        let folder = Folder::new("custo-hora");
        for hour in 0..24 {
            let mut text = String::new();
            let mut n = 0;
            while text.len() < 6_300_000 {
                let s = (n / 36).min(3_599);
                text += &format!(
                    "2026-12-30 {hour:02}:{:02}:{:02}.{:03} vStatusNovo =BBBBBB\r\n",
                    s / 60,
                    s % 60,
                    n % 1000
                );
                n += 1;
            }
            folder.hour("2026-12-30", hour, &text);
        }
        for limits in [quick(), Limits::default()] {
            let found = folder
                .try_read("", &limits, &AtomicBool::new(false))
                .unwrap();
            assert!(!found.partial);
            println!(
                "{} arquivos, {} MB, {} ms",
                found.files,
                found.bytes >> 20,
                found.millis
            );
        }
    }

    /// Quanto custa um dia de verdade: `cargo test --release custo -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn custo_de_um_dia() {
        let folder = Folder::new("custo");
        let noise = "ServicoLeitura - status dos bicos LLLLLLLLLLLL tentativa";
        for part in 0..13usize {
            let mut text = String::new();
            for n in 0..75_000usize {
                let s = part * 6_600 + n * 6_600 / 75_000;
                let (h, m, s) = (s / 3600, s % 3600 / 60, s % 60);
                let x = (n * 2_654_435_761) % 4_294_967_296;
                text += &format!(
                    "2026-12-30 {h:02}:{m:02}:{s:02}.{:03} {noise} {x:08x}{:08x}{:08x}{:08x}\n",
                    n % 1000,
                    x ^ 0xA5A5,
                    x.rotate_left(7) as u32,
                    x.rotate_left(13) as u32
                );
            }
            folder.zip(13 - part, &text, "2026-12-30", (part as i64 + 1) * 11 / 6);
        }
        let packed: u64 = std::fs::read_dir(&folder.0)
            .unwrap()
            .flatten()
            .map(|e| e.metadata().unwrap().len())
            .sum();
        for limits in [quick(), Limits::default()] {
            let at = SystemTime::now();
            let found = folder
                .try_read("", &limits, &AtomicBool::new(false))
                .unwrap();
            println!(
                "{} arquivos, {} KB fechados, {} MB abertos, {:?}",
                found.files,
                packed / 1024,
                found.bytes >> 20,
                at.elapsed().unwrap()
            );
        }
    }
}

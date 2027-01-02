//! As provas do que andou acontecendo com este computador. Quem conclui é a API.
//!
//! Sai daqui só quantas vezes, há quanto tempo, o nome do arquivo do programa e o código do erro. Nenhum
//! texto do registro do Windows, que pode trazer caminho, pessoa ou documento.

use crate::{boot, tune::Drive};
use serde::Serialize;
use std::collections::HashMap;

const DAY: i64 = 24 * 60 * 60;
/// O teste de memória vale mais tempo: quase ninguém faz outro.
const TEST_DAYS: i64 = 90;
const DAYS: i64 = 30;
const MOST_SCREENS: usize = 50;
const MOST_CRASHES: usize = 60;
const MOST_NAME: usize = 80;
/// A mesma tela azul aparece em dois registros, com minutos entre um e outro.
const SAME_SCREEN: i64 = 10 * 60;

/// O sistema por baixo.
pub trait Witness: Send + Sync {
    /// Os eventos em XML, os mais novos primeiro. `None`: não deu para ler.
    fn events(&self, log: &str, query: &str, most: u32) -> Option<String>;
    fn drives(&self) -> Vec<Drive>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BlueScreen {
    ago: i64,
    code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Crash {
    program: String,
    code: Option<String>,
    /// Parou de responder, em vez de fechar.
    hung: bool,
    count: u64,
    last_ago: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    fatal: u64,
    corrected: u64,
    last_ago: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryTest {
    ago: i64,
    ok: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    /// Só quando pediram agora. Vazio não diz nada dos discos.
    drives: Vec<Drive>,
    /// Nulo em cada uma: o registro não abriu.
    blue_screens: Option<Vec<BlueScreen>>,
    crashes: Option<Vec<Crash>>,
    hardware: Option<Hardware>,
    memory_test: Option<MemoryTest>,
}

fn since(sources: &str, days: i64) -> String {
    format!(
        "*[System[({sources}) and TimeCreated[timediff(@SystemTime) <= {}]]]",
        days * DAY * 1_000
    )
}

/// `time`: a hora daqui, em milissegundos.
pub fn look(witness: &dyn Witness, drives: bool, time: i64) -> Evidence {
    let now = time / 1_000;
    let screens = since(
        "(Provider[@Name='Microsoft-Windows-WER-SystemErrorReporting'] and EventID=1001) or \
         (Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=41)",
        DAYS,
    );
    let hardware = since(
        "Provider[@Name='Microsoft-Windows-WHEA-Logger'] and (Level=1 or Level=2 or Level=3)",
        DAYS,
    );
    let tests = since(
        "Provider[@Name='Microsoft-Windows-MemoryDiagnostics-Results'] and \
         (EventID=1101 or EventID=1102 or EventID=1201 or EventID=1202)",
        TEST_DAYS,
    );
    let crashes = since(
        "(Provider[@Name='Application Error'] and EventID=1000) or \
         (Provider[@Name='Application Hang'] and EventID=1002)",
        DAYS,
    );
    Evidence {
        drives: if drives { witness.drives() } else { vec![] },
        blue_screens: witness
            .events("System", &screens, 200)
            .map(|xml| blue_screens(&xml, now)),
        crashes: witness
            .events("Application", &crashes, 600)
            .map(|xml| crashes_in(&xml, now)),
        // Cada um destes traz alguns KB da peça.
        hardware: witness
            .events("System", &hardware, 200)
            .map(|xml| hardware_in(&xml, now)),
        memory_test: witness
            .events("System", &tests, 1)
            .and_then(|xml| memory_test(&xml, now)),
    }
}

/// Relógio que andou para trás deixaria o evento no futuro.
fn ago(now: i64, at: i64) -> i64 {
    (now - at).max(0)
}

fn blue_screens(xml: &str, now: i64) -> Vec<BlueScreen> {
    let mut all: Vec<(i64, u64)> = boot::events(xml)
        .iter()
        .filter_map(|event| {
            let code = match event.id {
                // "0x0000009f (0x0000000000000003, 0xffff...)": o resto é endereço de memória.
                1001 => hex(event.text(0).split(' ').next()?)?,
                _ => event.named("BugcheckCode")?.parse().ok()?,
            };
            (code != 0).then_some((event.at, code))
        })
        .collect();
    all.sort_unstable_by(|a, b| b.cmp(a));
    all.dedup_by(|a, b| a.1 == b.1 && (a.0 - b.0).abs() <= SAME_SCREEN);
    all.iter()
        .take(MOST_SCREENS)
        .map(|(at, code)| BlueScreen {
            ago: ago(now, *at),
            code: format!("{code:#x}"),
        })
        .collect()
}

fn hex(text: &str) -> Option<u64> {
    u64::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
}

/// Só o arquivo: o caminho pode trazer o nome da pessoa.
fn file_name(text: &str) -> Option<String> {
    let name = text.split(['\\', '/']).last()?.trim();
    let name = name.replace("&amp;", "&").replace("&apos;", "'");
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(MOST_NAME)
        .collect();
    (!name.is_empty()).then_some(name)
}

fn crashes_in(xml: &str, now: i64) -> Vec<Crash> {
    let mut all: HashMap<(String, Option<String>, bool), Crash> = HashMap::new();
    for event in boot::events(xml) {
        let Some(program) = file_name(event.text(0)) else {
            continue;
        };
        let hung = event.id == 1002;
        // Programa, versão, data, módulo, versão, data, código.
        let code = Some(event.text(6))
            .filter(|_| !hung)
            .and_then(hex)
            .map(|code| format!("{code:#x}"));
        let ago = ago(now, event.at);
        all.entry((program.to_lowercase(), code.clone(), hung))
            .and_modify(|crash| {
                crash.count += 1;
                crash.last_ago = crash.last_ago.min(ago);
            })
            .or_insert(Crash {
                program,
                code,
                hung,
                count: 1,
                last_ago: ago,
            });
    }
    let mut all: Vec<_> = all.into_values().collect();
    all.sort_by(|a, b| (b.count, &a.program, &a.code).cmp(&(a.count, &b.program, &b.code)));
    all.truncate(MOST_CRASHES);
    all
}

fn hardware_in(xml: &str, now: i64) -> Hardware {
    let events = boot::events(xml);
    // 1 e 2 são crítico e erro. O 3, aviso, é o que a peça corrigiu sozinha.
    let fatal = events.iter().filter(|e| e.level <= 2).count() as u64;
    Hardware {
        fatal,
        corrected: events.len() as u64 - fatal,
        last_ago: events.iter().map(|e| ago(now, e.at)).min(),
    }
}

fn memory_test(xml: &str, now: i64) -> Option<MemoryTest> {
    let events = boot::events(xml);
    let last = events.iter().max_by_key(|e| e.at)?;
    Some(MemoryTest {
        ago: ago(now, last.at),
        ok: matches!(last.id, 1101 | 1201),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::network::epoch;
    use serde_json::json;

    fn event(id: u32, level: u32, time: &str, data: &[&str]) -> String {
        let data: String = data
            .iter()
            .fold(String::new(), |all, d| format!("{all}<Data>{d}</Data>"));
        format!(
            "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System>\
             <Provider Name='X'/><EventID Qualifiers='0'>{id}</EventID><Level>{level}</Level>\
             <TimeCreated SystemTime='2027-01-02T{time}:00.1234567Z'/></System>\
             <EventData>{data}</EventData></Event>\r\n"
        )
    }

    fn crash(program: &str, code: &str, time: &str) -> String {
        let path = r"C:\Users\fulano\x.exe";
        event(
            1000,
            2,
            time,
            &[
                program,
                "1.0",
                "5f",
                "ntdll.dll",
                "10",
                "6a",
                code,
                "00",
                "1f",
                "01",
                path,
            ],
        )
    }

    /// Um Windows com um pouco de tudo.
    pub(crate) struct Seen;
    impl Witness for Seen {
        fn events(&self, log: &str, query: &str, _: u32) -> Option<String> {
            Some(if log == "Application" {
                [
                    crash("Pdv.exe", "c0000005", "11:00"),
                    crash("PDV.exe", "c0000005", "10:00"),
                    crash(
                        r"C:\Users\fulano\Outro &amp; Cia.exe",
                        "0xe0434352",
                        "09:00",
                    ),
                    event(1002, 2, "08:00", &["explorer.exe", "10.0"]),
                ]
                .concat()
            } else if query.contains("WHEA") {
                event(18, 2, "07:00", &[])
                    + &event(17, 3, "11:30", &[])
                    + &event(17, 3, "06:00", &[])
            } else if query.contains("MemoryDiagnostics") {
                event(1202, 2, "05:00", &[])
            } else {
                let fall = |time, code| {
                    event(41, 1, time, &[]).replace(
                        "<EventData>",
                        &format!("<EventData><Data Name='BugcheckCode'>{code}</Data>"),
                    )
                };
                [
                    event(
                        1001,
                        2,
                        "10:02",
                        &[
                            "0x0000009f (0x0000000000000003, 0xffff)",
                            r"C:\Windows\MEMORY.DMP",
                        ],
                    ),
                    fall("10:00", "159"),
                    fall("09:00", "0"),
                    fall("04:00", "122"),
                ]
                .concat()
            })
        }
        fn drives(&self) -> Vec<Drive> {
            vec![]
        }
    }

    struct Shut;
    impl Witness for Shut {
        fn events(&self, _: &str, _: &str, _: u32) -> Option<String> {
            None
        }
        fn drives(&self) -> Vec<Drive> {
            vec![]
        }
    }

    fn noon() -> i64 {
        epoch("2027-01-02T12:00:00").unwrap() * 1_000
    }

    #[test]
    fn so_conta_quantas_quando_nome_e_codigo() {
        let told = json!(look(&Seen, true, noon()));
        assert_eq!(
            told,
            json!({
                "drives": [],
                // A de 10:00 está nos dois registros, e é uma só.
                "blueScreens": [{"ago": 7_080, "code": "0x9f"}, {"ago": 28_800, "code": "0x7a"}],
                "crashes": [
                    {"program": "Pdv.exe", "code": "0xc0000005", "hung": false, "count": 2, "lastAgo": 3_600},
                    {"program": "Outro & Cia.exe", "code": "0xe0434352", "hung": false, "count": 1, "lastAgo": 10_800},
                    {"program": "explorer.exe", "code": null, "hung": true, "count": 1, "lastAgo": 14_400},
                ],
                "hardware": {"fatal": 1, "corrected": 2, "lastAgo": 1_800},
                "memoryTest": {"ago": 25_200, "ok": false},
            })
        );
        let text = told.to_string();
        assert!(!text.contains("fulano") && !text.contains("DMP") && !text.contains("ntdll"));
    }

    #[test]
    fn registro_fechado_e_nao_sei() {
        assert_eq!(
            json!(look(&Shut, false, noon())),
            json!({"drives": [], "blueScreens": null, "crashes": null, "hardware": null, "memoryTest": null})
        );
    }

    #[test]
    fn registro_vazio_ou_torto_e_nada() {
        assert!(blue_screens("", 0).is_empty());
        assert!(crashes_in("<Event <EventID", 0).is_empty());
        assert!(crashes_in(&event(1000, 2, "10:00", &[]), 0).is_empty());
        assert_eq!(memory_test("", 0), None);
        let many: String = (0..90)
            .map(|i| crash(&format!("p{i}.exe"), "1", "10:00"))
            .collect();
        assert_eq!(crashes_in(&many, 0).len(), MOST_CRASHES);
    }

    #[test]
    fn a_pergunta_fecha_o_que_abre() {
        struct Asked(std::sync::Mutex<Vec<String>>);
        impl Witness for Asked {
            fn events(&self, _: &str, query: &str, _: u32) -> Option<String> {
                self.0.lock().unwrap().push(query.to_owned());
                None
            }
            fn drives(&self) -> Vec<Drive> {
                vec![]
            }
        }
        let asked = Asked(Default::default());
        look(&asked, false, 0);
        for query in asked.0.lock().unwrap().iter() {
            let count = |chars: [char; 2]| query.matches(chars).count();
            assert_eq!(count(['(', '[']), count([')', ']']), "{query}");
        }
    }
}

//! "O Pay não conecta": o que costuma faltar para a maquininha achar o servidor, um passo por vez.

use crate::station::{part, State, Station};
use std::{thread::sleep, time::Duration};

/// Quem está atendendo numa porta deste computador.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listener {
    pub pid: u32,
    pub program: String,
    pub owner: Owner,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Pay,
    /// O Java de um Pay que já morreu, e ficou segurando a porta.
    Leftover,
    Other,
}

/// O firewall do Windows. Os de outras marcas não aparecem aqui.
#[derive(Debug, Default)]
pub struct Firewall {
    /// Os tipos de rede em que ele está ligado: `Domain`, `Private`, `Public`.
    pub on: Vec<&'static str>,
    /// Como o registro do Windows escreve cada regra. Não muda com o idioma.
    pub rules: Vec<String>,
    /// O caminho do programa que atende pelo Pay.
    pub pay: Option<String>,
}

#[derive(Debug, Default)]
pub struct Antivirus {
    /// O que o do Windows tirou da pasta do webPosto há pouco, e quando.
    pub removed: Option<(String, String)>,
    /// Outro antivírus instalado, que não conta nada para nós.
    pub other: Option<String>,
}

/// O Java demora a subir em computador fraco.
const BOOT: usize = 60;

/// `Ok` é o que está certo; `Err`, o que falta. Os dois são frases que a pessoa vai ler.
pub fn check(
    station: &mut impl Station,
    port: u16,
    step: &str,
    fix: bool,
) -> Result<String, String> {
    match step {
        "service" => service(station, fix),
        "port" => listening(station, port, fix),
        "firewall" => firewall(station, port, fix),
        "antivirus" => antivirus(station, fix),
        _ => Err("O Ao Lado deste computador é antigo e não sabe conferir isto.".to_owned()),
    }
}

fn service(station: &mut impl Station, fix: bool) -> Result<String, String> {
    let pay = part("pay").ok_or("Parte desconhecida.")?;
    match station.service(pay).state {
        State::Running => Ok("Ligado".to_owned()),
        State::Missing => Err("O serviço do Pay não está instalado neste computador".to_owned()),
        _ if fix => {
            if station.service(pay).state != State::Stopped {
                station.kill(pay)?;
            }
            station.start(pay)?;
            Ok("Estava parado. Liguei agora".to_owned())
        }
        State::Starting => Err("Está ligando há tempo demais".to_owned()),
        _ => Err("Está parado".to_owned()),
    }
}

fn listening(station: &mut impl Station, port: u16, fix: bool) -> Result<String, String> {
    let busy = |other: &Listener| {
        format!(
            "Conflito: quem está usando a porta {port} é {}. Feche esse programa, ou mude a porta do Pay",
            other.program
        )
    };
    let found = station.listener(port);
    match (&found, fix) {
        (Some(l), _) if l.owner == Owner::Pay => return Ok(format!("Atendendo na porta {port}")),
        // Programa de outra coisa não se fecha daqui: pode ser do trabalho de alguém.
        (Some(l), _) if l.owner == Owner::Other => return Err(busy(l)),
        (Some(_), false) => {
            return Err(format!(
                "Um Pay antigo travou e ficou segurando a porta {port}"
            ))
        }
        (None, false) => return Err(format!("Ninguém atende na porta {port}")),
        (Some(l), true) => station.end_process(l.pid)?,
        (None, true) => {}
    }
    let pay = part("pay").ok_or("Parte desconhecida.")?;
    if station.service(pay).state != State::Stopped {
        station.kill(pay)?;
    }
    station.start(pay)?;
    for _ in 0..BOOT {
        match station.listener(port) {
            Some(l) if l.owner == Owner::Pay => {
                return Ok(format!("Reiniciei o Pay, e ele atende na porta {port}"))
            }
            Some(l) if l.owner == Owner::Other => return Err(busy(&l)),
            _ => sleep(station.breath()),
        }
    }
    Err(format!(
        "Reiniciei o Pay, e ele não abriu a porta {port}. Veja o registro dele"
    ))
}

fn firewall(station: &mut impl Station, port: u16, fix: bool) -> Result<String, String> {
    let now = station.firewall();
    if now.on.is_empty() {
        return Ok("O do Windows está desligado".to_owned());
    }
    match allowed(&now, port) {
        Verdict::Open => return Ok(format!("Deixa entrar pela porta {port}")),
        // Alguém cancelou a pergunta do Windows, e ele bloqueou o programa do Pay.
        Verdict::Blocked { ours: true, .. } if fix => {}
        Verdict::Blocked { ours: true, .. } => {
            return Err("O Windows foi mandado bloquear o programa do Pay".to_owned())
        }
        Verdict::Blocked { name, .. } => {
            return Err(format!(
                "A regra “{name}” bloqueia a porta {port}. Apague-a no firewall do Windows"
            ))
        }
        Verdict::Closed if !fix => {
            return Err(format!("Nenhuma regra deixa entrar pela porta {port}"))
        }
        Verdict::Closed => {}
    }
    station.open_port(port)?;
    match allowed(&station.firewall(), port) {
        Verdict::Open => Ok(format!("Liberei a porta {port} para a rede do posto")),
        _ => Err("O Windows não aceitou a regra. Pode ser política da rede".to_owned()),
    }
}

fn antivirus(station: &mut impl Station, fix: bool) -> Result<String, String> {
    if fix {
        station.trust_services()?;
        return Ok(
            "Liberei a pasta dos serviços. O que já foi tirado precisa ser instalado de novo"
                .to_owned(),
        );
    }
    let Antivirus { removed, other } = station.antivirus();
    if let Some((file, when)) = removed {
        return Err(format!("O do Windows tirou {file} em {when}"));
    }
    Ok(match other {
        Some(name) => {
            format!("Nada barrado pelo do Windows. Este computador usa {name}: confira nele")
        }
        None => "Nada barrado".to_owned(),
    })
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Open,
    Closed,
    Blocked { name: String, ours: bool },
}

const TCP: &str = "6";

/// `v2.30|Action=Allow|Active=TRUE|Dir=In|Protocol=6|Profile=Private|LPort=8080|Name=x|`
fn allowed(firewall: &Firewall, port: u16) -> Verdict {
    let mut open: Vec<&str> = vec![];
    for rule in &firewall.rules {
        let all = |key: &str| -> Vec<&str> {
            rule.split('|')
                .filter_map(|field| field.split_once('='))
                .filter(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v)
                .collect()
        };
        let is = |key: &str, value: &str| {
            all(key)
                .first()
                .is_some_and(|v| v.eq_ignore_ascii_case(value))
        };
        if !is("Active", "TRUE") || !is("Dir", "In") {
            continue;
        }
        let protocol = all("Protocol");
        if !protocol.is_empty() && protocol != [TCP] {
            continue;
        }
        // Regra de programa só vale para ele.
        let ours = match (all("App").first(), &firewall.pay) {
            (None, _) => false,
            (Some(app), Some(pay)) if app.eq_ignore_ascii_case(pay) => true,
            _ => continue,
        };
        if !all("Svc").is_empty() {
            continue;
        }
        let ports = [all("LPort"), all("LPort2_10")].concat();
        let every = ours && ports.is_empty();
        if !every && !ports.iter().any(|p| covers(p, port)) {
            continue;
        }
        let profiles = all("Profile");
        if is("Action", "Block") {
            let hits = profiles.is_empty() || profiles.iter().any(|p| firewall.on.contains(p));
            if hits {
                let name = all("Name").first().unwrap_or(&"sem nome").to_string();
                return Verdict::Blocked { name, ours };
            }
        } else if profiles.is_empty() {
            open.extend(&firewall.on);
        } else {
            open.extend(profiles);
        }
    }
    if firewall.on.iter().all(|profile| open.contains(profile)) {
        Verdict::Open
    } else {
        Verdict::Closed
    }
}

/// `8080` ou `8000-8100`.
fn covers(range: &str, port: u16) -> bool {
    let (from, to) = range.split_once('-').unwrap_or((range, range));
    from.parse().is_ok_and(|from: u16| from <= port) && to.parse().is_ok_and(|to: u16| port <= to)
}

/// O `netstat -ano -p TCP`: quem espera conexão tem o outro lado zerado, em qualquer idioma.
pub fn listening_pid(netstat: &str, port: u16) -> Option<u32> {
    netstat.lines().find_map(|line| {
        let fields: Vec<_> = line.split_whitespace().collect();
        let [kind, here, there, .., pid] = fields.as_slice() else {
            return None;
        };
        let waiting = kind.eq_ignore_ascii_case("TCP") && there.ends_with(":0");
        let same = here.rsplit(':').next()?.parse() == Ok(port);
        (waiting && same).then(|| pid.parse().ok()).flatten()
    })
}

/// O tempo entre uma olhada e outra enquanto o Pay sobe.
pub const BREATH: Duration = Duration::from_secs(1);

/// O que o Pay responde a quem abre a porta dele no navegador: é onde ele diz a versão. Só neste
/// computador, e sem esperar muito: o vigia tem mais o que olhar.
pub fn page(port: u16) -> Option<String> {
    let first = ask(port, "/")?;
    // Se ele mandar para outra página dele mesmo, vai uma vez.
    let (head, _) = first.split_once("\r\n\r\n")?;
    let moved = head.split_whitespace().nth(1)?.starts_with("30");
    let place = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("location"))
        .map(|(_, place)| place.trim());
    match (moved, place) {
        (true, Some(place)) => {
            let path = match place.split_once("://") {
                Some((_, rest)) => rest.find('/').map_or("/", |at| &rest[at..]),
                None => place,
            };
            path.starts_with('/').then(|| ask(port, path))?
        }
        _ => Some(first),
    }
}

fn ask(port: u16, path: &str) -> Option<String> {
    use std::{
        io::{Read, Write},
        net::{Ipv4Addr, SocketAddr, TcpStream},
        time::Instant,
    };
    const WAIT: Duration = Duration::from_secs(2);
    const MAX: usize = 64 * 1024;
    let mut stream =
        TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), WAIT).ok()?;
    stream.set_read_timeout(Some(WAIT)).ok()?;
    stream.set_write_timeout(Some(WAIT)).ok()?;
    // Em 1.0 a resposta vem inteira, sem pedaços, e a conexão fecha no fim.
    let request = format!("GET {path} HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let until = Instant::now() + WAIT * 2;
    let mut answer = vec![];
    let mut part = [0; 4096];
    while answer.len() < MAX && Instant::now() < until {
        match stream.read(&mut part) {
            Ok(0) | Err(_) => break,
            Ok(read) => answer.extend_from_slice(&part[..read]),
        }
    }
    (!answer.is_empty()).then(|| String::from_utf8_lossy(&answer).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(on: &[&'static str], rules: &[&str]) -> Firewall {
        Firewall {
            on: on.to_vec(),
            rules: rules.iter().map(|r| r.to_string()).collect(),
            pay: Some(r"C:\Quality\java.exe".into()),
        }
    }

    #[test]
    fn pergunta_ao_pay_na_porta_dele() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let serving = std::thread::spawn(move || {
            for answer in [
                "HTTP/1.1 302 \r\nLocation: http://localhost:8080/info\r\n\r\n",
                "HTTP/1.1 200 \r\nContent-Type: application/json\r\n\r\n{\"versao\":\"26.10.7\"}",
            ] {
                let (mut client, _) = server.accept().unwrap();
                let mut asked = [0; 512];
                let read = client.read(&mut asked).unwrap();
                client.write_all(answer.as_bytes()).unwrap();
                let asked = String::from_utf8_lossy(&asked[..read]).into_owned();
                assert!(asked.starts_with("GET /"), "{asked}");
            }
        });
        assert!(page(port).unwrap().contains("26.10.7"));
        serving.join().unwrap();
        // Ninguém atendendo mais.
        assert_eq!(page(port), None);
    }

    #[test]
    fn acha_quem_segura_a_porta_em_qualquer_idioma() {
        let text = "\r\nConexões ativas\r\n\r\n  Proto  Endereço local  Endereço externo  Estado  PID\r\n  TCP    127.0.0.1:8080   127.0.0.1:50111  ESTABLISHED     11\r\n  TCP    0.0.0.0:18080    0.0.0.0:0        LISTENING       12\r\n  TCP    0.0.0.0:8080     0.0.0.0:0        ESCUTANDO       4312\r\n  TCP    [::]:5432        [::]:0           LISTENING       9\r\n";
        assert_eq!(listening_pid(text, 8080), Some(4312));
        assert_eq!(listening_pid(text, 5432), Some(9));
        assert_eq!(listening_pid(text, 80), None);
        assert_eq!(listening_pid("", 8080), None);
    }

    #[test]
    fn a_regra_precisa_valer_na_rede_em_que_o_firewall_esta_ligado() {
        const RULE: &str = "v2.30|Action=Allow|Active=TRUE|Dir=In|Protocol=6|LPort=8080|Name=x|";
        let both = &["Private", "Public"][..];
        assert_eq!(allowed(&rules(both, &[RULE]), 8080), Verdict::Open);
        assert_eq!(allowed(&rules(both, &[]), 8080), Verdict::Closed);
        let private = RULE.replace("LPort", "Profile=Private|LPort");
        assert_eq!(allowed(&rules(both, &[&private]), 8080), Verdict::Closed);
        assert_eq!(
            allowed(&rules(&["Private"], &[&private]), 8080),
            Verdict::Open
        );
        for other in [
            RULE.replace("Dir=In", "Dir=Out"),
            RULE.replace("TRUE", "FALSE"),
            RULE.replace("=6", "=17"),
            RULE.replace("8080", "80"),
            RULE.replace("Name", r"App=C:\x.exe|Name"),
            RULE.replace("LPort=8080|", ""),
        ] {
            assert_eq!(
                allowed(&rules(both, &[&other]), 8080),
                Verdict::Closed,
                "{other}"
            );
        }
        let range = RULE.replace("8080", "8000-8100");
        assert_eq!(allowed(&rules(both, &[&range]), 8080), Verdict::Open);
        let block = RULE.replace("Allow", "Block");
        assert_eq!(
            allowed(&rules(both, &[RULE, &block]), 8080),
            Verdict::Blocked {
                name: "x".into(),
                ours: false
            }
        );
        // A do programa vale para todas as portas dele, e bloqueio vence.
        let java = RULE.replace("LPort=8080", r"App=c:\quality\JAVA.exe");
        assert_eq!(allowed(&rules(both, &[&java]), 8080), Verdict::Open);
        assert_eq!(
            allowed(&rules(both, &[RULE, &java.replace("Allow", "Block")]), 8080),
            Verdict::Blocked {
                name: "x".into(),
                ours: true
            }
        );
    }
}

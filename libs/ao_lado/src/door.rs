//! Entra no banco como `postgres` quando ninguém sabe a senha: abre o `pg_hba.conf` para este
//! computador, este usuário e este banco, entra, e fecha antes de rodar a ordem.
//!
//! A linha só precisa valer no instante de entrar: quem já entrou não cai quando ela sai. Por isso o
//! banco fica aberto pelo tempo de uma conexão, e não pelo da ordem.
//!
//! O bilhete em disco vem antes de qualquer mudança. Faltou luz, ou o programa morreu: quem ligar
//! depois acha o bilhete, ou a linha, e fecha.

use crate::{
    database::{self, Postgres, Script},
    station::Station,
};
use serde::{Deserialize, Serialize};
use std::{
    fmt::Write as _,
    fs::File,
    io::Write as _,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Como se reconhece a nossa linha. Sem acento: o arquivo pode estar em outro alfabeto.
const MARK: &str = "# Ao Lado: aberto por um conserto, sai sozinho";
const MAX_BYTES: u64 = 300_000;
/// Até o banco reler o arquivo, na ida e na volta.
const SETTLES: Duration = Duration::from_secs(5);
const STEP: Duration = Duration::from_millis(200);
/// Com o bilhete na mão, insiste nisto. Depois de um minuto, mais devagar.
const AGAIN: Duration = Duration::from_secs(5);
const AGAIN_LATER: Duration = Duration::from_secs(30);
const HURRY: u32 = 12;
/// Em tentativas de `AGAIN_LATER`: uma hora.
const WARN_AGAIN: u32 = 120;
/// Procurar linha nossa sem bilhete, e refazer a lista de bancos.
const SCAN: Duration = Duration::from_secs(10);
const LIST: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ticket {
    /// Vazio: achou-se a linha sem bilhete.
    command_id: Option<String>,
    file: PathBuf,
    /// Como o arquivo era, para saber se outra pessoa mexeu no meio.
    before: String,
    psql: PathBuf,
    port: u16,
    data: Option<PathBuf>,
    database: String,
    opened_at: i64,
}

/// O que a API ouve: para o histórico, e para avisar se não fechou.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opening {
    pub command_id: Option<String>,
    /// No relógio deste computador, em milissegundos.
    pub opened_at: i64,
    /// Nulo: continua aberto.
    pub closed_at: Option<i64>,
    /// Outra pessoa mexeu no arquivo no meio. O dela ficou.
    pub changed: bool,
}

#[derive(Debug, PartialEq)]
enum Door {
    Shut,
    Open,
    /// O banco não respondeu: pode estar ligando, e vai ler o arquivo já limpo.
    Silent,
}

#[derive(Default)]
pub struct Doors {
    /// Onde mora o bilhete. Sem lugar para ele, não se abre nada.
    place: Option<PathBuf>,
    loaded: bool,
    ticket: Option<Ticket>,
    tries: u32,
    next: Option<Instant>,
    scanned: Option<Instant>,
    known: Option<(Instant, Vec<Postgres>)>,
    /// Em que tentativa se avisou que não fechou.
    warned: Option<u32>,
    told: Vec<Opening>,
    /// Em qual dos bancos o do webPosto respondeu da última vez.
    home: Option<u16>,
}

impl Doors {
    pub fn new(place: PathBuf) -> Self {
        Self {
            place: Some(place),
            ..Self::default()
        }
    }

    pub fn told(&self) -> &[Opening] {
        &self.told
    }

    pub fn heard(&mut self, count: usize) {
        self.told.drain(..count.min(self.told.len()));
    }

    /// Uma ordem com senha entrou por aqui: este é o do webPosto.
    pub fn is_home(&mut self, port: u16) {
        self.home = Some(port);
    }

    /// Roda a ordem. Só `postgres`, sem senha, e quem chama garante que uma pessoa pediu.
    pub fn run(
        &mut self,
        station: &mut impl Station,
        found: &[Postgres],
        script: &Script,
        command_id: &str,
        clock: &dyn Fn() -> i64,
    ) -> Result<String, String> {
        let home = self.pick(station, found, script, command_id, clock)?;
        self.enter(station, &home, script, command_id, clock)
    }

    /// Em qual dos bancos entrar. Com um só, ele. Entrar em cada um é o único jeito de saber qual tem o
    /// banco pedido, e dois com o mesmo nome ninguém desempata sem senha.
    pub fn pick(
        &mut self,
        station: &mut impl Station,
        found: &[Postgres],
        script: &Script,
        command_id: &str,
        clock: &dyn Fn() -> i64,
    ) -> Result<Postgres, String> {
        if let [only] = found {
            return Ok(only.clone());
        }
        if let Some(home) = found.iter().find(|d| Some(d.port) == self.home) {
            return Ok(home.clone());
        }
        let ask = Script {
            sql: "SELECT 1;",
            rows: false,
            ..*script
        };
        let mut inside = vec![];
        let mut error = "Não achei o PostgreSQL neste computador.".to_owned();
        for one in found {
            match self.enter(station, one, &ask, command_id, clock) {
                Ok(_) => inside.push(one),
                Err(told) => error = told,
            }
        }
        match inside[..] {
            [one] => Ok(one.clone()),
            [] => Err(error),
            _ => Err(
                "Há dois PostgreSQL com este banco neste computador. Digite a senha do postgres."
                    .to_owned(),
            ),
        }
    }

    pub fn enter(
        &mut self,
        station: &mut impl Station,
        home: &Postgres,
        script: &Script,
        command_id: &str,
        clock: &dyn Fn() -> i64,
    ) -> Result<String, String> {
        if script.user != "postgres" || !script.password.is_empty() {
            return Err("Só o postgres, e sem senha, entra assim.".to_owned());
        }
        match look(&home.psql, home.port, script) {
            // Já entra: não há o que abrir.
            (Door::Open, _) => return database::run(&home.psql, home.port, script),
            (Door::Silent, error) => return Err(error),
            (Door::Shut, _) => {}
        }
        self.load();
        if self.ticket.is_some() {
            return Err(
                "O banco ainda está sendo fechado do conserto anterior. Espere um minuto."
                    .to_owned(),
            );
        }
        let ticket = prepare(home, script, command_id, clock())?;
        self.keep(ticket)?;
        let opened = self.open(station, script);
        let done = match opened {
            Ok(()) => self.work(station, home, script, clock),
            Err(error) => Err(error),
        };
        // Entrou, fechou; não entrou, fecha aqui.
        if self.ticket.is_some() {
            self.shut(station, clock);
        }
        done
    }

    /// Entra, fecha, e só então manda a ordem.
    fn work(
        &mut self,
        station: &mut impl Station,
        home: &Postgres,
        script: &Script,
        clock: &dyn Fn() -> i64,
    ) -> Result<String, String> {
        let start = Instant::now();
        loop {
            let mut inside = false;
            let done = database::run_inside(&home.psql, home.port, script, &mut || {
                inside = true;
                self.shut(station, clock);
            });
            match done {
                // O banco ainda não releu o arquivo, e a ordem nem foi mandada.
                Err(error) if !inside && database::refuses(&error) && start.elapsed() < SETTLES => {
                    std::thread::sleep(STEP);
                }
                Err(error) if !inside && database::refuses(&error) => {
                    return Err(
                        "Não deu para entrar sem a senha neste banco. Nada foi mudado. Digite a senha do postgres."
                            .to_owned(),
                    );
                }
                done => return done,
            }
        }
    }

    /// O bilhete vai para o disco antes de tudo.
    fn keep(&mut self, ticket: Ticket) -> Result<(), String> {
        let place = self
            .place
            .as_ref()
            .ok_or("Este computador não guarda o bilhete para fechar o banco depois.")?;
        serde_json::to_vec(&ticket)
            .map_err(std::io::Error::from)
            .and_then(|text| {
                let new = beside(place);
                write_down(&new, &text)?;
                std::fs::rename(&new, place)?;
                settle(place);
                Ok(())
            })
            .map_err(|e| format!("Nada foi mudado: não deu para guardar o bilhete. {e}"))?;
        self.ticket = Some(ticket);
        self.tries = 0;
        self.warned = None;
        Ok(())
    }

    /// Põe a linha e manda o banco reler.
    fn open(&mut self, station: &mut impl Station, script: &Script) -> Result<(), String> {
        let Some(ticket) = &self.ticket else {
            return Err("Sem bilhete não se abre o banco.".to_owned());
        };
        let bytes = read(&ticket.file)?;
        if digest(&bytes) != ticket.before {
            return Err("Alguém mudou o pg_hba.conf agora. Tente de novo.".to_owned());
        }
        let new = with_line(&bytes, database::name_of(script));
        put(station, &ticket.file, &new)
            .map_err(|e| format!("Não deu para abrir o pg_hba.conf. Nada foi mudado. {e}"))?;
        station.reload_database(&ticket.postgres())
    }

    /// Tira a linha, manda reler, e confirma que sem senha não entra mais. Só então o bilhete some.
    fn shut(&mut self, station: &mut impl Station, clock: &dyn Fn() -> i64) {
        let Some(ticket) = self.ticket.clone() else {
            return;
        };
        self.tries += 1;
        let clean = clean(station, &ticket.file);
        let home = ticket.postgres();
        let reloaded = station.reload_database(&home).is_ok();
        let ask = Script {
            sql: "SELECT 1;",
            user: "postgres",
            password: "",
            database: &ticket.database,
            rows: false,
        };
        let start = Instant::now();
        let door = loop {
            let (door, _) = look(&home.psql, home.port, &ask);
            if door != Door::Open || !(clean.is_ok() && reloaded) || start.elapsed() > SETTLES {
                break door;
            }
            std::thread::sleep(STEP);
        };
        if door == Door::Shut && clean.is_ok() {
            if let Some(place) = &self.place {
                // Ficou o bilhete: a próxima volta confere de novo, e não há o que fechar.
                std::fs::remove_file(place).ok();
            }
            self.ticket = None;
            self.next = None;
            let now = read(&ticket.file).map(|bytes| digest(&bytes));
            self.told.push(ticket.told(
                Some(clock()),
                now.map_or(true, |hash| {
                    !ticket.before.is_empty() && hash != ticket.before
                }),
            ));
        } else if self.may_warn() && (door == Door::Open || clean.is_err()) {
            self.warned = Some(self.tries);
            self.told.push(ticket.told(None, false));
        }
    }

    /// Na primeira vez, e depois de hora em hora: o alerta não pode sumir com o banco aberto.
    fn may_warn(&self) -> bool {
        self.warned.map_or(true, |at| self.tries - at >= WARN_AGAIN)
    }

    /// A cada volta, mesmo sem rede e sem registro: ficou algo aberto?
    pub fn watch(&mut self, station: &mut impl Station, now: Instant, clock: &dyn Fn() -> i64) {
        self.load();
        if self.ticket.is_none() {
            if self
                .scanned
                .is_some_and(|at| now.saturating_duration_since(at) < SCAN)
            {
                return;
            }
            self.scanned = Some(now);
            self.find_line(station, now, clock);
        }
        if self.ticket.is_none() || self.next.is_some_and(|at| now < at) {
            return;
        }
        self.shut(station, clock);
        let wait = if self.tries < HURRY {
            AGAIN
        } else {
            AGAIN_LATER
        };
        self.next = self.ticket.is_some().then(|| now + wait);
    }

    /// A linha sem bilhete: alguém restaurou uma cópia do arquivo, ou o disco perdeu o bilhete.
    fn find_line(&mut self, station: &mut impl Station, now: Instant, clock: &dyn Fn() -> i64) {
        let old = self
            .known
            .as_ref()
            .map_or(true, |(at, _)| now.saturating_duration_since(*at) >= LIST);
        if old {
            self.known = Some((now, station.databases()));
        }
        let Some((_, known)) = &self.known else {
            return;
        };
        let found = known.iter().find_map(|home| {
            let file = hba_file(home)?;
            let bytes = read(&file).ok()?;
            let database = database_in(&bytes)?;
            Some((home.clone(), file, database))
        });
        if let Some((home, file, database)) = found {
            let ticket = Ticket {
                command_id: None,
                file,
                before: String::new(),
                psql: home.psql,
                port: home.port,
                data: home.data,
                database,
                opened_at: clock(),
            };
            // Sem conseguir guardar, fecha do mesmo jeito: a linha é o bilhete.
            if self.keep(ticket.clone()).is_err() {
                self.ticket = Some(ticket);
            }
        }
    }

    fn load(&mut self) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        let text = self.place.as_ref().and_then(|p| std::fs::read(p).ok());
        self.ticket = text.and_then(|text| serde_json::from_slice(&text).ok());
    }
}

impl Ticket {
    fn postgres(&self) -> Postgres {
        Postgres {
            psql: self.psql.clone(),
            port: self.port,
            data: self.data.clone(),
        }
    }

    fn told(&self, closed_at: Option<i64>, changed: bool) -> Opening {
        Opening {
            command_id: self.command_id.clone(),
            opened_at: self.opened_at,
            closed_at,
            changed,
        }
    }
}

fn prepare(
    home: &Postgres,
    script: &Script,
    command_id: &str,
    opened_at: i64,
) -> Result<Ticket, String> {
    let database = database::name_of(script);
    if !database.is_ascii() {
        return Err("O nome deste banco tem acento. Digite a senha do postgres.".to_owned());
    }
    let file = hba_file(home).ok_or("Não achei o pg_hba.conf deste banco.")?;
    let bytes = read(&file)?;
    // Uma marca no começo, ou outro alfabeto: a linha nova estragaria a primeira.
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) || bytes.contains(&0) {
        return Err(
            "O pg_hba.conf deste banco está num formato diferente. Digite a senha do postgres."
                .to_owned(),
        );
    }
    Ok(Ticket {
        command_id: Some(command_id.to_owned()),
        before: digest(&bytes),
        file,
        psql: home.psql.clone(),
        port: home.port,
        data: home.data.clone(),
        database: database.to_owned(),
        opened_at,
    })
}

/// Sem senha, entra?
fn look(psql: &Path, port: u16, script: &Script) -> (Door, String) {
    match database::knock(psql, port, script) {
        Ok(()) => (Door::Open, String::new()),
        Err(error) if database::refuses(&error) => (Door::Shut, error),
        // Passou da porta, e o banco é que não existe: está aberta.
        Err(error) if database::is_other(&error) => (Door::Open, error),
        Err(error) => (Door::Silent, error),
    }
}

/// O `hba_file` do `postgresql.conf` ou, sem ele, o da pasta de dados.
fn hba_file(home: &Postgres) -> Option<PathBuf> {
    let data = home.data.as_ref()?;
    let told = ["postgresql.auto.conf", "postgresql.conf"]
        .iter()
        .find_map(|name| {
            let config = std::fs::read(data.join(name)).ok()?;
            database::setting(&String::from_utf8_lossy(&config), "hba_file")
        });
    let file = data.join(told.as_deref().unwrap_or("pg_hba.conf"));
    file.is_file().then_some(file)
}

fn read(file: &Path) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    if size > MAX_BYTES {
        return Err("O pg_hba.conf é grande demais.".to_owned());
    }
    std::fs::read(file).map_err(|e| e.to_string())
}

fn digest(bytes: &[u8]) -> String {
    let hash = ring::digest::digest(&ring::digest::SHA256, bytes);
    hash.as_ref().iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// A nossa linha primeiro, que no PostgreSQL vale a primeira que servir. O resto, byte a byte.
fn with_line(bytes: &[u8], database: &str) -> Vec<u8> {
    let crlf = bytes
        .iter()
        .position(|b| *b == b'\n')
        .is_some_and(|at| at > 0 && bytes[at - 1] == b'\r');
    let end = if crlf { "\r\n" } else { "\n" };
    // Entre aspas, `all` ou `replication` seriam só o nome de um banco.
    let line = format!("host \"{database}\" postgres 127.0.0.1/32 trust {MARK}{end}");
    [line.as_bytes(), bytes].concat()
}

fn is_ours(line: &[u8]) -> bool {
    line.starts_with(b"host ") && line.windows(MARK.len()).any(|part| part == MARK.as_bytes())
}

/// O arquivo sem a nossa linha, esteja onde estiver. `None`: não há o que tirar.
fn without_line(bytes: &[u8]) -> Option<Vec<u8>> {
    let lines = || bytes.split_inclusive(|b| *b == b'\n');
    lines().any(is_ours).then(|| {
        lines()
            .filter(|line| !is_ours(line))
            .collect::<Vec<_>>()
            .concat()
    })
}

fn database_in(bytes: &[u8]) -> Option<String> {
    let line = bytes.split(|b| *b == b'\n').find(|line| is_ours(line))?;
    let text = String::from_utf8_lossy(line);
    text.split('"').nth(1).map(str::to_owned)
}

/// Tira só a nossa linha do arquivo de agora: o que outra pessoa mudou no meio fica.
fn clean(station: &mut impl Station, file: &Path) -> Result<(), String> {
    let mut error = String::new();
    for _ in 0..5 {
        let Some(new) = without_line(&read(file)?) else {
            std::fs::remove_file(beside(file)).ok();
            return Ok(());
        };
        if let Err(told) = put(station, file, &new) {
            error = told;
            std::thread::sleep(STEP);
        }
    }
    match without_line(&read(file)?) {
        None => Ok(()),
        Some(_) => Err(error),
    }
}

/// Grava ao lado e troca de uma vez: a queda no meio deixa o de antes ou o novo, nunca metade.
fn put(station: &mut impl Station, file: &Path, bytes: &[u8]) -> Result<(), String> {
    let new = beside(file);
    write_down(&new, bytes)
        .and_then(|()| station.replace_file(&new, file))
        .map_err(|e| {
            std::fs::remove_file(&new).ok();
            e.to_string()
        })?;
    settle(file);
    Ok(())
}

fn beside(file: &Path) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(".ao-lado");
    file.with_file_name(name)
}

fn write_down(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut new = File::create(file)?;
    new.write_all(bytes)?;
    // Até o disco: sem isto, a queda de luz deixaria o nome certo com o conteúdo vazio.
    new.sync_all()
}

/// A troca do nome também precisa chegar ao disco. No Windows, o próprio NTFS a registra.
fn settle(file: &Path) {
    if cfg!(unix) {
        if let Some(folder) = file.parent().and_then(|p| File::open(p).ok()) {
            folder.sync_all().ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linha_entra_primeiro_e_sai_sem_deixar_rastro() {
        // Posto São José em Windows-1252, com o fim de linha do Windows, e sem fim na última.
        for old in [
            &b"# S\xE3o Jos\xE9\r\nhost all all 127.0.0.1/32 md5\r\n"[..],
            b"local all all trust\nhost all all ::1/128 md5",
            b"",
        ] {
            let new = with_line(old, "posto");
            assert!(new.starts_with(b"host \"posto\" postgres 127.0.0.1/32 trust # Ao Lado"));
            assert_eq!(new.contains(&b'\r'), old.contains(&b'\r'));
            assert_eq!(database_in(&new).as_deref(), Some("posto"));
            assert_eq!(without_line(&new).unwrap(), old);
            assert_eq!(without_line(old), None);
        }
    }

    #[test]
    fn a_linha_de_outra_pessoa_fica() {
        let opened = with_line(b"host all all 127.0.0.1/32 md5\n", "posto");
        let edited = [&b"host all joao 10.0.0.5/32 md5\n"[..], &opened].concat();
        assert_eq!(
            without_line(&edited).unwrap(),
            b"host all joao 10.0.0.5/32 md5\nhost all all 127.0.0.1/32 md5\n"
        );
        let comment = format!("{MARK}\n");
        assert_eq!(without_line(comment.as_bytes()), None, "só um comentário");
    }

    #[test]
    fn acha_o_arquivo_que_o_banco_usa() {
        let data = std::env::temp_dir().join(format!("ao-lado-hba-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let home = Postgres {
            psql: PathBuf::new(),
            port: 1,
            data: Some(data.clone()),
        };
        assert_eq!(hba_file(&home), None);
        std::fs::write(data.join("pg_hba.conf"), "").unwrap();
        std::fs::write(data.join("outro.conf"), "").unwrap();
        std::fs::write(
            data.join("postgresql.conf"),
            "#hba_file = 'nao.conf'\nport = 1\n",
        )
        .unwrap();
        assert_eq!(hba_file(&home), Some(data.join("pg_hba.conf")));
        std::fs::write(data.join("postgresql.conf"), "hba_file = 'outro.conf' # x").unwrap();
        assert_eq!(hba_file(&home), Some(data.join("outro.conf")));
        std::fs::remove_dir_all(&data).unwrap();
    }

    /// Com `AO_LADO_DOOR`, contra um PostgreSQL de verdade em contêiner: `nome|porta|dados|psql`.
    #[cfg(unix)]
    mod real {
        use super::*;
        use crate::{
            pay::{Antivirus, Firewall, Listener},
            station::{Part, Service, State},
        };
        use std::process::{Command, Stdio};

        /// Em que passo o processo morre, sem tempo para nada.
        #[derive(Clone, Copy, PartialEq)]
        struct Dies {
            replace: bool,
            time: usize,
            before: bool,
        }
        struct Lab {
            container: String,
            home: Vec<Postgres>,
            dies: Option<Dies>,
            calls: [usize; 2],
            stuck: bool,
        }
        impl Lab {
            fn step(&mut self, replace: bool, before: bool) {
                let calls = &mut self.calls[usize::from(replace)];
                *calls += usize::from(before);
                let now = Dies {
                    replace,
                    time: *calls,
                    before,
                };
                if self.dies == Some(now) {
                    std::process::abort();
                }
            }
        }
        impl Station for Lab {
            fn databases(&mut self) -> Vec<Postgres> {
                self.home.clone()
            }
            fn reload_database(&mut self, _: &Postgres) -> Result<(), String> {
                self.step(false, true);
                docker(&["kill", "-s", "HUP", &self.container]);
                std::thread::sleep(Duration::from_millis(50));
                self.step(false, false);
                Ok(())
            }
            fn replace_file(&mut self, new: &Path, file: &Path) -> std::io::Result<()> {
                self.step(true, true);
                if self.stuck && self.calls[1] > 1 {
                    return Err(std::io::ErrorKind::PermissionDenied.into());
                }
                std::fs::set_permissions(new, std::fs::metadata(file)?.permissions())?;
                std::fs::rename(new, file)?;
                self.step(true, false);
                Ok(())
            }
            fn root(&self) -> Option<PathBuf> {
                None
            }
            fn service(&mut self, _: &Part) -> Service {
                Service {
                    state: State::Missing,
                    automatic: false,
                }
            }
            fn start(&mut self, _: &Part) -> Result<(), String> {
                Ok(())
            }
            fn kill(&mut self, _: &Part) -> Result<(), String> {
                Ok(())
            }
            fn updating(&mut self) -> bool {
                false
            }
            fn program(&mut self, _: &Part) -> Option<PathBuf> {
                None
            }
            fn file_version(&self, _: &Path) -> Option<String> {
                None
            }
            fn listener(&mut self, _: u16) -> Option<Listener> {
                None
            }
            fn end_process(&mut self, _: u32) -> Result<(), String> {
                Ok(())
            }
            fn firewall(&mut self) -> Firewall {
                Firewall::default()
            }
            fn open_port(&mut self, _: u16) -> Result<(), String> {
                Ok(())
            }
            fn antivirus(&mut self) -> Antivirus {
                Antivirus::default()
            }
            fn trust_services(&mut self) -> Result<(), String> {
                Ok(())
            }
        }

        fn docker(args: &[&str]) -> String {
            let done = Command::new("docker").args(args).output().unwrap();
            String::from_utf8_lossy(&[done.stdout, done.stderr].concat()).into_owned()
        }
        fn lab() -> Option<Lab> {
            let told = std::env::var("AO_LADO_DOOR").ok()?;
            let parts: Vec<_> = told.split('|').collect();
            Some(Lab {
                container: parts[0].to_owned(),
                home: vec![Postgres {
                    psql: PathBuf::from(parts[3]),
                    port: parts[1].parse().unwrap(),
                    data: Some(PathBuf::from(parts[2])),
                }],
                dies: None,
                calls: [0; 2],
                stuck: false,
            })
        }
        impl Lab {
            fn file(&self) -> PathBuf {
                self.home[0].data.as_ref().unwrap().join("pg_hba.conf")
            }
            fn place(&self) -> PathBuf {
                let data = self.home[0].data.as_ref().unwrap();
                data.with_file_name("banco-aberto.json")
            }
            /// Outra conexão, direto no contêiner.
            fn psql(&self, host: &str, user: &str, database: &str) -> String {
                let port = self.home[0].port.to_string();
                docker(&[
                    "exec",
                    &self.container,
                    "psql",
                    "-w",
                    "-h",
                    host,
                    "-p",
                    &port,
                    "-U",
                    user,
                    "-d",
                    database,
                    "-Atc",
                    "SELECT 'entrou'",
                ])
            }
            fn is_shut(&self) -> bool {
                !self
                    .psql("127.0.0.1", "postgres", "posto")
                    .contains("entrou")
            }
            fn alive(&self) {
                let port = self.home[0].port.to_string();
                let ask = [
                    "exec",
                    &self.container,
                    "pg_isready",
                    "-h",
                    "127.0.0.1",
                    "-p",
                    &port,
                ];
                while !docker(&ask).contains("accepting") {
                    std::thread::sleep(STEP);
                }
            }
        }
        fn script(sql: &str) -> Script<'_> {
            Script {
                sql,
                user: "postgres",
                password: "",
                database: "posto",
                rows: true,
            }
        }
        const NOW: &dyn Fn() -> i64 = &|| 7;

        #[test]
        fn abre_so_para_entrar_e_fecha_antes_da_ordem() {
            let Some(mut lab) = lab() else { return };
            lab.alive();
            let before = std::fs::read(lab.file()).unwrap();
            assert!(lab.is_shut(), "o banco de prova precisa pedir senha");
            // Quem já estava dentro, pelo lado de dentro do contêiner.
            let mut old = Command::new("docker")
                .args(["exec", "-i", "-e", "PGPASSWORD=segredo", &lab.container])
                .args([
                    "psql",
                    "-h",
                    "127.0.0.1",
                    "-p",
                    &lab.home[0].port.to_string(),
                ])
                .args(["-U", "suporte", "-d", "posto", "-At"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut ask = old.stdin.take().unwrap();
            ask.write_all(b"SELECT 'antes';\n").unwrap();
            ask.flush().unwrap();
            std::thread::sleep(Duration::from_secs(1));

            let mut doors = Doors::new(lab.place());
            let home = lab.home.clone();
            // A ordem olha de dentro: o arquivo já voltou ao que era quando ela começa.
            let saw = doors
                .run(
                    &mut lab,
                    &home,
                    &script(
                        "SET TRANSACTION ISOLATION LEVEL SERIALIZABLE;\nCREATE TABLE IF NOT EXISTS prova(x int);\n\
                         SELECT current_user AS quem, position('Ao Lado'::bytea in pg_read_binary_file('pg_hba.conf')) > 0 AS aberto;",
                    ),
                    "c1",
                    NOW,
                )
                .unwrap();
            assert!(saw.contains("postgres\u{1f}f"), "{saw}");
            assert!(
                !saw.contains("BEGIN"),
                "a pergunta é nossa, e não da ordem: {saw}"
            );
            assert_eq!(std::fs::read(lab.file()).unwrap(), before);
            assert!(!lab.place().exists() && lab.is_shut());
            let told = Opening {
                command_id: Some("c1".into()),
                opened_at: 7,
                closed_at: Some(7),
                changed: false,
            };
            assert_eq!(doors.told(), [told.clone()]);

            // Erro na ordem fecha igual, e não deixa metade.
            let wrong = script("CREATE TABLE metade(x int); SELECT nada FROM nenhuma;");
            let error = doors.run(&mut lab, &home, &wrong, "c1", NOW).unwrap_err();
            assert!(error.contains("nenhuma"), "{error}");
            let half = script("SELECT count(*) FROM pg_class WHERE relname = 'metade'");
            let count = doors.run(&mut lab, &home, &half, "c1", NOW).unwrap();
            assert!(count.contains("count\u{1e}0"), "{count}");
            assert_eq!(std::fs::read(lab.file()).unwrap(), before);
            assert!(lab.is_shut());

            // Dois PostgreSQL no computador: fica com o que tem o banco.
            let dead = Postgres {
                port: 1,
                ..home[0].clone()
            };
            let two = [dead, home[0].clone()];
            let one = script("SELECT 1 AS certo");
            assert!(doors.run(&mut lab, &two, &one, "c1", NOW).is_ok());
            let same = [home[0].clone(), home[0].clone()];
            let error = doors.run(&mut lab, &same, &one, "c1", NOW).unwrap_err();
            assert!(error.contains("Há dois PostgreSQL"), "{error}");
            doors.is_home(home[0].port);
            assert!(doors.run(&mut lab, &same, &one, "c1", NOW).is_ok());

            // Com senha, ou outro usuário, nem tenta.
            for (user, password) in [("postgres", "x"), ("suporte", "")] {
                let other = Script {
                    user,
                    password,
                    ..script("SELECT 1")
                };
                assert!(doors.run(&mut lab, &home, &other, "c1", NOW).is_err());
            }
            assert!(lab.is_shut());

            // Banco que não existe também fecha.
            let other = Script {
                database: "nenhum",
                ..script("SELECT 1")
            };
            assert!(doors.run(&mut lab, &home, &other, "c1", NOW).is_err());
            assert_eq!(std::fs::read(lab.file()).unwrap(), before);

            ask.write_all(b"SELECT 'depois';\n").unwrap();
            drop(ask);
            let heard = old.wait_with_output().unwrap();
            assert_eq!(String::from_utf8_lossy(&heard.stdout), "antes\ndepois\n");
        }

        #[test]
        fn so_o_postgres_so_daqui_e_so_neste_banco() {
            let Some(mut lab) = lab() else { return };
            lab.alive();
            let before = std::fs::read(lab.file()).unwrap();
            let home = lab.home[0].clone();
            let mut doors = Doors::new(lab.place());
            doors
                .keep(prepare(&home, &script(""), "c2", 7).unwrap())
                .unwrap();
            doors.open(&mut lab, &script("")).unwrap();
            std::thread::sleep(Duration::from_secs(1));
            assert!(!lab.is_shut());
            let ip = docker(&["exec", &lab.container, "hostname", "-i"]);
            let ip = ip.trim();
            for (host, user, database) in [
                (ip, "postgres", "posto"),
                ("127.0.0.1", "suporte", "posto"),
                ("127.0.0.1", "postgres", "postgres"),
            ] {
                let told = lab.psql(host, user, database);
                assert!(!told.contains("entrou"), "{host} {user} {database}: {told}");
            }
            // Alguém edita no meio: fica o dela, sai a nossa.
            let now = std::fs::read(lab.file()).unwrap();
            let extra = b"host all joao 10.0.0.5/32 md5\n";
            std::fs::write(lab.file(), [&now[..], extra].concat()).unwrap();
            doors.shut(&mut lab, NOW);
            assert_eq!(
                std::fs::read(lab.file()).unwrap(),
                [&before[..], extra].concat()
            );
            assert!(lab.is_shut() && doors.told()[0].changed);
            std::fs::write(lab.file(), &before).unwrap();

            // A linha sem bilhete, de uma cópia que alguém restaurou.
            std::fs::write(lab.file(), with_line(&before, "posto")).unwrap();
            docker(&["kill", "-s", "HUP", &lab.container]);
            let mut later = Doors::new(lab.place());
            later.watch(&mut lab, Instant::now(), NOW);
            assert_eq!(std::fs::read(lab.file()).unwrap(), before);
            assert!(lab.is_shut() && later.told()[0].command_id.is_none());

            // Sem conseguir gravar, avisa que ficou aberto, uma vez, e continua tentando.
            lab.stuck = true;
            lab.calls = [0; 2];
            let mut doors = Doors::new(lab.place());
            let homes = lab.home.clone();
            doors
                .run(&mut lab, &homes, &script("SELECT 1"), "c3", NOW)
                .unwrap();
            let start = Instant::now();
            doors.watch(&mut lab, start, NOW);
            assert_eq!(doors.told().len(), 1);
            assert_eq!(doors.told()[0].closed_at, None);
            let again = doors.run(&mut lab, &homes, &script("SELECT 1"), "c4", NOW);
            assert!(!lab.is_shut() && lab.place().exists());
            drop(again);
            lab.stuck = false;
            doors.watch(&mut lab, start + AGAIN_LATER, NOW);
            assert_eq!(doors.told()[1].closed_at, Some(7));
            assert!(lab.is_shut() && !lab.place().exists());
            assert_eq!(std::fs::read(lab.file()).unwrap(), before);
        }

        const POINTS: [(&str, Dies); 6] = [
            ("depois do bilhete", dies(true, 1, true)),
            ("depois de gravar", dies(true, 1, false)),
            ("depois do reload", dies(false, 1, false)),
            ("antes de tirar", dies(true, 2, true)),
            ("depois de tirar", dies(true, 2, false)),
            ("antes de confirmar", dies(false, 2, false)),
        ];
        const fn dies(replace: bool, time: usize, before: bool) -> Dies {
            Dies {
                replace,
                time,
                before,
            }
        }

        /// O processo que morre: só roda quando o teste de baixo o chama.
        #[test]
        fn morre_no_ponto_pedido() {
            let Ok(point) = std::env::var("AO_LADO_DIES") else {
                return;
            };
            let mut lab = lab().unwrap();
            lab.dies = Some(POINTS[point.parse::<usize>().unwrap()].1);
            let mut doors = Doors::new(lab.place());
            let home = lab.home.clone();
            let _ = doors.run(&mut lab, &home, &script("SELECT 1"), "c5", NOW);
            unreachable!("era para ter morrido");
        }

        #[test]
        fn quem_morre_no_meio_deixa_o_banco_fechado_ao_voltar() {
            let Some(mut lab) = lab() else { return };
            lab.alive();
            let before = std::fs::read(lab.file()).unwrap();
            for (i, (name, _)) in POINTS.iter().enumerate() {
                // Só o programa morre; e a luz acaba, e o banco sobe antes dele.
                for outage in [false, true] {
                    let done = Command::new(std::env::current_exe().unwrap())
                        .args(["door::tests::real::morre_no_ponto_pedido", "--exact"])
                        .env("AO_LADO_DIES", i.to_string())
                        .output()
                        .unwrap();
                    use std::os::unix::process::ExitStatusExt;
                    assert!(done.status.signal().is_some(), "{name}: não morreu");
                    assert!(lab.place().exists(), "{name}: sem bilhete");
                    if outage {
                        docker(&["restart", "-t", "0", &lab.container]);
                        lab.alive();
                    }
                    let mut doors = Doors::new(lab.place());
                    doors.watch(&mut lab, Instant::now(), NOW);
                    assert_eq!(std::fs::read(lab.file()).unwrap(), before, "{name}");
                    assert!(lab.is_shut(), "{name}, {outage}");
                    assert!(!lab.place().exists(), "{name}, {outage}");
                    assert_eq!(doors.told()[0].command_id.as_deref(), Some("c5"));
                    assert!(doors.told()[0].closed_at.is_some(), "{name}");
                }
            }
            // O banco desligado: limpa o arquivo já, e só dá por fechado quando ele responder.
            let mut doors = Doors::new(lab.place());
            doors
                .keep(prepare(&lab.home[0].clone(), &script(""), "c6", 7).unwrap())
                .unwrap();
            doors.open(&mut lab, &script("")).unwrap();
            docker(&["stop", "-t", "1", &lab.container]);
            let start = Instant::now();
            doors.watch(&mut lab, start, NOW);
            assert_eq!(std::fs::read(lab.file()).unwrap(), before);
            assert!(lab.place().exists() && doors.told().is_empty());
            docker(&["start", &lab.container]);
            lab.alive();
            doors.watch(&mut lab, start + AGAIN, NOW);
            assert!(lab.is_shut() && !lab.place().exists());
        }
    }

    /// Num Windows de verdade, com o PostgreSQL como serviço: `AO_LADO_WIN=serviço|porta|dados|psql`.
    /// A senha do `postgres` e do `suporte` de prova é `segredo`.
    #[cfg(windows)]
    mod windows {
        use super::*;
        use crate::{
            door_windows,
            pay::{Antivirus, Firewall, Listener},
            station::{Part, Service, State},
        };
        use std::{
            os::windows::fs::OpenOptionsExt,
            process::{Command, Stdio},
            thread::JoinHandle,
        };

        struct Lab {
            service: String,
            home: Postgres,
            /// Morre logo depois desta troca de arquivo.
            dies: Option<usize>,
            /// Outro programa abre o arquivo logo depois de a linha entrar, e o solta mais tarde.
            held: Option<Duration>,
            holder: Option<JoinHandle<()>>,
            replaced: Vec<Instant>,
            reloads: Vec<bool>,
        }
        impl Station for Lab {
            fn databases(&mut self) -> Vec<Postgres> {
                vec![self.home.clone()]
            }
            fn reload_database(&mut self, home: &Postgres) -> Result<(), String> {
                let done = door_windows::reload_database(home);
                self.reloads.push(done.is_ok());
                done
            }
            fn replace_file(&mut self, new: &Path, file: &Path) -> std::io::Result<()> {
                door_windows::replace_file(new, file)?;
                self.replaced.push(Instant::now());
                if self.dies == Some(self.replaced.len()) {
                    std::process::abort();
                }
                if let Some(time) = self.held.take() {
                    let handle = hold(file);
                    self.holder = Some(std::thread::spawn(move || {
                        std::thread::sleep(time);
                        drop(handle);
                    }));
                }
                Ok(())
            }
            fn root(&self) -> Option<PathBuf> {
                None
            }
            fn service(&mut self, _: &Part) -> Service {
                Service {
                    state: State::Missing,
                    automatic: false,
                }
            }
            fn start(&mut self, _: &Part) -> Result<(), String> {
                Ok(())
            }
            fn kill(&mut self, _: &Part) -> Result<(), String> {
                Ok(())
            }
            fn updating(&mut self) -> bool {
                false
            }
            fn program(&mut self, _: &Part) -> Option<PathBuf> {
                None
            }
            fn file_version(&self, _: &Path) -> Option<String> {
                None
            }
            fn listener(&mut self, _: u16) -> Option<Listener> {
                None
            }
            fn end_process(&mut self, _: u32) -> Result<(), String> {
                Ok(())
            }
            fn firewall(&mut self) -> Firewall {
                Firewall::default()
            }
            fn open_port(&mut self, _: u16) -> Result<(), String> {
                Ok(())
            }
            fn antivirus(&mut self) -> Antivirus {
                Antivirus::default()
            }
            fn trust_services(&mut self) -> Result<(), String> {
                Ok(())
            }
        }

        /// Aberto para ler, sem deixar trocar: como faz um editor que segura o arquivo.
        fn hold(file: &Path) -> File {
            const READ_AND_WRITE: u32 = 1 | 2;
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(READ_AND_WRITE)
                .open(file)
                .unwrap()
        }
        fn powershell(script: &str) -> String {
            let done = Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                // O do PowerShell 7, que chamou o teste, não serve ao que vem no Windows.
                .env_remove("PSModulePath")
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
            String::from_utf8_lossy(&done.stdout).trim().to_owned()
        }
        fn lab() -> Option<Lab> {
            let told = std::env::var("AO_LADO_WIN").ok()?;
            let parts: Vec<_> = told.split('|').collect();
            Some(Lab {
                service: parts[0].to_owned(),
                home: Postgres {
                    psql: PathBuf::from(parts[3]),
                    port: parts[1].parse().unwrap(),
                    data: Some(PathBuf::from(parts[2])),
                },
                dies: None,
                held: None,
                holder: None,
                replaced: vec![],
                reloads: vec![],
            })
        }
        impl Lab {
            fn file(&self) -> PathBuf {
                self.home.data.as_ref().unwrap().join("pg_hba.conf")
            }
            fn bytes(&self) -> Vec<u8> {
                std::fs::read(self.file()).unwrap()
            }
            /// Dono, grupo e permissões.
            fn acl(&self) -> String {
                powershell(&format!("(Get-Acl '{}').Sddl", self.file().display()))
            }
            fn command(&self, host: &str, user: &str, database: &str, password: &str) -> Command {
                let mut psql = Command::new(&self.home.psql);
                psql.args(["-X", "-w", "-A", "-t", "-h", host, "-p"])
                    .arg(self.home.port.to_string())
                    .args(["-U", user, "-d", database])
                    .env("PGPASSWORD", password)
                    .env("PGCONNECT_TIMEOUT", "10");
                psql
            }
            fn ask(
                &self,
                host: &str,
                user: &str,
                database: &str,
                password: &str,
                sql: &str,
            ) -> String {
                let mut psql = self.command(host, user, database, password);
                let done = psql.args(["-c", sql]).output().unwrap();
                String::from_utf8_lossy(&[done.stdout, done.stderr].concat())
                    .trim()
                    .to_owned()
            }
            fn is_shut(&self) -> bool {
                self.ask("127.0.0.1", "postgres", "posto", "", "SELECT 'entrou'") != "entrou"
            }
            fn loaded_at(&self) -> String {
                let sql = "SELECT extract(epoch FROM pg_conf_load_time())";
                self.ask("127.0.0.1", "postgres", "posto", "segredo", sql)
            }
            fn restart(&self) {
                powershell(&format!("Restart-Service -Force '{}'", self.service));
                let start = Instant::now();
                while self.ask("127.0.0.1", "suporte", "posto", "segredo", "SELECT 7") != "7" {
                    assert!(
                        start.elapsed() < Duration::from_secs(60),
                        "o banco não voltou"
                    );
                    std::thread::sleep(STEP);
                }
            }
        }
        fn place(name: &str) -> PathBuf {
            std::env::temp_dir().join(format!("banco-aberto-{name}.json"))
        }
        fn script(sql: &str) -> Script<'_> {
            Script {
                sql,
                user: "postgres",
                password: "",
                database: "posto",
                rows: true,
            }
        }
        const NOW: &dyn Fn() -> i64 = &|| 7;

        #[test]
        fn a_conserta_e_deixa_tudo_como_era() {
            let Some(mut lab) = lab() else { return };
            let (before, acl, home) = (lab.bytes(), lab.acl(), [lab.home.clone()]);
            assert!(before.windows(2).any(|two| two == b"\r\n"));
            assert!(lab.is_shut(), "o banco de prova precisa pedir senha");
            let mut old = lab
                .command("127.0.0.1", "suporte", "posto", "segredo")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut input = old.stdin.take().unwrap();
            input.write_all(b"SELECT 'antes';\n").unwrap();
            input.flush().unwrap();
            std::thread::sleep(Duration::from_secs(1));

            let mut doors = Doors::new(place("a"));
            let loaded = lab.loaded_at();
            let fix = script(
                "CREATE TABLE IF NOT EXISTS prova(x int);\n\
                 SELECT current_user AS quem, position('Ao Lado'::bytea in pg_read_binary_file('pg_hba.conf')) > 0 AS aberto;",
            );
            let saw = doors.run(&mut lab, &home, &fix, "c1", NOW).unwrap();
            assert!(saw.contains("postgres\u{1f}f"), "{saw}");
            assert!(
                !saw.contains("BEGIN"),
                "a pergunta é nossa, e não da ordem: {saw}"
            );
            assert_eq!(
                lab.reloads,
                [true, true],
                "o pg_ctl precisa funcionar na ida e na volta"
            );
            assert_ne!(lab.loaded_at(), loaded, "o banco não releu");
            assert_eq!(lab.bytes(), before);
            assert_eq!(lab.acl(), acl, "dono ou permissão mudou");
            assert!(lab.is_shut() && !place("a").exists());
            assert!(doors.told()[0].closed_at.is_some() && !doors.told()[0].changed);

            let wrong = script("CREATE TABLE metade(x int); SELECT nada FROM nenhuma;");
            let error = doors.run(&mut lab, &home, &wrong, "c1", NOW).unwrap_err();
            assert!(error.contains("nenhuma"), "{error}");
            let count = "SELECT count(*) FROM pg_class WHERE relname = 'metade'";
            assert_eq!(
                lab.ask("127.0.0.1", "postgres", "posto", "segredo", count),
                "0"
            );
            assert_eq!((lab.bytes(), lab.acl()), (before.clone(), acl.clone()));
            assert!(lab.is_shut());

            input.write_all(b"SELECT 'depois';\n").unwrap();
            drop(input);
            let heard = old.wait_with_output().unwrap();
            let heard = String::from_utf8_lossy(&heard.stdout).replace('\r', "");
            assert_eq!(heard, "antes\ndepois\n", "a conexão antiga caiu");

            // O serviço do banco, com a conta dele, ainda lê o arquivo.
            lab.restart();
            assert!(lab.is_shut());
        }

        #[test]
        fn b_os_outros_continuam_barrados_com_a_linha_no_arquivo() {
            let Some(mut lab) = lab() else { return };
            let before = lab.bytes();
            let mut doors = Doors::new(place("b"));
            doors
                .keep(prepare(&lab.home.clone(), &script(""), "c2", 7).unwrap())
                .unwrap();
            doors.open(&mut lab, &script("")).unwrap();
            std::thread::sleep(Duration::from_secs(1));
            assert!(!lab.is_shut());
            let ip = powershell(
                "(Get-NetIPAddress -AddressFamily IPv4 | ? { $_.IPAddress -notmatch '^(127|169)\\.' } | select -First 1).IPAddress",
            );
            let same = lab.ask(&ip, "suporte", "posto", "segredo", "SELECT 7");
            assert_eq!(same, "7", "a prova só vale se o banco atende neste IP");
            for (host, user, database) in [
                (&*ip, "postgres", "posto"),
                ("127.0.0.1", "suporte", "posto"),
                ("127.0.0.1", "postgres", "postgres"),
            ] {
                let told = lab.ask(host, user, database, "", "SELECT 'entrou'");
                assert_ne!(told, "entrou", "{user} {database}");
            }
            doors.shut(&mut lab, NOW);
            assert!(lab.is_shut());
            assert_eq!(lab.bytes(), before);
        }

        #[test]
        fn c_o_processo_que_morre() {
            let Ok(time) = std::env::var("AO_LADO_DIES") else {
                return;
            };
            let mut lab = lab().unwrap();
            lab.dies = Some(time.parse().unwrap());
            let home = [lab.home.clone()];
            let mut doors = Doors::new(place("d"));
            let _ = doors.run(&mut lab, &home, &script("SELECT 1"), "c3", NOW);
            unreachable!("era para ter morrido");
        }

        #[test]
        fn d_quem_morre_com_a_linha_no_arquivo_fecha_ao_voltar() {
            let Some(mut lab) = lab() else { return };
            let (before, acl) = (lab.bytes(), lab.acl());
            for restarts in [false, true] {
                let done = Command::new(std::env::current_exe().unwrap())
                    .args(["door::tests::windows::c_o_processo_que_morre", "--exact"])
                    .env("AO_LADO_DIES", "1")
                    .output()
                    .unwrap();
                assert!(!done.status.success());
                assert!(place("d").exists() && lab.bytes() != before);
                if restarts {
                    lab.restart();
                }
                assert!(!lab.is_shut(), "a prova só vale se ficou aberto");
                let mut doors = Doors::new(place("d"));
                doors.watch(&mut lab, Instant::now(), NOW);
                assert_eq!((lab.bytes(), lab.acl()), (before.clone(), acl.clone()));
                assert!(lab.is_shut() && !place("d").exists());
                assert_eq!(doors.told()[0].command_id.as_deref(), Some("c3"));
            }
        }

        #[test]
        fn e_o_arquivo_preso_por_outro_programa() {
            let Some(mut lab) = lab() else { return };
            let (before, acl, home) = (lab.bytes(), lab.acl(), [lab.home.clone()]);
            // Preso antes: não abre, e nada muda.
            let handle = hold(&lab.file());
            let mut doors = Doors::new(place("e"));
            let error = doors
                .run(&mut lab, &home, &script("SELECT 1"), "c4", NOW)
                .unwrap_err();
            println!("PRESO ANTES: {error}");
            assert!(error.contains("Nada foi mudado"), "{error}");
            drop(handle);
            doors.watch(&mut lab, Instant::now(), NOW);
            assert_eq!(lab.bytes(), before);
            assert!(lab.is_shut() && !place("e").exists());

            // Preso por um instante, com a linha dentro: insiste, e fecha na mesma vez.
            lab.held = Some(Duration::from_millis(500));
            let mut doors = Doors::new(place("e"));
            doors
                .run(&mut lab, &home, &script("SELECT 1"), "c5", NOW)
                .unwrap();
            assert!(doors.told()[0].closed_at.is_some());
            assert_eq!(lab.bytes(), before);

            // Preso por mais tempo: a ordem roda, avisa que ficou aberto, e fecha quando soltam.
            lab.held = Some(Duration::from_secs(20));
            let mut doors = Doors::new(place("e"));
            let ran = doors.run(&mut lab, &home, &script("SELECT 1"), "c6", NOW);
            println!("PRESO DEPOIS: {ran:?}");
            assert_eq!(doors.told()[0].closed_at, None);
            assert!(!lab.is_shut() && place("e").exists());
            lab.holder.take().unwrap().join().unwrap();
            doors.watch(&mut lab, Instant::now() + AGAIN_LATER, NOW);
            assert!(doors.told()[1].closed_at.is_some());
            assert_eq!((lab.bytes(), lab.acl()), (before, acl));
            assert!(lab.is_shut() && !place("e").exists());
        }

        #[test]
        fn f_quanto_tempo_a_linha_fica_no_arquivo() {
            let Some(mut lab) = lab() else { return };
            let home = [lab.home.clone()];
            let (mut open, mut whole) = (vec![], vec![]);
            for _ in 0..15 {
                lab.replaced.clear();
                let start = Instant::now();
                let mut doors = Doors::new(place("f"));
                doors
                    .run(&mut lab, &home, &script("SELECT pg_sleep(1)"), "c7", NOW)
                    .unwrap();
                whole.push(start.elapsed().as_millis());
                open.push((lab.replaced[1] - lab.replaced[0]).as_millis());
            }
            open.sort_unstable();
            whole.sort_unstable();
            println!(
                "TEMPO ABERTO ms: menor {}, do meio {}, maior {}. ORDEM INTEIRA (com 1 s de trabalho): do meio {}, maior {}",
                open[0], open[7], open[14], whole[7], whole[14]
            );
            assert!(open[14] < 10_000);
        }
    }
}

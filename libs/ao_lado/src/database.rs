//! Roda um script no PostgreSQL do posto, pelo `psql` que já vem com ele.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// O do webPosto. É o que vale quando ninguém escolhe outro.
const DATABASE: &str = "posto";
const USERS: [&str; 2] = ["suporte", "postgres"];
const LIMIT: Duration = Duration::from_secs(90);
const MAX_TEXT: usize = 50_000;
/// A API aceita 1 MB por conversa, e o texto cresce um pouco ao virar JSON.
const MAX_ROWS: usize = 600_000;
/// Entre colunas, entre linhas, e no lugar do nulo: sinais que não aparecem em texto de verdade.
const COLUMN: char = '\u{1f}';
const ROW: char = '\u{1e}';
const NULL: char = '\u{1c}';
/// Posto vendendo: desiste em 5 s em vez de pôr o PDV na fila atrás do script.
const OPTIONS: &str = "-c lock_timeout=5s -c statement_timeout=60s -c client_min_messages=notice";

/// Um PostgreSQL rodando neste computador.
#[derive(Debug, Clone)]
pub struct Postgres {
    pub psql: PathBuf,
    pub port: u16,
    /// Onde moram o `postgresql.conf` e o `pg_hba.conf`.
    pub data: Option<PathBuf>,
}

impl Postgres {
    /// `...\PostgreSQL\9.5\bin\psql.exe`: a pasta diz a versão.
    pub fn title(&self) -> String {
        let version = self.psql.parent().and_then(Path::parent);
        let version = version.and_then(Path::file_name).unwrap_or_default();
        format!("Banco {}, porta {}", version.to_string_lossy(), self.port)
    }

    /// Os dois que o banco relê sem reiniciar.
    pub fn configs(&self) -> Vec<PathBuf> {
        let names = ["pg_hba.conf", "postgresql.conf"];
        let data = self.data.iter();
        data.flat_map(|d| names.map(|n| d.join(n)))
            .filter(|file| file.is_file())
            .collect()
    }
}

#[derive(Clone, Copy)]
pub struct Script<'a> {
    pub sql: &'a str,
    pub user: &'a str,
    pub password: &'a str,
    /// Vazio é o banco do webPosto.
    pub database: &'a str,
    /// Tabela para um programa ler, em vez de texto para gente.
    pub rows: bool,
}

/// O psql lê `=` e `:` como endereço de conexão: daria para mandar a senha a outro servidor.
fn is_name(database: &str) -> bool {
    let ok = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ' ');
    database.chars().count() <= 63 && !database.starts_with('-') && database.chars().all(ok)
}

/// Com mais de um PostgreSQL no computador: em qual está o banco do webPosto? Só pergunta, não muda.
pub fn home<'a>(found: &'a [Postgres], script: &Script) -> Option<&'a Postgres> {
    if found.len() < 2 {
        return found.first();
    }
    let script = Script {
        database: "",
        ..*script
    };
    let answers: Vec<_> = found
        .iter()
        .map(|d| knock(&d.psql, d.port, &script))
        .collect();
    choose(&answers).map(|i| &found[i])
}

/// Quem deixou entrar ganha de quem recusou a senha: cada um tem a sua. Ninguém deixando, o erro que
/// a pessoa lê é o de quem pode ser o do webPosto, e por último o de quem com certeza não é.
fn choose(answers: &[Result<(), String>]) -> Option<usize> {
    let rank = |answer: &Result<(), String>| match answer {
        Ok(()) => 0,
        Err(error) if may_be_home(error) => 1,
        Err(error) if !is_other(error) => 2,
        Err(_) => 3,
    };
    (0..answers.len()).min_by_key(|&i| rank(&answers[i]))
}

/// O banco deixa entrar? `Err` é a frase que a pessoa vai ler.
pub fn knock(psql: &Path, port: u16, script: &Script) -> Result<(), String> {
    let ask = Script {
        sql: "SELECT 1;",
        rows: false,
        ..*script
    };
    run(psql, port, &ask).map(|_| ())
}

/// Senha errada pode ser dele, e a pessoa precisa saber. Sem o usuário ou sem o banco, é outro.
fn may_be_home(error: &str) -> bool {
    error.starts_with("Senha errada") || error.starts_with("O banco pediu a senha")
}

/// Respondeu, e não tem o banco ou o usuário do webPosto.
fn is_other(error: &str) -> bool {
    let low = error.to_lowercase();
    ["does not exist", "não existe", "nao existe"]
        .iter()
        .any(|w| low.contains(w))
}

/// `Ok` leva o que o banco respondeu; `Err`, a frase que a pessoa vai ler. Falhou, nada muda.
pub fn run(psql: &Path, port: u16, script: &Script) -> Result<String, String> {
    if !USERS.contains(&script.user) {
        return Err("Usuário do banco desconhecido.".to_owned());
    }
    // Barra invertida é comando do psql, e alguns abrem programas: aqui só entra SQL.
    if script.sql.contains('\\') {
        return Err("O script não pode ter barra invertida.".to_owned());
    }
    let database = match script.database {
        "" => DATABASE,
        name if is_name(name) => name,
        _ => return Err("Nome de banco inválido.".to_owned()),
    };
    let mut command = Command::new(psql);
    command
        .args(["-h", "127.0.0.1", "-p", &port.to_string()])
        .args(["-U", script.user, "-d", database])
        // -X: sem arquivo de configuração. -w: nunca para esperando senha. -1: tudo ou nada.
        .args(["-X", "-w", "-1", "-v", "ON_ERROR_STOP=1"])
        .args(["-P", "pager=off", "-f", "-"])
        // Pelo ambiente: na linha de comando qualquer programa do computador leria a senha.
        .env("PGPASSWORD", script.password)
        .env("PGCLIENTENCODING", "UTF8")
        .env("PGCONNECT_TIMEOUT", "10")
        .env("PGOPTIONS", OPTIONS)
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if script.rows {
        // Sem -q: o "UPDATE 3" diz quantas linhas mudaram.
        command
            .args(["-A", "-F", &COLUMN.to_string(), "-R", &ROW.to_string()])
            .args(["-P", "footer=off", "-P", &format!("null={NULL}")]);
    } else {
        command.args(["-q", "-P", "null=(vazio)"]);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("Não deu para abrir o psql: {e}"))?;
    // Cada ponta numa linha própria: cano cheio de um lado travaria o outro.
    let input = child.stdin.take().map(|mut pipe| {
        let sql = script.sql.to_owned();
        std::thread::spawn(move || {
            let _ = pipe.write_all(sql.as_bytes());
        })
    });
    let limit = if script.rows { MAX_ROWS } else { MAX_TEXT };
    let out = child.stdout.take().map(|pipe| read(pipe, limit));
    let err = child.stderr.take().map(|pipe| read(pipe, MAX_TEXT));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if start.elapsed() < LIMIT => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let text = |reader: Option<std::thread::JoinHandle<String>>| {
        reader.and_then(|r| r.join().ok()).unwrap_or_default()
    };
    if let Some(input) = input {
        let _ = input.join();
    }
    let (out, err) = (text(out), text(err));
    match status {
        // Os avisos do banco sujariam a tabela, e quem a lê não os espera.
        Some(status) if status.success() && script.rows => Ok(out),
        Some(status) if status.success() => {
            let notices = tidy(&err);
            Ok([notices.as_str(), out.trim_end()]
                .iter()
                .filter(|t| !t.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join("\n"))
        }
        Some(_) => Err(explain(&err, script.user)),
        None => Err("O banco demorou demais. O script foi desfeito.".to_owned()),
    }
}

fn read(mut pipe: impl Read + Send + 'static, limit: usize) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let _ = pipe.by_ref().take(limit as u64).read_to_end(&mut kept);
        // O resto sai do cano e se perde, para o psql conseguir terminar.
        let more = std::io::copy(&mut pipe, &mut std::io::sink()).unwrap_or(0);
        let mut text = String::from_utf8_lossy(&kept).into_owned();
        if more > 0 {
            text.push_str("\n(cortado: a resposta é maior que isto)");
        }
        text
    })
}

/// `psql:<stdin>:9: NOTICE:  Criada: x` para `Criada: x`.
fn tidy(text: &str) -> String {
    text.lines()
        .map(|line| {
            let line = match line.strip_prefix("psql:<stdin>:") {
                Some(rest) => rest.split_once(": ").map_or(rest, |(_, l)| l),
                None => line,
            };
            ["NOTICE:", "NOTA:", "ERROR:", "ERRO:"]
                .iter()
                .find_map(|p| line.strip_prefix(p))
                .unwrap_or(line)
                .trim()
        })
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// O servidor fala português ou inglês, conforme foi instalado.
fn explain(error: &str, user: &str) -> String {
    let low = error.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    let known =
        if low.contains("\"suporte\"") && has(&["does not exist", "não existe", "nao existe"]) {
            "O banco deste posto não tem o usuário suporte. Este script precisa do postgres."
        } else if has(&[
            "password authentication failed",
            "falhou para usu",
            "falhou para o usu",
        ]) {
            "Senha errada ou vencida. A senha do dia muda à meia-noite."
        } else if has(&["no password supplied", "nenhuma senha"]) {
            "O banco pediu a senha deste usuário."
        } else if user == "suporte"
            && has(&[
                "must be owner",
                "permission denied",
                "deve ser o dono",
                "deve ser dono",
                "negada",
            ])
        {
            "O usuário suporte não pode fazer isto. Este script precisa do postgres."
        } else if has(&[
            "could not connect",
            "connection refused",
            "pôde conectar",
            "conexão recusada",
        ]) {
            "O banco de dados não respondeu. Confira se o serviço está rodando."
        } else if has(&["lock timeout", "tempo de espera"]) {
            "O PDV estava usando esta tabela. Nada foi mudado: tente de novo em instantes."
        } else {
            ""
        };
    let detail: Vec<_> = tidy(error)
        .lines()
        .filter(|l| !l.starts_with("CONTEXT") && !l.starts_with("CONTEXTO"))
        .take(4)
        .map(str::to_owned)
        .collect();
    let all = [known, &detail.join(" ")].join(" ").trim().to_owned();
    all.chars().take(290).collect()
}

/// `port = 5433  # comentário` do `postgresql.conf`. Sem a linha, a de sempre.
pub fn port(config: &str) -> u16 {
    config
        .lines()
        .filter_map(|line| {
            let line = line.split('#').next()?.trim();
            let value = line.strip_prefix("port")?.trim_start();
            let value = value.strip_prefix('=').unwrap_or(value);
            value.trim().trim_matches('\'').parse().ok()
        })
        .next_back()
        .unwrap_or(5432)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acha_a_porta() {
        assert_eq!(
            port("#port = 9\nlisten = '*'\nport = 5433\t# mudou\n"),
            5433
        );
        assert_eq!(port("port=5434"), 5434);
        assert_eq!(port("#port = 5432\nport_x = 3"), 5432);
    }

    #[test]
    fn so_entra_sql_e_usuario_conhecido() {
        let script = |sql, user| Script {
            sql,
            user,
            password: "",
            database: "",
            rows: false,
        };
        let nowhere = Path::new("/nao/existe/psql");
        for name in ["host=ladrao", "postgresql://x", "-c", "a;b"] {
            let other = Script {
                database: name,
                ..script("select 1", "suporte")
            };
            assert!(run(nowhere, 1, &other)
                .unwrap_err()
                .contains("Nome de banco"));
        }
        assert!(run(nowhere, 1, &script("\\! dir", "suporte"))
            .unwrap_err()
            .contains("barra"));
        assert!(run(nowhere, 1, &script("select 1", "-c x"))
            .unwrap_err()
            .contains("desconhecido"));
        assert!(run(nowhere, 1, &script("select 1", "suporte"))
            .unwrap_err()
            .contains("psql"));
    }

    #[test]
    fn o_erro_vira_frase() {
        for (error, phrase) in [
            (
                "psql: FATAL:  password authentication failed for user \"suporte\"",
                "Senha errada",
            ),
            (
                "psql: FATAL:  autenticação do tipo senha falhou para usuário \"suporte\"",
                "Senha errada",
            ),
            ("psql: fe_sendauth: no password supplied", "pediu a senha"),
            (
                "psql:<stdin>:1: ERROR:  must be owner of table empresa",
                "precisa do postgres",
            ),
            (
                "psql:<stdin>:1: ERRO:  permissão negada para tabela empresa",
                "precisa do postgres",
            ),
            (
                "psql:<stdin>:3: ERROR:  canceling statement due to lock timeout",
                "tente de novo",
            ),
        ] {
            assert!(
                explain(error, "suporte").starts_with(phrase)
                    || explain(error, "suporte").contains(phrase),
                "{error}"
            );
        }
        let ours = explain(
            "psql:<stdin>:11: ERROR:  Nada foi mudado: era para mudar 1.\nCONTEXT:  função x",
            "suporte",
        );
        assert_eq!(ours, "Nada foi mudado: era para mudar 1.");
    }

    #[test]
    fn entre_dois_bancos_fica_com_o_do_webposto() {
        let other = explain(
            "psql: error: FATAL:  database \"posto\" does not exist",
            "postgres",
        );
        assert!(!may_be_home(&other));
        let none = explain(
            "psql: error: FATAL:  role \"suporte\" does not exist",
            "suporte",
        );
        assert!(!may_be_home(&none) && none.contains("precisa do postgres"));
        let wrong = "psql: FATAL:  password authentication failed for user \"suporte\"";
        assert!(may_be_home(&explain(wrong, "suporte")));
    }

    #[test]
    fn quem_deixa_entrar_ganha_e_o_erro_e_do_que_pode_ser() {
        let err = |text: &str| Err(explain(text, "suporte"));
        let other = || err("psql: error: FATAL:  role \"suporte\" does not exist");
        let wrong = || err("psql: FATAL:  password authentication failed for user \"suporte\"");
        let silent = || err("psql: error: could not connect to server: Connection refused");
        // O do outro programa também recusa a senha, e vinha primeiro.
        assert_eq!(choose(&[wrong(), Ok(())]), Some(1));
        assert_eq!(choose(&[other(), wrong()]), Some(1));
        // O computador acabou de ligar: a culpa não é do usuário que falta no outro.
        assert_eq!(choose(&[other(), silent()]), Some(1));
        assert_eq!(choose(&[other(), other()]), Some(0));
        assert_eq!(choose(&[]), None);
    }

    /// Com `AO_LADO_PSQL` e `AO_LADO_PSQL_PORT`, contra um banco de verdade.
    #[test]
    fn conversa_com_o_banco() {
        let Ok(psql) = std::env::var("AO_LADO_PSQL") else {
            return;
        };
        let port = std::env::var("AO_LADO_PSQL_PORT").unwrap().parse().unwrap();
        let go = |sql: &str, password: &str| {
            run(
                Path::new(&psql),
                port,
                &Script {
                    sql,
                    user: "suporte",
                    password,
                    database: "",
                    rows: false,
                },
            )
        };
        let table = |sql: &str| {
            let script = Script {
                sql,
                user: "suporte",
                password: "x",
                database: "posto",
                rows: true,
            };
            run(Path::new(&psql), port, &script)
                .unwrap()
                .trim_end()
                .to_owned()
        };
        assert_eq!(
            table("SELECT 1 AS a, NULL AS b, 'x\ny' AS c UNION ALL SELECT 2, '', 'ç'"),
            "a\u{1f}b\u{1f}c\u{1e}1\u{1f}\u{1c}\u{1f}x\ny\u{1e}2\u{1f}\u{1f}ç"
        );
        assert_eq!(table("CREATE TABLE t2(id int)"), "CREATE TABLE");
        assert_eq!(table("INSERT INTO t2 VALUES (1),(2)"), "INSERT 0 2");
        assert_eq!(table("UPDATE t2 SET id = 3"), "UPDATE 2");
        assert!(go("SELECT 41 + 1 AS conta, NULL AS nada;", "x")
            .unwrap()
            .contains("(vazio)"));
        assert!(go("SELECT 1", "errada")
            .unwrap_err()
            .contains("Senha errada"));
        let half = go("CREATE TABLE meia(id int); SELECT nada FROM nenhuma;", "x");
        assert!(half.unwrap_err().contains("nenhuma"));
        assert!(
            go("SELECT * FROM meia", "x").is_err(),
            "metade do script ficou"
        );
        let big = go(
            "SELECT repeat('ação ', 100) FROM generate_series(1, 2000)",
            "x",
        )
        .unwrap();
        assert!(big.ends_with("maior que isto)"));
    }
}

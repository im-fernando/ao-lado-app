//! De que PDV é a nota que o serviço de notas está fazendo.
//!
//! O caixa emite a dele e escreve no próprio registro. A maquininha pede ao Pay, que pede ao serviço de
//! notas: o pedido traz o código interno do PDV, e as linhas seguintes não repetem de quem são. Aqui só
//! se dá nome quando há um pedido só em andamento.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// Nem todo pedido diz que acabou. A SEFAZ já levou 20 segundos.
const LASTS: Duration = Duration::from_secs(60);
/// Os nomes de PDV e de linha de execução que se guardam: muito mais do que um posto tem.
const KEEP: usize = 500;

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Emitter {
    /// A parte não é de quem se pergunta.
    #[default]
    Unsaid,
    Unknown,
    /// O código interno. O número sai do registro do Pay, que pode ser lido depois.
    Code(String),
    Number(String),
}

struct Request {
    code: Option<String>,
    at: Instant,
}

#[derive(Default)]
pub struct Emitters {
    /// Do código interno para o número.
    numbers: HashMap<String, String>,
    /// Que PDV cada linha de execução do Pay está atendendo.
    threads: HashMap<String, String>,
    open: Vec<Request>,
    /// A fila está mandando as paradas, e as linhas dela se misturam com as do pedido.
    queue: bool,
}

impl Emitters {
    /// De quem é esta linha, em minúsculas e sem acento.
    pub fn hear(&mut self, part: &str, folded: &str, now: Instant) -> Emitter {
        match part {
            "fiscal" => self.hear_service(folded, now),
            "pay" => self.hear_pay(folded),
            _ => Emitter::Unsaid,
        }
    }

    /// `Some(None)`: perguntou-se, e não deu para saber.
    pub fn number(&self, emitter: &Emitter) -> Option<Option<String>> {
        match emitter {
            Emitter::Unsaid => None,
            Emitter::Unknown => Some(None),
            Emitter::Code(code) => Some(self.numbers.get(code).cloned()),
            Emitter::Number(number) => Some(Some(number.clone())),
        }
    }

    fn hear_service(&mut self, folded: &str, now: Instant) -> Emitter {
        self.open.retain(|r| now.duration_since(r.at) < LASTS);
        if folded.contains("pacote entrada:") {
            self.open.push(Request {
                code: None,
                at: now,
            });
        } else if folded.contains("pacote entrada-token:") {
            let code = digits_after(folded, "\"tok_cd_pdv\":");
            if let Some(request) = self.open.iter_mut().rev().find(|r| r.code.is_none()) {
                request.code = code;
            }
        } else if let Some(waiting) = digits_after(folded, "numero nfce pendentes:") {
            self.queue = waiting.bytes().any(|b| b != b'0');
        } else if folded.contains("enviarnfcecontingencia - fim") {
            self.queue = false;
        }
        let emitter = self.current(folded);
        // O fim do envio, a recusa do pedido, e a nota que já estava autorizada: é reimpressão.
        let ended = folded.contains("enviar-fim")
            || folded.contains("funcao:enviar classe:")
            || folded.get(19..).is_some_and(is_printed_again);
        if ended && !self.open.is_empty() {
            self.open.remove(0);
        }
        emitter
    }

    fn current(&self, folded: &str) -> Emitter {
        if self.queue || folded.contains("servicogerouexception") {
            return Emitter::Unknown;
        }
        let mut codes = self.open.iter().map(|r| r.code.as_ref());
        match codes.next() {
            Some(Some(code)) if codes.all(|other| other == Some(code)) => {
                Emitter::Code(code.clone())
            }
            _ => Emitter::Unknown,
        }
    }

    fn hear_pay(&mut self, folded: &str) -> Emitter {
        let Some(thread) = between(folded, "--- [", "]") else {
            return Emitter::Unknown;
        };
        if let Some(number) = between(folded, "pdv_referencia:[", "]").filter(|n| is_number(n)) {
            if self.numbers.len() > KEEP || self.threads.len() > KEEP {
                self.numbers.clear();
                self.threads.clear();
            }
            if let Some(code) = between(folded, "pdv_idq:[", "]").filter(|c| is_number(c)) {
                self.numbers.insert(code.to_owned(), number.to_owned());
            }
            self.threads.insert(thread.to_owned(), number.to_owned());
        } else if folded.contains("dispatcherservlet") && folded.contains("headers={") {
            // Outro pedido na mesma linha de execução, e este não diz de quem é.
            self.threads.remove(thread);
        }
        match self.threads.get(thread) {
            Some(number) => Emitter::Number(number.clone()),
            None => Emitter::Unknown,
        }
    }
}

/// `.576 A`, sozinho na linha: a situação da nota que pediram, e esta já tinha saído.
fn is_printed_again(rest: &str) -> bool {
    rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit())
        .trim()
        == "a"
}

fn is_number(text: &str) -> bool {
    (1..=10).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

fn digits_after(text: &str, before: &str) -> Option<String> {
    let rest = &text[text.find(before)? + before.len()..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    is_number(&rest[..end]).then(|| rest[..end].to_owned())
}

fn between<'a>(text: &'a str, before: &str, after: &str) -> Option<&'a str> {
    let rest = &text[text.find(before)? + before.len()..];
    Some(&rest[..rest.find(after)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSC: &str =
        "2027-01-02 11:28:10.509 funcao:enviar classe:exception erro: csc nao configurado!";
    const SENT: &str = "2027-01-02 11:28:10.700 enviou sefaz";

    fn asks(e: &mut Emitters, code: u32, now: Instant) {
        for line in [
            r#"2027-01-02 11:28:10.387 pacote entrada:{"cd_pedido":"1"}"#.to_owned(),
            "2027-01-02 11:28:10.387 pacote entrada-funcao:enviar".to_owned(),
            format!(
                r#"2027-01-02 11:28:10.387 pacote entrada-token:{{"tok_cd_pdv":{code},"operadorcodigo":"00001"}}"#
            ),
        ] {
            e.hear("fiscal", &line, now);
        }
    }

    fn pay(thread: u8, code: u32, number: &str) -> String {
        format!(
            r#"2027-01-02t11:28:10.083-03:00 trace 1 --- [http-nio-8080-exec-{thread}] o.s.web.servlet.dispatcherservlet : post "/fiscal/emitir", headers={{pdv_idq:[{code}], pdv_referencia:[{number}]}}"#
        )
    }

    fn told(e: &Emitters, emitter: &Emitter) -> Option<String> {
        e.number(emitter).flatten()
    }

    #[test]
    fn diz_o_numero_mesmo_lendo_o_pay_depois() {
        let (mut e, now) = (Emitters::default(), Instant::now());
        asks(&mut e, 101, now);
        let failed = e.hear("fiscal", CSC, now);
        assert_eq!(
            e.number(&failed),
            Some(None),
            "ninguém disse que PDV é o 101"
        );
        e.hear("pay", &pay(9, 101, "004"), now);
        assert_eq!(told(&e, &failed).as_deref(), Some("004"));
    }

    #[test]
    fn dois_pedidos_ao_mesmo_tempo_ficam_sem_numero() {
        let (mut e, now) = (Emitters::default(), Instant::now());
        e.hear("pay", &pay(1, 101, "004"), now);
        e.hear("pay", &pay(2, 102, "005"), now);
        asks(&mut e, 101, now);
        asks(&mut e, 102, now);
        assert_eq!(e.hear("fiscal", SENT, now), Emitter::Unknown);
        // O que não disse que acabou deixa de contar.
        let later = now + LASTS;
        asks(&mut e, 102, later);
        let sent = e.hear("fiscal", SENT, later);
        assert_eq!(told(&e, &sent).as_deref(), Some("005"));
    }

    #[test]
    fn um_atras_do_outro_cada_um_com_o_seu() {
        let (mut e, now) = (Emitters::default(), Instant::now());
        asks(&mut e, 101, now);
        assert_eq!(e.hear("fiscal", CSC, now), Emitter::Code("101".into()));
        asks(&mut e, 102, now);
        // Reimpressão: para aqui, sem dizer que acabou.
        let again = e.hear("fiscal", "2027-01-02 11:31:36.576 a", now);
        assert_eq!(again, Emitter::Code("102".into()));
        asks(&mut e, 101, now);
        assert_eq!(e.hear("fiscal", SENT, now), Emitter::Code("101".into()));
        e.hear("fiscal", "2027-01-02 11:28:12.000 enviar-fim", now);
        assert_eq!(e.hear("fiscal", SENT, now), Emitter::Unknown);
    }

    #[test]
    fn a_fila_repetindo_nao_e_de_quem_pediu() {
        let (mut e, now) = (Emitters::default(), Instant::now());
        asks(&mut e, 101, now);
        let alone = "2027-01-02 11:28:10.500 servicogerouexception - exception: csc";
        assert_eq!(e.hear("fiscal", alone, now), Emitter::Unknown);
        e.hear("fiscal", "x numero nfce pendentes:2", now);
        assert_eq!(e.hear("fiscal", SENT, now), Emitter::Unknown);
        e.hear("fiscal", "x enviarnfcecontingencia - fim", now);
        assert_eq!(e.hear("fiscal", SENT, now), Emitter::Code("101".into()));
        e.hear("fiscal", "x numero nfce pendentes:0", now);
        assert_eq!(e.hear("fiscal", SENT, now), Emitter::Code("101".into()));
    }

    #[test]
    fn no_pay_cada_linha_de_execucao_atende_um() {
        let (mut e, now) = (Emitters::default(), Instant::now());
        e.hear("pay", &pay(1, 101, "004"), now);
        e.hear("pay", &pay(2, 102, "005"), now);
        let error = "2027-01-02t11:28:10.657-03:00 warn 1 --- [http-nio-8080-exec-1] resolved [x]";
        let who = e.hear("pay", error, now);
        assert_eq!(told(&e, &who).as_deref(), Some("004"));
        assert_eq!(
            e.hear("pay", "2027 error 1 --- [main] x", now),
            Emitter::Unknown
        );
        assert_eq!(e.hear("pdv", error, now), Emitter::Unsaid);
    }
}

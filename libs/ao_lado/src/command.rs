//! Os comandos que os programas do webPosto anotam quando falam com o banco. Têm valor de venda e nome
//! de cliente: daqui só sai em que tabela foi.

const NAMED: &str = "comando no banco";

#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    table: Option<String>,
    /// Muda alguma coisa. Os outros só leem.
    pub writes: bool,
}

impl Command {
    pub fn named(&self) -> String {
        match &self.table {
            Some(table) => format!("{NAMED}: {table}"),
            None => NAMED.to_owned(),
        }
    }
}

/// A linha inteira é um comando.
pub fn whole(text: &str) -> Option<Command> {
    let low = text.to_ascii_lowercase();
    let mut words = low.split_whitespace();
    let verb = words.next()?;
    let table = match verb {
        "insert" => words.nth(1),
        "update" => words.next(),
        "delete" | "select" => words.skip_while(|word| *word != "from").nth(1),
        _ => return None,
    };
    Some(Command {
        table: table.and_then(table_name),
        writes: verb != "select",
    })
}

/// O texto sem o comando, que vai do verbo até o fim da linha.
pub fn without(text: &str) -> String {
    if let Some(command) = whole(text) {
        return command.named();
    }
    // Só as letras sem acento mudam, e por isso as posições são as mesmas.
    let low = text.to_ascii_lowercase();
    let starts = |at: usize| {
        let rest: Vec<_> = low[at..].split_whitespace().take(3).collect();
        match rest[..] {
            ["insert", "into", ..] | ["delete", "from", ..] | ["update", _, "set"] => true,
            ["select", ..] => low[at..].split_whitespace().any(|word| word == "from"),
            _ => false,
        }
    };
    let found = ["insert", "update", "delete", "select"]
        .iter()
        .flat_map(|verb| low.match_indices(verb).map(|(at, _)| at))
        .filter(|at| !low[..*at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
        .filter(|at| starts(*at))
        .min();
    match found {
        Some(at) => {
            let named = whole(&text[at..]).map_or(NAMED.to_owned(), |c| c.named());
            format!("{}{named}", &text[..at])
        }
        None => text.to_owned(),
    }
}

/// A resposta do banco, que costuma vir sem data, embaixo do comando.
pub fn is_answer(folded: &str) -> bool {
    ["error:", "erro:", "exception", "[firedac]"]
        .iter()
        .any(|word| folded.contains(word))
}

fn table_name(word: &str) -> Option<String> {
    let name = word.replace('"', "");
    let name = name.strip_prefix("public.").unwrap_or(&name);
    let end = name
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(name.len());
    let starts = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    (starts && end <= 63).then(|| name[..end].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fica_so_a_tabela() {
        for (line, told) in [
            (
                "INSERT INTO ABASTECIMENTOS(TOTAL) VALUES (1)",
                "comando no banco: abastecimentos",
            ),
            (
                "UPDATE venda_item set x = 1",
                "comando no banco: venda_item",
            ),
            (
                r#"Select a, b from "public"."pedido" p"#,
                "comando no banco: pedido",
            ),
            (
                "delete from public.itemped where x",
                "comando no banco: itemped",
            ),
            ("SELECT a, b,", "comando no banco"),
            (
                "não foi -> update itemped set x = 1",
                "não foi -> comando no banco: itemped",
            ),
            ("Erro no update do programa", "Erro no update do programa"),
            ("preselect x from y", "preselect x from y"),
        ] {
            assert_eq!(without(line), told);
        }
        assert!(whole("insert").unwrap().table.is_none());
        assert!(!whole("select 1").unwrap().writes);
    }
}

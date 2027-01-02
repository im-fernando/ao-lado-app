//! Onde está o código deste programa. A AGPL pede o da versão que a pessoa recebeu, e não o de hoje.

const REPOSITORY: &str = "https://github.com/im-fernando/ao-lado-app";

/// Programa feito à mão não sabe de que commit saiu: leva à página do repositório.
pub fn url(commit: Option<&str>) -> String {
    match commit.filter(|c| c.len() == 40 && c.bytes().all(|b| b.is_ascii_hexdigit())) {
        Some(commit) => format!("{REPOSITORY}/tree/{commit}"),
        None => REPOSITORY.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leva_ao_codigo_da_versao_instalada() {
        let commit = "5d35f24a7d6ed8135672ce1334853e938e84d0dc";
        assert_eq!(url(Some(commit)), format!("{REPOSITORY}/tree/{commit}"));
    }

    #[test]
    fn sem_commit_leva_ao_repositorio() {
        for commit in [None, Some(""), Some("main")] {
            assert_eq!(url(commit), REPOSITORY);
        }
    }
}

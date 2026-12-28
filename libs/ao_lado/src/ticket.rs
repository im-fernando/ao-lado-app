//! O passe: JWT com EdDSA que a API assina e este computador confere sozinho.

use crate::access::{Capability, Grant};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use ring::signature::{UnparsedPublicKey, ED25519};
use serde::Deserialize;
use std::collections::HashMap;

/// O que vem antes dos 32 bytes da chave, no formato SPKI que a API entrega.
const SPKI_ED25519: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];
const MAX_TICKET_BYTES: usize = 4096;
/// A hora vem da API, então só sobra a demora da rede.
const TOLERANCE_SECONDS: u64 = 5;
/// O passe vale 60 s. Um que diga valer muito mais não foi feito para isto.
const MAX_LIFETIME_SECONDS: u64 = 120;

#[derive(Debug, PartialEq, Eq)]
pub enum TicketError {
    Malformed,
    BadSignature,
    OtherComputer,
    Expired,
    AlreadyUsed,
}

impl TicketError {
    /// Aparece na tela de quem tenta entrar.
    pub fn message(&self) -> &'static str {
        match self {
            Self::Malformed | Self::BadSignature => "Este acesso não é válido.",
            Self::OtherComputer => "Este acesso é de outro computador.",
            Self::Expired => "Este acesso venceu. Abra de novo.",
            Self::AlreadyUsed => "Este acesso já foi usado. Abra de novo.",
        }
    }
}

#[derive(Deserialize)]
struct Header {
    alg: String,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: String,
    jti: String,
    iat: u64,
    exp: u64,
    name: String,
    org: String,
    caps: Vec<String>,
    reserved: bool,
}

pub fn parse_public_key(spki_base64: &str) -> Option<[u8; 32]> {
    let der = STANDARD.decode(spki_base64.trim()).ok()?;
    der.strip_prefix(&SPKI_ED25519)?.try_into().ok()
}

fn part<T: for<'a> Deserialize<'a>>(text: &str) -> Result<T, TicketError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|_| TicketError::Malformed)?;
    serde_json::from_slice(&bytes).map_err(|_| TicketError::Malformed)
}

/// Lembra os passes já usados neste processo. Passe assinado antes de o processo começar é
/// recusado: reiniciar o serviço apagaria a memória e deixaria usar o mesmo passe de novo.
pub struct TicketGate {
    since: u64,
    used: HashMap<String, u64>,
}

impl TicketGate {
    pub fn new(now: u64) -> Self {
        Self {
            since: now,
            used: HashMap::new(),
        }
    }

    pub fn admit(
        &mut self,
        ticket: &str,
        public_key: &[u8; 32],
        computer_id: &str,
        now: u64,
    ) -> Result<Grant, TicketError> {
        if ticket.len() > MAX_TICKET_BYTES {
            return Err(TicketError::Malformed);
        }
        let (body, signature) = ticket.rsplit_once('.').ok_or(TicketError::Malformed)?;
        let (header, claims) = body.split_once('.').ok_or(TicketError::Malformed)?;
        let signature = URL_SAFE_NO_PAD
            .decode(signature)
            .map_err(|_| TicketError::Malformed)?;
        // A assinatura vem antes de ler qualquer coisa do conteúdo.
        UnparsedPublicKey::new(&ED25519, public_key)
            .verify(body.as_bytes(), &signature)
            .map_err(|_| TicketError::BadSignature)?;
        if part::<Header>(header)?.alg != "EdDSA" {
            return Err(TicketError::Malformed);
        }
        let claims: Claims = part(claims)?;
        if claims.iss != "ao-lado" || claims.jti.is_empty() {
            return Err(TicketError::Malformed);
        }
        if claims.aud != computer_id {
            return Err(TicketError::OtherComputer);
        }
        let issued_ahead = claims.iat > now.saturating_add(TOLERANCE_SECONDS);
        let too_long = claims.exp.saturating_sub(claims.iat) > MAX_LIFETIME_SECONDS;
        if issued_ahead || too_long || claims.exp <= now || claims.iat < self.since {
            return Err(TicketError::Expired);
        }
        self.used.retain(|_, exp| *exp > now);
        if self.used.contains_key(&claims.jti) {
            return Err(TicketError::AlreadyUsed);
        }
        self.used.insert(claims.jti.clone(), claims.exp);
        Ok(Grant {
            access_id: claims.jti,
            person: claims.name,
            organization: claims.org,
            // Capacidade que esta versão não conhece é ignorada: nunca libera por engano.
            capabilities: claims
                .caps
                .iter()
                .filter_map(|c| Capability::parse(c))
                .collect(),
            reserved: claims.reserved,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::{json, Value};

    const NOW: u64 = 1_800_000_000;

    fn key(seed: u8) -> (Ed25519KeyPair, [u8; 32]) {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        let public = pair.public_key().as_ref().try_into().unwrap();
        (pair, public)
    }

    fn sign(pair: &Ed25519KeyPair, header: Value, claims: Value) -> String {
        let body = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let signature = URL_SAFE_NO_PAD.encode(pair.sign(body.as_bytes()));
        format!("{body}.{signature}")
    }

    fn claims() -> Value {
        json!({
            "iss": "ao-lado", "aud": "pc-1", "sub": "u", "jti": "acesso-1",
            "iat": NOW, "exp": NOW + 60, "name": "Marina", "org": "Prisma",
            "caps": ["see", "draw", "capacidade-futura"], "reserved": false,
        })
    }

    fn with(field: &str, value: Value) -> Value {
        let mut all = claims();
        all[field] = value;
        all
    }

    fn admit(claims: Value, now: u64) -> Result<Grant, TicketError> {
        let (pair, public) = key(1);
        let ticket = sign(&pair, json!({"alg": "EdDSA"}), claims);
        TicketGate::new(NOW - 10).admit(&ticket, &public, "pc-1", now)
    }

    #[test]
    fn passe_bom_entra_com_o_que_ele_diz() {
        let grant = admit(claims(), NOW + 1).unwrap();
        assert_eq!(grant.access_id, "acesso-1");
        assert_eq!(grant.person, "Marina");
        assert_eq!(grant.capabilities, [Capability::See, Capability::Draw]);
    }

    #[test]
    fn segundo_uso_e_recusado() {
        let (pair, public) = key(1);
        let ticket = sign(&pair, json!({"alg": "EdDSA"}), claims());
        let mut gate = TicketGate::new(NOW - 10);
        assert!(gate.admit(&ticket, &public, "pc-1", NOW).is_ok());
        assert_eq!(
            gate.admit(&ticket, &public, "pc-1", NOW + 59).unwrap_err(),
            TicketError::AlreadyUsed
        );
        assert_eq!(
            gate.admit(&ticket, &public, "pc-1", NOW + 61).unwrap_err(),
            TicketError::Expired
        );
    }

    #[test]
    fn reiniciar_o_servico_nao_reabre_passe_usado() {
        let (pair, public) = key(1);
        let ticket = sign(&pair, json!({"alg": "EdDSA"}), claims());
        assert_eq!(
            TicketGate::new(NOW + 5)
                .admit(&ticket, &public, "pc-1", NOW + 6)
                .unwrap_err(),
            TicketError::Expired
        );
    }

    #[test]
    fn assinatura_de_outra_chave_ou_conteudo_mexido_nao_entra() {
        let (_, public) = key(1);
        let (other, _) = key(2);
        let forged = sign(&other, json!({"alg": "EdDSA"}), claims());
        let mut gate = TicketGate::new(NOW - 10);
        assert_eq!(
            gate.admit(&forged, &public, "pc-1", NOW).unwrap_err(),
            TicketError::BadSignature
        );

        let good = sign(&key(1).0, json!({"alg": "EdDSA"}), claims());
        let richer = with("caps", json!(["see", "control", "manage-device"])).to_string();
        let parts: Vec<&str> = good.split('.').collect();
        let swapped = format!(
            "{}.{}.{}",
            parts[0],
            URL_SAFE_NO_PAD.encode(richer),
            parts[2]
        );
        assert_eq!(
            gate.admit(&swapped, &public, "pc-1", NOW).unwrap_err(),
            TicketError::BadSignature
        );
    }

    #[test]
    fn recusa_outro_computador_vencido_adiantado_e_longo_demais() {
        assert_eq!(
            admit(with("aud", json!("pc-2")), NOW).unwrap_err(),
            TicketError::OtherComputer
        );
        assert_eq!(admit(claims(), NOW + 60).unwrap_err(), TicketError::Expired);
        assert_eq!(admit(claims(), NOW - 6).unwrap_err(), TicketError::Expired);
        assert_eq!(
            admit(with("exp", json!(NOW + 86_400)), NOW).unwrap_err(),
            TicketError::Expired
        );
        assert_eq!(
            admit(with("iss", json!("outro")), NOW).unwrap_err(),
            TicketError::Malformed
        );
    }

    #[test]
    fn lixo_e_algoritmo_trocado_nao_entram() {
        let (pair, public) = key(1);
        let mut gate = TicketGate::new(NOW - 10);
        let huge = "a".repeat(MAX_TICKET_BYTES + 1);
        for ticket in ["", "a", "a.b", "a.b.c", "..", huge.as_str()] {
            assert!(gate.admit(ticket, &public, "pc-1", NOW).is_err());
        }
        let none = sign(&pair, json!({"alg": "none"}), claims());
        assert_eq!(
            gate.admit(&none, &public, "pc-1", NOW).unwrap_err(),
            TicketError::Malformed
        );
    }

    /// Gerado pelo `Ed25519TicketSigner` da API: prova que os dois lados falam a mesma língua.
    #[test]
    fn le_o_passe_feito_pela_api() {
        let sample: Value =
            serde_json::from_str(include_str!("../fixtures/api-ticket.json")).unwrap();
        let public = parse_public_key(sample["publicKey"].as_str().unwrap()).unwrap();
        let issued = sample["issuedAt"].as_u64().unwrap();
        let grant = TicketGate::new(issued)
            .admit(
                sample["ticket"].as_str().unwrap(),
                &public,
                sample["computerId"].as_str().unwrap(),
                issued + 1,
            )
            .unwrap();
        assert_eq!(grant.person, "Marina Duarte");
        assert!(grant.reserved);
        assert_eq!(grant.capabilities.len(), 4);
    }

    #[test]
    fn chave_publica_de_outro_formato_e_recusada() {
        assert!(parse_public_key("").is_none());
        assert!(parse_public_key(&STANDARD.encode([7u8; 32])).is_none());
    }
}

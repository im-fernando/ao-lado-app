//! Abre o primeiro arquivo de um `.zip` sem gravar nada no disco. O zip é dado de fora: o tamanho que
//! ele declara é o máximo que se aceita dele, e o conteúdo só vale se a soma conferir no fim.

use flate2::{read::DeflateDecoder, Crc};
use std::io::{Error, ErrorKind, Read, Result};

const END: [u8; 4] = *b"PK\x05\x06";
const CENTRAL: [u8; 4] = *b"PK\x01\x02";
const LOCAL: [u8; 4] = *b"PK\x03\x04";
/// O fim do zip tem 22 bytes, mais um comentário de até 64 KB.
const TAIL: usize = 22 + 0xFFFF;

pub struct Unzipped<'a> {
    data: Box<dyn Read + 'a>,
    crc: Crc,
    expected: u32,
    left: u64,
}

fn bad(why: &str) -> Error {
    Error::new(ErrorKind::InvalidData, why)
}

fn number(bytes: &[u8], at: usize, size: usize) -> Result<usize> {
    let found = bytes.get(at..at + size).ok_or_else(|| bad("zip cortado"))?;
    Ok(found
        .iter()
        .rev()
        .fold(0, |all, b| (all << 8) | *b as usize))
}

/// `limit`: o máximo de bytes depois de aberto.
pub fn first(zip: &[u8], limit: u64) -> Result<Unzipped<'_>> {
    let from = zip.len().saturating_sub(TAIL);
    let end = zip[from..]
        .windows(4)
        .rposition(|w| w == END)
        .ok_or_else(|| bad("sem o fim do zip"))?
        + from;
    let mut at = number(zip, end + 16, 4)?;
    for _ in 0..number(zip, end + 10, 2)?.min(16) {
        if zip
            .get(at..)
            .map_or(true, |rest| !rest.starts_with(&CENTRAL))
        {
            return Err(bad("lista do zip estragada"));
        }
        let name = number(zip, at + 28, 2)?;
        let next = at + 46 + name + number(zip, at + 30, 2)? + number(zip, at + 32, 2)?;
        let size = number(zip, at + 24, 4)?;
        if size == 0 {
            // Uma pasta.
            at = next;
            continue;
        }
        if number(zip, at + 8, 2)? & 1 != 0 {
            return Err(bad("zip com senha"));
        }
        // Zip de mais de 4 GB escreve 0xFFFFFFFF aqui, e também para neste limite.
        if size as u64 > limit {
            return Err(bad("grande demais"));
        }
        let packed = number(zip, at + 20, 4)?;
        let header = number(zip, at + 42, 4)?;
        if zip
            .get(header..)
            .map_or(true, |rest| !rest.starts_with(&LOCAL))
        {
            return Err(bad("arquivo do zip fora do lugar"));
        }
        let start = header + 30 + number(zip, header + 26, 2)? + number(zip, header + 28, 2)?;
        let data = start
            .checked_add(packed)
            .and_then(|stop| zip.get(start..stop))
            .ok_or_else(|| bad("zip cortado"))?;
        return Ok(Unzipped {
            data: match number(zip, at + 10, 2)? {
                0 => Box::new(data),
                8 => Box::new(DeflateDecoder::new(data)),
                _ => return Err(bad("compressão desconhecida")),
            },
            crc: Crc::new(),
            expected: number(zip, at + 16, 4)? as u32,
            left: size as u64,
        });
    }
    Err(bad("zip vazio"))
}

impl Read for Unzipped<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let got = self.data.read(buffer)?;
        if got as u64 > self.left {
            return Err(bad("maior do que dizia"));
        }
        self.left -= got as u64;
        self.crc.update(&buffer[..got]);
        if got == 0 && (self.left > 0 || self.crc.sum() != self.expected) {
            return Err(bad("conteúdo estragado"));
        }
        Ok(got)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use flate2::{write::DeflateEncoder, Compression};
    use std::io::Write;

    /// Um zip de um arquivo só. `size`: o que ele diz que tem dentro.
    pub(crate) fn pack(text: &[u8], size: u32) -> Vec<u8> {
        let mut encoder = DeflateEncoder::new(vec![], Compression::default());
        encoder.write_all(text).unwrap();
        let data = encoder.finish().unwrap();
        let mut crc = Crc::new();
        crc.update(text);
        let about = |out: &mut Vec<u8>| {
            out.extend([20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
            out.extend(crc.sum().to_le_bytes());
            out.extend((data.len() as u32).to_le_bytes());
            out.extend(size.to_le_bytes());
            out.extend([5, 0, 0, 0]);
        };
        let mut zip = LOCAL.to_vec();
        about(&mut zip);
        zip.extend(b"x.log");
        zip.extend(&data);
        let central = zip.len() as u32;
        zip.extend(CENTRAL);
        zip.extend([20, 0]);
        about(&mut zip);
        zip.extend([0; 14]);
        zip.extend(b"x.log");
        let length = zip.len() as u32 - central;
        zip.extend(END);
        zip.extend([0, 0, 0, 0, 1, 0, 1, 0]);
        zip.extend(length.to_le_bytes());
        zip.extend(central.to_le_bytes());
        zip.extend([0, 0]);
        zip
    }

    fn open(zip: &[u8], limit: u64) -> Result<String> {
        let mut text = String::new();
        first(zip, limit)?.read_to_string(&mut text)?;
        Ok(text)
    }

    #[test]
    fn abre_o_arquivo_e_confere_a_soma() {
        let zip = pack(b"uma linha\n", 10);
        assert_eq!(open(&zip, 100).unwrap(), "uma linha\n");
        let mut wrong = zip.clone();
        let crc = zip.windows(4).position(|w| w == CENTRAL).unwrap() + 16;
        wrong[crc] ^= 1;
        assert!(open(&wrong, 100).is_err());
    }

    #[test]
    fn zip_que_cresce_demais_para_no_que_declarou() {
        let bomb = vec![b'a'; 5 << 20];
        // Honesto e grande: nem começa.
        assert!(first(&pack(&bomb, bomb.len() as u32), 1 << 20).is_err());
        // Mentiroso: diz dez bytes, e para antes de passar do primeiro pedaço.
        let zip = pack(&bomb, 10);
        let mut reader = first(&zip, 1 << 20).unwrap();
        assert!(reader.read(&mut [0; 4096]).is_err());
    }

    #[test]
    fn zip_estragado_em_qualquer_ponto_nao_derruba_o_programa() {
        let zip = pack(&b"2026-12-30 10:00:00 a;b;c\n".repeat(50), 1300);
        for cut in 0..zip.len() {
            open(&zip[..cut], 1 << 20).ok();
            let mut wrong = zip.clone();
            wrong[cut] = !wrong[cut];
            open(&wrong, 1 << 20).ok();
        }
        assert!(open(b"", 10).is_err());
    }
}

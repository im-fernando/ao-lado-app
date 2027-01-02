//! O Windows por baixo de `ao_lado::network`: as placas, o registro de endereço repetido e as portas.

use ao_lado::{
    network::{clashes_from_log, Address, Card, Clash, Wire},
    system_command::output,
};
use std::{
    net::{Ipv4Addr, TcpStream, ToSocketAddrs},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use windows::Win32::{
    NetworkManagement::{
        IpHelper::{
            GetAdaptersAddresses, SendARP, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST,
            GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
        },
        Ndis::IfOperStatusUp,
    },
    Networking::WinSock::{
        IpDadStateDuplicate, IpPrefixOriginDhcp, AF_INET, SOCKADDR_IN, SOCKET_ADDRESS,
    },
};

const DOOR_LIMIT: Duration = Duration::from_secs(4);
const LOG_LIMIT: Duration = Duration::from_secs(20);
/// O endereço com que o próprio Windows confere se há internet.
const WEB: &str = "www.msftconnecttest.com:80";
const CABLE: u32 = 6;
const WIFI: u32 = 71;

/// O que só o resto do programa sabe.
pub struct WindowsWire {
    /// Endereço e porta em que o servidor chama este computador.
    pub calls: fn() -> String,
    /// Endereço e porta por onde passa a tela.
    pub screen: fn() -> String,
    pub registered: fn() -> Option<bool>,
}

fn reaches(place: &str) -> Option<bool> {
    let places = place.to_socket_addrs().ok()?;
    Some(
        places
            .take(2)
            .any(|at| TcpStream::connect_timeout(&at, DOOR_LIMIT).is_ok()),
    )
}

/// SAFETY: `address` veio do Windows, e a memória dele ainda existe.
unsafe fn ipv4(address: &SOCKET_ADDRESS) -> Option<Ipv4Addr> {
    let socket = address.lpSockaddr.as_ref()?;
    if socket.sa_family != AF_INET {
        return None;
    }
    let found = address
        .lpSockaddr
        .cast::<SOCKADDR_IN>()
        .read_unaligned()
        .sin_addr
        .S_un
        .S_addr;
    // Já vem na ordem da rede.
    Some(Ipv4Addr::from(found.to_ne_bytes()))
}

impl Wire for WindowsWire {
    fn cards(&self) -> Option<Vec<Card>> {
        let flags = GAA_FLAG_INCLUDE_GATEWAYS
            | GAA_FLAG_SKIP_ANYCAST
            | GAA_FLAG_SKIP_MULTICAST
            | GAA_FLAG_SKIP_DNS_SERVER;
        // De oito em oito: a estrutura começa com um número de 64 bits.
        let mut block = vec![0u64; 2 * 1024];
        // A lista pode crescer entre perguntar o tamanho e ler.
        for _ in 0..3 {
            let mut size = (block.len() * 8) as u32;
            let first = block.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
            // SAFETY: o bloco tem o tamanho que se diz.
            let code = unsafe {
                GetAdaptersAddresses(u32::from(AF_INET.0), flags, None, Some(first), &mut size)
            };
            match code {
                0 => {
                    let mut cards = vec![];
                    let mut at = first.cast_const();
                    // SAFETY: os ponteiros apontam para dentro do bloco, que vive até o fim daqui.
                    while let Some(adapter) = unsafe { at.as_ref() } {
                        at = adapter.Next;
                        // SAFETY: como acima.
                        cards.extend(unsafe { card(adapter) });
                    }
                    return Some(cards);
                }
                // ERROR_BUFFER_OVERFLOW, com o tamanho que precisa.
                111 => block = vec![0u64; size as usize / 8 + 1],
                // ERROR_NO_DATA: nenhuma placa com IPv4.
                232 => return Some(vec![]),
                _ => return None,
            }
        }
        None
    }

    fn clashes(&self, within: Duration) -> Vec<Clash> {
        let query = format!(
            "*[System[Provider[@Name='Tcpip'] and (EventID=4198 or EventID=4199) and \
             TimeCreated[timediff(@SystemTime) <= {}]]]",
            within.as_millis()
        );
        let query = format!("/q:{query}");
        let args = ["qe", "System", &query, "/c:20", "/rd:true", "/f:xml"];
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);
        output("wevtutil.exe", &args, LOG_LIMIT)
            .map(|xml| clashes_from_log(&xml, now))
            .unwrap_or_default()
    }

    fn gateway_answers(&self, gateway: Ipv4Addr) -> bool {
        // Pergunta na rede de dentro: há roteador que não responde ao ping.
        let mut device = [0u8; 8];
        let mut size = device.len() as u32;
        let gateway = u32::from_ne_bytes(gateway.octets());
        // SAFETY: cabe o número da placa, e o tamanho é o de `device`.
        unsafe { SendARP(gateway, 0, device.as_mut_ptr().cast(), &mut size) == 0 }
    }

    fn web(&self) -> Option<bool> {
        reaches(WEB)
    }

    fn reaches_calls(&self) -> bool {
        reaches(&(self.calls)()).unwrap_or(false)
    }

    fn reaches_screen(&self) -> bool {
        reaches(&(self.screen)()).unwrap_or(false)
    }

    fn registered(&self) -> Option<bool> {
        (self.registered)()
    }
}

/// SAFETY: `adapter` e tudo o que ele aponta vieram do Windows, e ainda existem.
unsafe fn card(adapter: &IP_ADAPTER_ADDRESSES_LH) -> Option<Card> {
    if adapter.OperStatus != IfOperStatusUp || ![CABLE, WIFI].contains(&adapter.IfType) {
        return None;
    }
    let mut card = Card::default();
    let mut at = adapter.FirstGatewayAddress.cast_const();
    while let Some(gateway) = at.as_ref() {
        at = gateway.Next;
        card.gateway = card.gateway.or(ipv4(&gateway.Address));
    }
    let name = adapter.Description.to_string().unwrap_or_default();
    // Placa de máquina virtual, sem saída: fica ligada mesmo com o cabo solto.
    if card.gateway.is_none() && name.to_lowercase().contains("virtual") {
        return None;
    }
    let mut at = adapter.FirstUnicastAddress.cast_const();
    while let Some(own) = at.as_ref() {
        at = own.Next;
        if let Some(ip) = ipv4(&own.Address) {
            card.addresses.push(Address {
                ip,
                duplicate: own.DadState == IpDadStateDuplicate,
                automatic: own.PrefixOrigin == IpPrefixOriginDhcp,
            });
        }
    }
    Some(card)
}

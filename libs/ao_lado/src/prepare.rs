//! Computador novo, ou trocado: o que o webPosto precisa encontrar aqui antes de ser instalado. Só
//! olha. Não instala, não muda configuração, e não manda comando a equipamento nenhum.

use crate::{
    printer,
    repair::Undo,
    tune::{starter_id, Drive},
};
use serde::{Deserialize, Serialize};
use std::{
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::Duration,
};

const KNOCK: Duration = Duration::from_secs(3);
/// O serviço que conversa com o concentrador. Alguns equipamentos só aceitam uma conversa por vez.
const PUMPS: &str = "webpostoleituraautomacao";

/// O que a pessoa informou, e que só se confere daqui de dentro.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Order {
    pub hub: Option<Place>,
    pub server: Option<Place>,
    /// Alguém combinou com a pista. Sem isto, onde já há webPosto não se bate no concentrador.
    pub sure: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Place {
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Knock {
    Answers,
    Silent,
    /// Alguém daqui já conversa com ele: bater de novo poderia derrubar a pista.
    Busy,
}

/// O que o Windows respondeu. O que ele não sabe vem vazio, e isso não é o mesmo que estar certo.
#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Facts {
    pub bits64: Option<bool>,
    /// Quem está usando é administrador. Vazio com ninguém dentro, ou com dois.
    pub admin: Option<bool>,
    pub zone: String,
    /// Minutos em relação a Greenwich, agora.
    pub offset: Option<i32>,
    /// O Windows acerta a hora pela internet.
    pub auto_time: Option<bool>,
    /// Minutos até dormir, na tomada. Zero é nunca.
    pub sleep: Option<u32>,
    pub hibernate: Option<u32>,
    /// O Windows pode desligar as entradas USB para economizar.
    pub usb_naps: Option<bool>,
    pub nets: Vec<Net>,
    /// Quem já atende nas portas que o webPosto usa.
    pub listening: Vec<Listener>,
    pub services: Vec<Service>,
    /// Há a pasta do webPosto.
    pub folder: bool,
    pub antivirus: Vec<String>,
    /// O Windows espera um reinício para terminar de se atualizar.
    pub restart: bool,
    pub coms: Vec<Com>,
}

#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Net {
    pub name: String,
    pub address: String,
    /// O número veio do roteador, e pode mudar.
    pub automatic: bool,
    /// `Public`, `Private` ou `DomainAuthenticated`.
    pub profile: String,
    pub wireless: bool,
    pub index: u32,
    pub gateway: String,
    /// O número de fábrica do roteador. Não sai daqui: lá fora vai só `router`.
    #[serde(skip_serializing)]
    pub mac: String,
    /// O mesmo roteador tem sempre o mesmo. Vazio: não deu para reconhecer.
    #[serde(skip_deserializing)]
    pub router: String,
}

impl Net {
    pub fn router_id(&self) -> String {
        let mac: String = self
            .mac
            .chars()
            .filter(char::is_ascii_hexdigit)
            .collect::<String>()
            .to_uppercase();
        if mac.len() != 12 || mac.chars().all(|c| c == '0') || mac.chars().all(|c| c == 'F') {
            return String::new();
        }
        starter_id("router", &mac)
    }
}

#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Listener {
    pub port: u16,
    pub program: String,
}

#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Service {
    pub name: String,
    pub program: String,
    pub running: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Com {
    pub port: String,
    pub name: String,
    /// O código do Windows. Zero é certo.
    pub problem: u32,
}

#[derive(Debug, Serialize)]
pub struct Queue {
    pub name: String,
    pub port: String,
}

#[derive(Debug, Serialize)]
pub struct Look {
    #[serde(flatten)]
    pub facts: Facts,
    pub drives: Vec<Drive>,
    /// `None`: não deu para perguntar ao Windows.
    pub printers: Option<Vec<Queue>>,
    /// As entradas USB com impressora ligada agora.
    pub places: Vec<printer::Place>,
    pub internet: bool,
    pub hub: Option<Knock>,
    pub server: Option<Knock>,
    /// Os consertos daqui que dá para desfazer. Quem não manda isto não sabe consertar.
    pub undo: Vec<Undo>,
    /// O fuso que alguém já disse ser o do posto, em minutos.
    pub chosen: Option<i32>,
    /// Este programa acerta o fuso e a hora sozinho.
    pub keeps: bool,
    /// E aqui não mexeu: não dá para saber qual é o fuso certo.
    pub doubt: bool,
}

/// O Windows por baixo.
pub trait Surveyor: Send {
    fn facts(&mut self) -> Option<Facts>;
    fn knock(&self, address: SocketAddr) -> bool {
        TcpStream::connect_timeout(&address, KNOCK).is_ok()
    }
    /// A nuvem da Quality atende daqui. Com o Ao Lado conversando, internet há: pode ser bloqueio.
    fn cloud(&self) -> bool;
}

/// Abre e fecha, sem mandar nada.
fn knock(surveyor: &dyn Surveyor, place: &Place) -> Result<Knock, String> {
    let host: Ipv4Addr = place.host.parse().map_err(|_| WRONG.to_owned())?;
    // Só dentro do posto: daqui não se sai batendo em porta da internet.
    if place.port == 0 || !host.is_private() {
        return Err(WRONG.to_owned());
    }
    let there = surveyor.knock(SocketAddr::from((host, place.port)));
    Ok(if there { Knock::Answers } else { Knock::Silent })
}

const WRONG: &str = "O endereço precisa ser da rede do posto, como 192.168.0.50.";
const SILENT: &str = "O Windows deste computador não respondeu. Tente de novo.";

pub fn look(
    surveyor: &mut dyn Surveyor,
    order: &Order,
    drives: Vec<Drive>,
    printers: Option<printer::Look>,
) -> Result<Look, String> {
    let mut facts = surveyor.facts().ok_or(SILENT)?;
    for net in &mut facts.nets {
        net.router = net.router_id();
    }
    let reading = facts
        .services
        .iter()
        .any(|s| s.running && s.program.to_lowercase().starts_with(PUMPS));
    let hub = match &order.hub {
        Some(_) if reading => Some(Knock::Busy),
        Some(_) if facts.folder && !order.sure => None,
        Some(place) => Some(knock(surveyor, place)?),
        None => None,
    };
    let server = match &order.server {
        Some(place) => Some(knock(surveyor, place)?),
        None => None,
    };
    let (printers, places) = match printers {
        Some(look) => (
            Some(
                look.printers
                    .into_iter()
                    .map(|p| Queue {
                        name: p.name,
                        port: p.port,
                    })
                    .collect(),
            ),
            look.places,
        ),
        None => (None, vec![]),
    };
    Ok(Look {
        facts,
        drives,
        printers,
        places,
        internet: surveyor.cloud(),
        hub,
        server,
        undo: vec![],
        chosen: None,
        keeps: false,
        doubt: false,
    })
}

/// O que `Facts` lê. Nada aqui grava: só `Get-`, e o `powercfg` com `/q`, que consulta.
pub fn script() -> String {
    SCRIPT
        .replace("@NETS@", NETS)
        .replace("@TIME@", TIME)
        .replace('\n', "")
}

/// As redes com saída, e o roteador de cada uma.
pub(crate) const NETS: &str = r"$rt=@(Get-NetRoute -DestinationPrefix '0.0.0.0/0'|%{$_.InterfaceIndex});
$nt=@(Get-NetIPAddress -AddressFamily IPv4|?{$rt -contains $_.InterfaceIndex}|%{$i=$_.InterfaceIndex;$a=Get-NetAdapter -InterfaceIndex $i;$gw=[string](Get-NetRoute -DestinationPrefix '0.0.0.0/0' -InterfaceIndex $i|Sort-Object RouteMetric|Select-Object -First 1).NextHop;$mc=[string](Get-NetNeighbor -InterfaceIndex $i -IPAddress $gw|Select-Object -First 1).LinkLayerAddress;[ordered]@{name=[string]$_.InterfaceAlias;address=[string]$_.IPAddress;automatic=([string]$_.PrefixOrigin -eq 'Dhcp');profile=[string](Get-NetConnectionProfile -InterfaceIndex $i).NetworkCategory;wireless=([string]$a.PhysicalMediaType -like '*802.11*');index=[int]$i;gateway=$gw;mac=$mc}});";
/// Ligado é ter de onde perguntar, e o serviço não estar desativado.
pub(crate) const TIME: &str = r"$tk='HKLM:\SYSTEM\CurrentControlSet\Services\W32Time';$tp=Get-ItemProperty -LiteralPath ($tk+'\Parameters');$ts=(Get-ItemProperty -LiteralPath $tk).Start;";

const SCRIPT: &str = r"[Console]::OutputEncoding=[Text.Encoding]::UTF8;$ErrorActionPreference='SilentlyContinue';
function Idle($group,$setting){$h=@(powercfg /q SCHEME_CURRENT $group $setting|Select-String ':\s*0x([0-9a-fA-F]{8})\s*$'|%{[Convert]::ToUInt32($_.Matches[0].Groups[1].Value,16)});if($h.Count -ge 2){$h[$h.Count-2]}else{$null}};
$sl=Idle 'SUB_SLEEP' 'STANDBYIDLE';$hi=Idle 'SUB_SLEEP' 'HIBERNATEIDLE';$us=Idle '2a737441-1930-4402-8d77-b2bebba308a3' '48e6b7a6-50f5-4782-a5d4-53bb8f07e226';
$sd=@(Get-CimInstance Win32_Process|?{$_.Name -eq 'explorer.exe'}|%{[string]($_|Invoke-CimMethod -MethodName GetOwnerSid).Sid}|Sort-Object -Unique);
$ad=$null;if($sd.Count -eq 1 -and $sd[0]){$mb=@(Get-LocalGroupMember -SID 'S-1-5-32-544'|%{[string]$_.SID.Value});if($mb.Count){$ad=[bool]($mb -contains $sd[0])}};
$tz=Get-TimeZone;
@NETS@
@TIME@
$ls=@(Get-NetTCPConnection -State Listen|?{5432,5433,8080,8090 -contains $_.LocalPort}|Sort-Object LocalPort -Unique|%{[ordered]@{port=[int]$_.LocalPort;program=[string](Get-Process -Id $_.OwningProcess).ProcessName}});
$sv=@(Get-CimInstance Win32_Service|?{$_.PathName -match '(pg_ctl|postgres|webPosto\w*|IntegraWebService)\.exe'}|%{$m=[regex]::Match([string]$_.PathName,'(?i)(pg_ctl|postgres|webPosto\w*|IntegraWebService)\.exe');[ordered]@{name=[string]$_.Name;program=$m.Value;running=([string]$_.State -eq 'Running')}});
$av=@(Get-CimInstance -Namespace root/SecurityCenter2 -ClassName AntiVirusProduct|%{[string]$_.displayName}|Sort-Object -Unique);
$rs=[bool]((Test-Path -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending') -or (Test-Path -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired'));
$cm=@(Get-CimInstance Win32_PnPEntity|?{$_.PNPClass -eq 'Ports' -and [string]$_.Name -match '\((COM\d+)\)'}|%{$n=[string]$_.Name;[ordered]@{port=[regex]::Match($n,'\((COM\d+)\)').Groups[1].Value;name=($n -replace '\s*\(COM\d+\)','');problem=[int]$_.ConfigManagerErrorCode}});
ConvertTo-Json -Depth 4 -Compress ([ordered]@{bits64=[Environment]::Is64BitOperatingSystem;admin=$ad;zone=[string]$tz.Id;offset=$(if($tz){[int]$tz.GetUtcOffset((Get-Date)).TotalMinutes}else{$null});auto_time=$(if($tp.Type){($tp.Type -ne 'NoSync') -and ($ts -ne 4)}else{$null});sleep=$(if($null -ne $sl){[int]($sl/60)}else{$null});hibernate=$(if($null -ne $hi){[int]($hi/60)}else{$null});usb_naps=$(if($null -ne $us){[bool]$us}else{$null});nets=$nt;listening=$ls;services=$sv;folder=[bool](Test-Path -LiteralPath 'C:\Quality');antivirus=$av;restart=$rs;coms=$cm});exit 0";

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        facts: Option<Facts>,
        open: Vec<&'static str>,
        asked: RefCell<Vec<String>>,
    }
    impl Surveyor for Fake {
        fn facts(&mut self) -> Option<Facts> {
            self.facts.clone()
        }
        fn knock(&self, address: SocketAddr) -> bool {
            let address = address.to_string();
            let there = self.open.contains(&address.as_str());
            self.asked.borrow_mut().push(address);
            there
        }
        fn cloud(&self) -> bool {
            true
        }
    }
    fn place(host: &str, port: u16) -> Option<Place> {
        Some(Place {
            host: host.into(),
            port,
        })
    }
    fn fake(services: Vec<Service>) -> Fake {
        Fake {
            facts: Some(Facts {
                services,
                ..Facts::default()
            }),
            open: vec!["192.168.1.50:857"],
            ..Fake::default()
        }
    }

    #[test]
    fn bate_no_concentrador_e_no_servidor_so_quando_pedem() {
        let mut pc = fake(vec![]);
        let seen = look(&mut pc, &Order::default(), vec![], None).unwrap();
        assert_eq!((seen.hub, seen.server), (None, None));
        assert!(pc.asked.borrow().is_empty());
        let order = Order {
            hub: place("192.168.1.50", 857),
            server: place("192.168.1.10", 5432),
            ..Order::default()
        };
        let seen = look(&mut pc, &order, vec![], None).unwrap();
        assert_eq!(seen.hub, Some(Knock::Answers));
        assert_eq!(seen.server, Some(Knock::Silent));
    }

    #[test]
    fn com_a_leitura_das_bombas_ligada_nao_bate_no_concentrador() {
        let reading = |running| Service {
            name: "x".into(),
            program: "webPostoLeituraAutomacao.exe".into(),
            running,
        };
        let order = Order {
            hub: place("192.168.1.50", 857),
            ..Order::default()
        };
        let mut pc = fake(vec![reading(true)]);
        let seen = look(&mut pc, &order, vec![], None).unwrap();
        assert_eq!(seen.hub, Some(Knock::Busy));
        assert!(pc.asked.borrow().is_empty());
        let mut pc = fake(vec![reading(false)]);
        let seen = look(&mut pc, &order, vec![], None).unwrap();
        assert_eq!(seen.hub, Some(Knock::Answers));
    }

    #[test]
    fn onde_ja_ha_webposto_so_bate_com_alguem_de_acordo() {
        for sure in [false, true] {
            let mut pc = fake(vec![]);
            pc.facts.as_mut().unwrap().folder = true;
            let order = Order {
                hub: place("192.168.1.50", 857),
                sure,
                ..Order::default()
            };
            let seen = look(&mut pc, &order, vec![], None).unwrap();
            assert_eq!(seen.hub, sure.then_some(Knock::Answers));
            assert_eq!(pc.asked.borrow().len(), usize::from(sure));
        }
    }

    #[test]
    fn so_bate_dentro_da_rede_do_posto() {
        for host in [
            "8.8.8.8",
            "127.0.0.1",
            "169.254.1.1",
            "concentrador",
            "",
            "10.0.0",
        ] {
            let mut pc = fake(vec![]);
            let order = Order {
                hub: place(host, 857),
                ..Order::default()
            };
            assert!(look(&mut pc, &order, vec![], None).is_err(), "{host}");
            assert!(pc.asked.borrow().is_empty());
        }
    }

    #[test]
    fn o_que_o_windows_nao_sabe_fica_sem_resposta() {
        let facts: Facts = serde_json::from_str(
            r#"{"bits64":true,"admin":null,"zone":"SA Eastern Standard Time","offset":-180,"sleep":30,"hibernate":null,"usb_naps":true,"nets":[{"name":"Ethernet","address":"192.168.1.40","automatic":true,"profile":"Public","wireless":false}],"listening":[],"services":[],"folder":false,"antivirus":["Windows Defender"],"restart":false,"coms":[{"port":"COM3","name":"USB Serial","problem":0}]}"#,
        )
        .unwrap();
        assert_eq!((facts.admin, facts.hibernate), (None, None));
        assert_eq!(facts.sleep, Some(30));
        assert!(look(&mut Fake::default(), &Order::default(), vec![], None).is_err());
    }

    #[test]
    fn o_roteador_e_reconhecido_e_o_numero_dele_nao_sai_daqui() {
        let net = |mac: &str| Net {
            mac: mac.into(),
            ..Net::default()
        };
        let known = net("A4-2B-B0-11-22-33").router_id();
        assert_eq!(known, net("a4:2b:b0:11:22:33").router_id());
        assert_ne!(known, net("A4-2B-B0-11-22-34").router_id());
        for none in ["", "00-00-00-00-00-00", "FF-FF-FF-FF-FF-FF", "A4-2B"] {
            assert_eq!(net(none).router_id(), "");
        }
        let mut pc = fake(vec![]);
        pc.facts.as_mut().unwrap().nets = vec![net("A4-2B-B0-11-22-33")];
        let seen = look(&mut pc, &Order::default(), vec![], None).unwrap();
        let text = serde_json::to_string(&seen).unwrap();
        assert!(text.contains(&known) && !text.contains("A4-2B"));
    }

    #[test]
    fn a_consulta_nao_grava_nada() {
        let script = script();
        for verb in [
            "Set-",
            "New-",
            "Remove-",
            "Add-",
            "Stop-",
            "Start-",
            "Restart-",
            "Enable-",
            "Disable-",
            "Invoke-Expression",
            "/change",
            "/set",
            "Out-File",
        ] {
            assert!(!script.contains(verb), "{verb}");
        }
        // A linha de comando do Windows para em 32 mil letras.
        assert!(script.len() < 20_000);
    }
}

//! Entrar quando a rede daqui bloqueia o servidor de conexão e o site passa.
//!
//! Este computador sai ao encontro de quem quer entrar, no repasse pelo endereço do site. É uma conexão só,
//! para um acesso: nenhuma opção do motor muda, e o registro normal nem fica sabendo. Dali em diante é o
//! caminho de sempre: a identidade assinada por este computador, a cifra e o passe.

use crate::server::{create_tcp_connection, ConnectionMeta, ServerPtr};
use ao_lado::worker::Meeting;
use hbb_common::{
    config::{option2bool, Config, CONNECT_TIMEOUT},
    log,
    rendezvous_proto::{RendezvousMessage, RequestRelay},
    tokio::runtime::Handle,
    websocket::WsFramedStream,
    ResultType, Stream,
};
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::OnceLock,
};

static DESK: OnceLock<(Handle, ServerPtr)> = OnceLock::new();

/// Quem recebe as conexões já está de pé. Chame de dentro do tokio.
pub fn serve(server: ServerPtr) {
    DESK.set((Handle::current(), server)).ok();
}

pub fn attend(meeting: Meeting) {
    // Sem ninguém para receber ainda, este encontro se perde, e quem entra tenta de novo.
    let Some((runtime, server)) = DESK.get() else {
        return;
    };
    // Quem desligou o acesso neste computador desligou por aqui também.
    if option2bool("stop-service", &Config::get_option("stop-service")) {
        return;
    }
    log::info!("Ao Lado: entrada pelo caminho de reserva");
    let server = server.clone();
    runtime.spawn(async move {
        if let Err(e) = meet(server, meeting).await {
            log::warn!("Ao Lado: caminho de reserva não abriu: {}", e);
        }
    });
}

async fn meet(server: ServerPtr, Meeting { relay, code }: Meeting) -> ResultType<()> {
    // Direto, e não por `connect_tcp`: lá, endereço de WebSocket depende da opção que tira o registro do ar.
    let stream = WsFramedStream::new(&relay, None, CONNECT_TIMEOUT).await?;
    let mut stream = Stream::WebSocket(stream);
    let mut request = RendezvousMessage::new();
    request.set_request_relay(RequestRelay {
        licence_key: crate::get_key(true).await,
        uuid: code,
        ..Default::default()
    });
    stream.send(&request).await?;
    // Daqui não se sabe o endereço de quem entra. Este não cabe em lista nenhuma de endereços aceitos: com
    // a lista ligada, o motor recusa.
    let unknown = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
    create_tcp_connection(server, stream, unknown, true, ConnectionMeta::default()).await
}

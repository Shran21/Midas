use std::{net::SocketAddr, time::Duration};

use super::settings::Relay;

const TEMPLATE: &str = include_str!("../../turn/eturnal.yml");
/// Tells a configuration written here from one that was there before.
pub const MARK: &str = "# eturnal TURN relay for MIDAS remote support";

pub fn configuration(relay: &Relay, secret: &str) -> Result<String, String> {
    let mut text = TEMPLATE.to_owned();
    let mut fill = |from: &str, to: String| {
        if text.matches(from).count() != 1 {
            return Err(format!("the relay template has no single {from:?}"));
        }
        text = text.replace(from, &to);
        Ok(())
    };
    fill(
        "\"FILL IN: the MIDAS TURN secret, at least 16 characters\"",
        format!("\"{secret}\""),
    )?;
    fill(
        "\"FILL IN: public IPv4 address\"",
        format!("\"{}\"", relay.address),
    )?;
    if let Some(address) = relay.address6 {
        fill(
            "# relay_ipv6_addr: \"FILL IN: public IPv6 address\"",
            format!("relay_ipv6_addr: \"{address}\""),
        )?;
    }
    Ok(text)
}

pub fn urls(relay: &Relay) -> String {
    format!(
        "turn:{0}:3478?transport=udp,turn:{0}:3478?transport=tcp",
        relay.host
    )
}

/// Asks the relay for our own address (STUN binding, RFC 8489); a working relay answers that.
pub async fn probe(address: SocketAddr) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("the relay cannot be asked: {error}");
    let local: SocketAddr = if address.is_ipv4() {
        (std::net::Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (std::net::Ipv6Addr::UNSPECIFIED, 0).into()
    };
    let socket = tokio::net::UdpSocket::bind(local).await.map_err(failed)?;
    socket.connect(address).await.map_err(failed)?;
    let mut request = [0u8; 20];
    request[1] = 1;
    request[4..8].copy_from_slice(&0x2112_A442u32.to_be_bytes());
    getrandom::fill(&mut request[8..]).map_err(|error| error.to_string())?;
    for _ in 0..5 {
        socket.send(&request).await.map_err(failed)?;
        let mut answer = [0u8; 512];
        if let Ok(Ok(length)) =
            tokio::time::timeout(Duration::from_secs(1), socket.recv(&mut answer)).await
            && length >= 20
            && answer[..2] == [1, 1]
            && answer[4..20] == request[4..20]
        {
            return Ok(());
        }
    }
    Err("the relay does not answer on UDP port 3478".into())
}

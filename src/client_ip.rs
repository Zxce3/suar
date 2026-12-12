//! The address a request really came from.

use ipnet::IpNet;
use std::net::IpAddr;

/// `X-Forwarded-For` is only believed when the peer is a trusted proxy; then the right-most entry
/// that is not itself a trusted proxy wins, because everything left of it is client-supplied.
pub fn client_ip<'a>(peer: IpAddr, forwarded: impl DoubleEndedIterator<Item = &'a str>, trusted: &[IpNet]) -> IpAddr {
    let is_trusted = |ip: IpAddr| trusted.iter().any(|net| net.contains(&ip));
    let mut client = peer.to_canonical();
    if !is_trusted(client) {
        return client;
    }
    for entry in forwarded.rev().flat_map(|header| header.rsplit(',')) {
        let Ok(ip) = entry.trim().parse::<IpAddr>() else {
            break;
        };
        client = ip.to_canonical();
        if !is_trusted(client) {
            break;
        }
    }
    client
}

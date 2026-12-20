// Shared with the pinned Android room runtime. Both sides read the same EasyTier peer format.
use super::Url;
use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

const MAX_NODES: usize = 8;
const MAX_INVITE_LEN: usize = 8192;
// Hosts also try a non-geolocated community bootstrap. It is shared only if
// EasyTier reports an established public connection, just like upstream nodes.
pub(crate) const HOST_BOOTSTRAP: &str = "tcp://et.sumnight.top:11010";
const PREFIX: &str = "bamboo://room/";
const INVALID: &str = "请输入有效的陶瓦房间码或邀请";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomInvite {
    pub(crate) room: String,
    pub(crate) nodes: Vec<String>,
}

impl RoomInvite {
    pub fn parse(input: &str) -> Result<Self, &'static str> {
        let input = input.trim();
        if input.len() > MAX_INVITE_LEN {
            return Err(INVALID);
        }

        let (code, query) = if let Some(invite) = input.strip_prefix(PREFIX) {
            let (code, query) = invite.split_once('?').ok_or(INVALID)?;
            (code, Some(query))
        } else {
            (input, None)
        };

        let room = code
            .to_ascii_uppercase()
            .replace('O', "0")
            .replace('I', "1");
        let digits = room.strip_prefix("U/").ok_or(INVALID)?;
        let alphabet = b"0123456789ABCDEFGHJKLMNPQRSTUVWXYZ";

        if digits.len() != 19 || !digits.split('-').all(|group| group.len() == 4) {
            return Err(INVALID);
        }

        let mut checksum = 0u16;
        for c in digits.bytes().rev().filter(|&c| c != b'-') {
            let digit = alphabet.iter().position(|&v| v == c).ok_or(INVALID)?;
            checksum = (checksum * 34 + digit as u16) % 7;
        }

        if checksum != 0 {
            return Err(INVALID);
        }

        let mut nodes = Vec::new();
        if let Some(query) = query {
            let url = Url::parse(input).map_err(|_| INVALID)?;
            if query.is_empty() || url.fragment().is_some() {
                return Err(INVALID);
            }

            for (index, (key, value)) in url.query_pairs().enumerate() {
                if key != "node" || index >= MAX_NODES {
                    return Err(INVALID);
                }

                let node = public_node(&value).ok_or(INVALID)?;
                if !nodes.contains(&node) {
                    nodes.push(node);
                }
            }

            if nodes.is_empty() {
                return Err(INVALID);
            }
        }

        Ok(Self { room, nodes })
    }

    pub fn share(room: &str, nodes: &[String]) -> Option<String> {
        if nodes.is_empty() {
            return None;
        }

        let mut url = Url::parse(&format!("{PREFIX}{room}")).ok()?;
        for node in nodes.iter().take(MAX_NODES) {
            let previous = url.clone();
            url.query_pairs_mut().append_pair("node", node);

            if url.as_str().len() > MAX_INVITE_LEN {
                return previous.query().map(|_| previous.to_string());
            }
        }

        Some(url.into())
    }
}

fn public_v4(a: Ipv4Addr) -> bool {
    let [first, second, ..] = a.octets();

    !(a.is_private()
        || a.is_loopback()
        || a.is_link_local()
        || a.is_documentation()
        || first == 0
        || first >= 224
        || (first == 100 && (64..128).contains(&second))
        || (first == 198 && (second == 18 || second == 19))
        || a.octets()[..3] == [192, 0, 0])
}

fn public_node(raw: &str) -> Option<String> {
    if raw.len() > 512 || raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }

    let url = Url::parse(raw).ok()?;
    let ws = matches!(url.scheme(), "ws" | "wss");

    if !(ws || matches!(url.scheme(), "tcp" | "udp" | "quic" | "wg"))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !ws && (!matches!(url.path(), "" | "/") || url.port().is_none())
        || url.port() == Some(0)
    {
        return None;
    }

    // Custom transport schemes use an opaque URL host. Normalize it under
    // DNS/IP host rules as well (including abbreviated/hex IPv4 literals).
    let hostname = Url::parse(&format!("http://{}/", url.host_str()?)).ok()?;
    let host = hostname
        .host_str()?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    let public = match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(a)) => public_v4(a),
        Ok(IpAddr::V6(a)) => {
            a.segments()[0] & 0xe000 == 0x2000 && a.segments()[..2] != [0x2001, 0xdb8]
        }
        Err(_) => {
            host.contains('.')
                && host.split('.').all(|l| {
                    !l.is_empty()
                        && !l.starts_with('-')
                        && !l.ends_with('-')
                        && l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                })
                && ![".localhost", ".local", ".internal", ".lan", ".home.arpa"]
                    .iter()
                    .any(|s| host.ends_with(s))
                && !host.rsplit('.').next()?.bytes().all(|c| c.is_ascii_digit())
        }
    };

    public.then(|| url.to_string())
}

/// Pinned EasyTier 2.5 keeps a directory URL in remote_addr and the connected
/// transport URL in tunnel_type. Only outbound connections to a public peer
/// are invitations; other players' socket addresses must stay private.
pub(crate) fn connected_nodes(peers: &serde_json::Value) -> Vec<String> {
    let mut nodes = Vec::new();
    for pair in peers.as_array().into_iter().flatten() {
        if pair
            .pointer("/route/feature_flag/is_public_server")
            .and_then(|v| v.as_bool())
            != Some(true)
        {
            continue;
        }

        for conn in pair
            .pointer("/peer/conns")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            if conn["is_client"] != true || conn["is_closed"] != false {
                continue;
            }

            let tunnel = &conn["tunnel"];
            let Some(remote) = tunnel.pointer("/remote_addr/url").and_then(|v| v.as_str()) else {
                continue;
            };

            let endpoint = if remote.starts_with("https://") || remote.starts_with("http://") {
                let Some((prefix, endpoint)) = tunnel["tunnel_type"]
                    .as_str()
                    .and_then(|v| v.split_once('-'))
                else {
                    continue;
                };

                if !matches!(prefix, "BodyUrls" | "RedirectToQuery" | "RedirectToUrl") {
                    continue;
                }

                endpoint
            } else {
                remote
            };

            if let Some(node) = public_node(endpoint)
                && !nodes.contains(&node)
            {
                nodes.push(node);
            }
        }
    }

    nodes.sort_unstable();
    nodes.truncate(MAX_NODES);
    nodes
}

#[derive(Default)]
pub(crate) struct PublicNodes {
    next_check: Option<Instant>,
    first_connection: Option<Instant>,
    nodes: Vec<String>,
}

impl PublicNodes {
    pub(crate) fn read(&mut self, load: impl FnOnce() -> Vec<String>) -> &[String] {
        if self.next_check.is_none_or(|next| Instant::now() >= next) {
            self.nodes = load();
            let now = Instant::now();
            let seconds = match self.nodes.len() {
                0 => {
                    self.first_connection = None;
                    1
                }
                1 => {
                    // Directory and TCP handshakes finish independently. Allow
                    // the first invitation to include both when available.
                    let first = *self.first_connection.get_or_insert(now);
                    if now.duration_since(first) < Duration::from_secs(2) {
                        self.nodes.clear();
                        1
                    } else {
                        3
                    }
                }
                _ => {
                    self.first_connection.get_or_insert(now);
                    10
                }
            };

            self.next_check = Some(now + Duration::from_secs(seconds));
        }

        &self.nodes
    }
}

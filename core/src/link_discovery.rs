//! Devices on the same link whatever their address, for the deep profile.
//!
//! A device whose address belongs to another network (a NAS still on its
//! factory 192.168.0.x, a camera on a link-local 169.254.x) shares the cable
//! but never gets a probe: the sweep only covers the target, and the machine
//! would route any packet for that address to the gateway. What does reach
//! it is multicast and the limited broadcast 255.255.255.255, which every
//! device on the segment receives, whatever its subnet; the discovery tools
//! of NAS, cameras and routers work this way. Sources, all unprivileged:
//!
//! * **mDNS** — a multicast query from port 5353 for common service types.
//!   Answers from port 5353 are multicast too (RFC 6762 §6), so they arrive
//!   from any address; their A records give name and address, and the
//!   services' TXT records and instance names model and MAC (Synology and
//!   QNAP NAS, printers, Chromecast, AirPlay, Linux machines running Avahi,
//!   ESPHome, Cisco small-business switches).
//! * **MikroTik MNDP** — the 4-byte request broadcast to UDP 5678, answered
//!   on the same port: MAC, identity, board, address.
//! * **Hikvision SADP** — an XML inquiry multicast to 239.255.255.250:37020,
//!   answered by multicast: MAC, address, model.
//! * **Dahua DHIP** — `DHDiscover.search` multicast to
//!   239.255.255.251:37810, answered by multicast (Dahua and its OEMs:
//!   Amcrest, Lorex, …): MAC, address, model.
//! * **Ubiquiti discovery** — the v1 request broadcast to UDP 10001: MAC,
//!   address, name, model.
//! * **ONVIF WS-Discovery** — a SOAP probe multicast to
//!   239.255.255.250:3702, which nearly every IP camera and recorder answers
//!   (Axis, Hanwha, Uniview, Reolink, …): address, model, name.
//!
//! Ubiquiti and ONVIF answer by unicast, so those answers only arrive from
//! devices that can route back to this machine: they mostly add model and
//! MAC to devices of the scanned network.
//!
//! Each interface gets its own sockets, bound to it, so the broadcasts leave
//! on every link (not only the one of the default route). Hosts answer with
//! their own data; MACs come from the payloads, as UDP does not show the
//! sender's link-layer address.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::names;
use crate::types::DeviceType;

const MDNS_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const MDNS_PORT: u16 = 5353;
const MNDP_PORT: u16 = 5678;
const SADP_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const SADP_PORT: u16 = 37020;
const UBNT_PORT: u16 = 10001;
const DHIP_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 251);
const DHIP_PORT: u16 = 37810;
const WSD_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const WSD_PORT: u16 = 3702;

const DNS_TYPE_A: u16 = 1;
const DNS_TYPE_PTR: u16 = 12;
const DNS_TYPE_TXT: u16 = 16;
const DNS_TYPE_SRV: u16 = 33;

/// Service types asked over mDNS: what computers, printers, NAS, speakers,
/// TVs, cameras and smart-home devices advertise.
const SERVICE_TYPES: &[&str] = &[
    "_services._dns-sd._udp",
    "_device-info._tcp",
    "_workstation._tcp",
    "_http._tcp",
    "_ssh._tcp",
    "_smb._tcp",
    "_afpovertcp._tcp",
    "_ipp._tcp",
    "_printer._tcp",
    "_pdl-datastream._tcp",
    "_airplay._tcp",
    "_raop._tcp",
    "_googlecast._tcp",
    "_hap._tcp",
    "_companion-link._tcp",
    "_rfb._tcp",
    "_sonos._tcp",
    "_spotify-connect._tcp",
    "_axis-video._tcp",
    "_rtsp._tcp",
    "_ipps._tcp",
    "_qdiscover._tcp",
    "_csco-sb._tcp",
    "_esphomelib._tcp",
    "_home-assistant._tcp",
];

/// TXT keys holding a device's model, by preference.
const MODEL_KEYS: &[&str] = &["model", "displayModel", "md", "ty", "usb_MDL", "am", "product", "board"];
/// TXT keys holding a device's MAC ("deviceid" is AirPlay's).
const MAC_KEYS: &[&str] = &["mac_address", "macaddress", "mac", "deviceid"];

/// A network interface of this machine to ask on.
#[derive(Debug, Clone)]
pub struct Link {
    pub name: String,
    pub ipv4: Ipv4Addr,
}

/// A device that answered, with what it said about itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub ip: Ipv4Addr,
    /// "aa:bb:cc:dd:ee:ff".
    pub mac: Option<String>,
    pub name: Option<String>,
    pub model: Option<String>,
    /// What the protocol says the device is (a MikroTik is a router, …).
    pub kind: Option<DeviceType>,
}

impl Found {
    fn new(ip: Ipv4Addr) -> Self {
        Self { ip, mac: None, name: None, model: None, kind: None }
    }

    /// Fill what is missing from `other` (same device).
    fn absorb(&mut self, other: Found) {
        self.mac = self.mac.take().or(other.mac);
        self.name = self.name.take().or(other.name);
        self.model = self.model.take().or(other.model);
        self.kind = self.kind.take().or(other.kind);
    }
}

/// Ask on every link in `links` for `wait`; one entry per device address,
/// the machine's own addresses excluded.
pub async fn discover(links: &[Link], wait: Duration) -> Vec<Found> {
    let mut tasks = JoinSet::new();
    for link in links {
        let l = link.clone();
        tasks.spawn(async move { mdns(&l, wait).await });
        let l = link.clone();
        tasks.spawn(async move { mndp(&l, wait).await });
        let l = link.clone();
        tasks.spawn(async move { sadp(&l, wait).await });
        let l = link.clone();
        tasks.spawn(async move { ubnt(&l, wait).await });
        let l = link.clone();
        tasks.spawn(async move { dhip(&l, wait).await });
        let l = link.clone();
        tasks.spawn(async move { onvif(&l, wait).await });
    }
    let mut by_ip: HashMap<Ipv4Addr, Found> = HashMap::new();
    while let Some(done) = tasks.join_next().await {
        for f in done.unwrap_or_default() {
            if !usable(f.ip) || links.iter().any(|l| l.ipv4 == f.ip) {
                continue;
            }
            match by_ip.get_mut(&f.ip) {
                Some(known) => known.absorb(f),
                None => {
                    by_ip.insert(f.ip, f);
                }
            }
        }
    }
    let mut found: Vec<Found> = by_ip.into_values().collect();
    found.sort_by_key(|f| u32::from(f.ip));
    found
}

/// A unicast host address (not 0/8, loopback, multicast or broadcast).
fn usable(ip: Ipv4Addr) -> bool {
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.octets()[0] == 0)
}

// ---------------------------------------------------------------------------
// Sockets
// ---------------------------------------------------------------------------

/// A UDP socket on `link` bound to `port` (shared with other listeners),
/// allowed to broadcast and, with `group`, a member of that multicast group.
fn link_socket(link: &Link, port: u16, group: Option<Ipv4Addr>) -> Option<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).ok()?;
    s.set_reuse_address(true).ok()?;
    setsockopt_int(&s, libc::SOL_SOCKET, libc::SO_REUSEPORT, 1);
    bind_to_interface(&s, &link.name);
    s.set_broadcast(true).ok()?;
    s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port).into()).ok()?;
    if let Some(group) = group {
        s.join_multicast_v4(&group, &link.ipv4).ok()?;
        s.set_multicast_if_v4(&link.ipv4).ok()?;
        s.set_multicast_loop_v4(false).ok()?;
        let _ = s.set_multicast_ttl_v4(255);
    }
    s.set_nonblocking(true).ok()?;
    UdpSocket::from_std(s.into()).ok()
}

fn setsockopt_int(s: &Socket, level: libc::c_int, name: libc::c_int, value: libc::c_int) -> bool {
    use std::os::fd::AsRawFd;
    // SAFETY: a valid fd and a c_int option value of the size passed.
    unsafe {
        libc::setsockopt(
            s.as_raw_fd(),
            level,
            name,
            (&value as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        ) == 0
    }
}

/// Send and receive only through interface `name`, so a broadcast to
/// 255.255.255.255 leaves on that link. Best effort: without it the system
/// picks the interface of the default route.
fn bind_to_interface(s: &Socket, name: &str) {
    let Ok(cname) = std::ffi::CString::new(name) else { return };
    #[cfg(target_os = "macos")]
    {
        // SAFETY: a NUL-terminated name.
        let index = unsafe { libc::if_nametoindex(cname.as_ptr()) };
        if index != 0 {
            setsockopt_int(s, libc::IPPROTO_IP, libc::IP_BOUND_IF, index as libc::c_int);
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        use std::os::fd::AsRawFd;
        let bytes = cname.as_bytes_with_nul();
        // SAFETY: a valid fd and the interface name with its length.
        unsafe {
            libc::setsockopt(
                s.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_BINDTODEVICE,
                bytes.as_ptr().cast(),
                bytes.len() as libc::socklen_t,
            );
        }
    }
}

/// Send `msg` to `to`, collect answers for half of `wait`, send again (a
/// sleeping device may miss the first) and collect for the other half.
async fn ask(
    socket: &UdpSocket,
    msg: &[u8],
    to: SocketAddrV4,
    wait: Duration,
    mut parse: impl FnMut(Ipv4Addr, &[u8]) -> Vec<Found>,
) -> Vec<Found> {
    let mut found = Vec::new();
    let mut buf = vec![0u8; 9000];
    for _ in 0..2 {
        names::send_udp(socket, msg, to).await;
        let deadline = Instant::now() + wait / 2;
        loop {
            match tokio::time::timeout_at(deadline, socket.recv_from(&mut buf)).await {
                Ok(Ok((n, SocketAddr::V4(from)))) => found.extend(parse(*from.ip(), &buf[..n])),
                Ok(Ok(_)) => continue,
                Ok(Err(_)) | Err(_) => break,
            }
        }
    }
    found
}

// ---------------------------------------------------------------------------
// mDNS
// ---------------------------------------------------------------------------

async fn mdns(link: &Link, wait: Duration) -> Vec<Found> {
    let Some(socket) = link_socket(link, MDNS_PORT, Some(MDNS_GROUP)) else {
        return Vec::new();
    };
    let to = SocketAddrV4::new(MDNS_GROUP, MDNS_PORT);
    ask(&socket, &mdns_query(), to, wait, |_, msg| mdns_hosts(msg)).await
}

/// One query with a PTR question per service type (multicast answers).
fn mdns_query() -> Vec<u8> {
    let mut q = Vec::with_capacity(512);
    q.extend([0, 0, 0, 0]); // id 0, flags 0 (standard query)
    q.extend((SERVICE_TYPES.len() as u16).to_be_bytes());
    q.extend([0, 0, 0, 0, 0, 0]);
    for service in SERVICE_TYPES {
        for label in service.split('.').chain(["local"]) {
            q.push(label.len() as u8);
            q.extend(label.as_bytes());
        }
        q.push(0);
        q.extend(DNS_TYPE_PTR.to_be_bytes());
        q.extend(1u16.to_be_bytes()); // class IN, multicast answer
    }
    q
}

/// What an mDNS response says, in any section: name and address from the
/// A records; model and MAC from the TXT records and instance names of the
/// services whose SRV record points at one of those addresses.
fn mdns_hosts(msg: &[u8]) -> Vec<Found> {
    let mut found = Vec::new();
    if msg.len() < 12 || msg[2] & 0x80 == 0 {
        return found; // not a response
    }
    // Owner names, lowercased: host → address, instance → host, instance → TXT.
    let mut addresses: HashMap<String, Ipv4Addr> = HashMap::new();
    let mut targets: Vec<(String, String)> = Vec::new();
    let mut txts: HashMap<String, Vec<String>> = HashMap::new();
    let count = |i: usize| u16::from_be_bytes([msg[i], msg[i + 1]]) as usize;
    let (qd, records) = (count(4), count(6) + count(8) + count(10));
    let mut off = 12;
    for _ in 0..qd {
        let Some(end) = names::skip_name(msg, off) else { return found };
        off = end + 4;
    }
    for _ in 0..records {
        let Some(name_end) = names::skip_name(msg, off) else { break };
        let Some(rr) = msg.get(name_end..name_end + 10) else { break };
        let rtype = u16::from_be_bytes([rr[0], rr[1]]);
        let rdlen = u16::from_be_bytes([rr[8], rr[9]]) as usize;
        let rdata = name_end + 10;
        let owner = names::read_name(msg, off);
        match (rtype, owner) {
            (DNS_TYPE_A, Some(name)) if rdlen == 4 => {
                if let Some(a) = msg.get(rdata..rdata + 4) {
                    let ip = Ipv4Addr::new(a[0], a[1], a[2], a[3]);
                    let mut f = Found::new(ip);
                    f.name = meaningful_name(&name, ip);
                    found.push(f);
                    addresses.insert(name.to_ascii_lowercase(), ip);
                }
            }
            // SRV: priority, weight, port, then the target host.
            (DNS_TYPE_SRV, Some(instance)) if rdlen > 6 => {
                if let Some(host) = names::read_name(msg, rdata + 6) {
                    targets.push((instance, host.to_ascii_lowercase()));
                }
            }
            (DNS_TYPE_TXT, Some(instance)) => {
                if let Some(data) = msg.get(rdata..rdata + rdlen) {
                    txts.insert(instance.to_ascii_lowercase(), txt_strings(data));
                }
            }
            _ => {}
        }
        off = rdata + rdlen;
    }
    for (instance, host) in targets {
        let Some(&ip) = addresses.get(&host) else { continue };
        let txt = txts.get(&instance.to_ascii_lowercase()).map(Vec::as_slice).unwrap_or_default();
        let mut f = Found::new(ip);
        f.model = MODEL_KEYS.iter().filter_map(|k| txt_value(txt, k)).find(|v| plausible_model(v));
        f.mac = MAC_KEYS
            .iter()
            .filter_map(|k| txt_value(txt, k))
            .find_map(|v| parse_mac(v.split(['|', ',']).next().unwrap_or_default()))
            .or_else(|| bracketed_mac(&instance));
        if f.model.is_some() || f.mac.is_some() {
            found.push(f);
        }
    }
    found
}

/// The length-prefixed strings of a TXT record.
fn txt_strings(mut data: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    while let Some((&len, rest)) = data.split_first() {
        let Some(s) = rest.get(..len as usize) else { break };
        out.push(String::from_utf8_lossy(s).into_owned());
        data = &rest[len as usize..];
    }
    out
}

/// The value of `key=…` in TXT strings (keys are case-insensitive).
fn txt_value(txt: &[String], key: &str) -> Option<String> {
    txt.iter().find_map(|s| {
        let (k, v) = s.split_once('=')?;
        k.eq_ignore_ascii_case(key).then(|| v.trim().to_string()).filter(|v| !v.is_empty())
    })
}

/// Not a model: AirPlay's `md` lists metadata types ("0,1,2"), and Samba
/// announces every server as an "Xserve".
fn plausible_model(value: &str) -> bool {
    value.chars().any(|c| c.is_ascii_alphabetic()) && !value.eq_ignore_ascii_case("Xserve")
}

/// The MAC Avahi puts in workstation instance names: "nas [00:11:32:aa:bb:cc]".
fn bracketed_mac(instance: &str) -> Option<String> {
    let start = instance.find('[')? + 1;
    let end = start + instance[start..].find(']')?;
    parse_mac(&instance[start..end])
}

/// `name` without the trailing dot, unless it says nothing: the address
/// spelled out ("192-168-1-6.local"), "none", or a bare hex identifier
/// ("022A8AB66DA30000.local", as Matter devices use).
fn meaningful_name(name: &str, ip: Ipv4Addr) -> Option<String> {
    let name = name.trim_end_matches('.');
    let label = name.split('.').next().unwrap_or_default();
    let spelled = ip.to_string().replace('.', "-");
    let hex_id = label.len() >= 12 && label.chars().all(|c| c.is_ascii_hexdigit());
    let empty = label.is_empty() || ["none", "localhost"].contains(&label.to_ascii_lowercase().as_str());
    (!empty && !hex_id && label != spelled).then(|| name.to_string())
}

// ---------------------------------------------------------------------------
// MikroTik MNDP
// ---------------------------------------------------------------------------

async fn mndp(link: &Link, wait: Duration) -> Vec<Found> {
    let Some(socket) = link_socket(link, MNDP_PORT, None) else {
        return Vec::new();
    };
    let to = SocketAddrV4::new(Ipv4Addr::BROADCAST, MNDP_PORT);
    ask(&socket, &[0, 0, 0, 0], to, wait, |from, msg| {
        parse_mndp(from, msg).into_iter().collect()
    })
    .await
}

/// An MNDP announcement: a 4-byte header, then TLVs (type and length as
/// big-endian u16). 1 MAC, 5 identity, 8 platform, 12 board, 17 IPv4.
fn parse_mndp(from: Ipv4Addr, msg: &[u8]) -> Option<Found> {
    if msg.len() <= 4 {
        return None; // a request (ours or another tool's)
    }
    let (mut mac, mut identity, mut platform, mut board, mut ip) = (None, None, None, None, None);
    let mut off = 4;
    while let Some(head) = msg.get(off..off + 4) {
        let t = u16::from_be_bytes([head[0], head[1]]);
        let len = u16::from_be_bytes([head[2], head[3]]) as usize;
        let value = msg.get(off + 4..off + 4 + len)?;
        match t {
            1 if len == 6 => mac = Some(format_mac(value)),
            5 => identity = text(value),
            8 => platform = text(value),
            12 => board = text(value),
            17 if len == 4 => ip = Some(Ipv4Addr::new(value[0], value[1], value[2], value[3])),
            _ => {}
        }
        off += 4 + len;
    }
    mac.as_ref()?;
    let mut f = Found::new(ip.unwrap_or(from));
    f.mac = mac;
    f.name = identity;
    f.model = match (platform, board) {
        (Some(p), Some(b)) => Some(format!("{p} {b}")),
        (p, b) => b.or(p),
    };
    f.kind = Some(DeviceType::Router);
    Some(f)
}

// ---------------------------------------------------------------------------
// Hikvision SADP
// ---------------------------------------------------------------------------

async fn sadp(link: &Link, wait: Duration) -> Vec<Found> {
    let Some(socket) = link_socket(link, SADP_PORT, Some(SADP_GROUP)) else {
        return Vec::new();
    };
    let probe = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><Probe><Uuid>{}</Uuid><Types>inquiry</Types></Probe>",
        probe_uuid()
    );
    let to = SocketAddrV4::new(SADP_GROUP, SADP_PORT);
    ask(&socket, probe.as_bytes(), to, wait, |_, msg| {
        parse_sadp(msg).into_iter().collect()
    })
    .await
}

/// A random-looking UUID for the probe (devices echo it, nothing checks it).
fn probe_uuid() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
        ^ (std::process::id() as u128) << 64;
    let h = format!("{n:032X}");
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// A SADP `ProbeMatch`: address, MAC ("44-19-b6-…") and model.
fn parse_sadp(msg: &[u8]) -> Option<Found> {
    let xml = std::str::from_utf8(msg).ok()?;
    if !xml.contains("<ProbeMatch") {
        return None; // a probe
    }
    let ip: Ipv4Addr = xml_tag(xml, "IPv4Address")?.parse().ok()?;
    let mut f = Found::new(ip);
    f.mac = xml_tag(xml, "MAC").and_then(|m| parse_mac(&m));
    f.model = xml_tag(xml, "DeviceDescription");
    // Hikvision models: DS-2… cameras, DS-7…/8…/9… recorders.
    f.kind = Some(match f.model.as_deref() {
        Some(m) if ["DS-7", "DS-8", "DS-9"].iter().any(|p| m.starts_with(p)) => DeviceType::Nvr,
        _ => DeviceType::Camera,
    });
    Some(f)
}

/// The text of the first element named `tag`, with or without a namespace
/// prefix (`<XAddrs>`, `<d:XAddrs …>`), trimmed; `None` if empty.
fn xml_tag(xml: &str, tag: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = xml[from..].find(tag) {
        let at = from + i;
        from = at + tag.len();
        let lt = xml[..at].rfind('<')?;
        let prefix = &xml[lt + 1..at];
        let opening = prefix.is_empty()
            || (prefix.ends_with(':') && prefix[..prefix.len() - 1].chars().all(|c| c.is_ascii_alphanumeric()));
        if !opening || !xml[from..].starts_with(['>', ' ']) {
            continue;
        }
        let start = from + xml[from..].find('>')? + 1;
        let end = start + xml[start..].find("</")?;
        let value = xml[start..end].trim();
        return (!value.is_empty()).then(|| value.to_string());
    }
    None
}

// ---------------------------------------------------------------------------
// Ubiquiti discovery
// ---------------------------------------------------------------------------

async fn ubnt(link: &Link, wait: Duration) -> Vec<Found> {
    let Some(socket) = link_socket(link, 0, None) else {
        return Vec::new();
    };
    let to = SocketAddrV4::new(Ipv4Addr::BROADCAST, UBNT_PORT);
    ask(&socket, &[1, 0, 0, 0], to, wait, |from, msg| {
        parse_ubnt(from, msg).into_iter().collect()
    })
    .await
}

/// A v1 discovery answer: version 1, command 0, length, then TLVs (type u8,
/// length big-endian u16). 1 MAC, 2 MAC + IPv4, 11 hostname, 12 short model,
/// 20 full model.
fn parse_ubnt(from: Ipv4Addr, msg: &[u8]) -> Option<Found> {
    if msg.len() <= 4 || msg[0] != 1 || msg[1] != 0 {
        return None;
    }
    let (mut mac, mut ip, mut name, mut short, mut full) = (None, None, None, None, None);
    let mut off = 4;
    while let Some(head) = msg.get(off..off + 3) {
        let t = head[0];
        let len = u16::from_be_bytes([head[1], head[2]]) as usize;
        let value = msg.get(off + 3..off + 3 + len)?;
        match t {
            1 if len == 6 => mac = mac.or(Some(format_mac(value))),
            2 if len == 10 => {
                mac = mac.or(Some(format_mac(&value[..6])));
                ip = ip.or(Some(Ipv4Addr::new(value[6], value[7], value[8], value[9])));
            }
            11 => name = text(value),
            12 => short = text(value),
            20 => full = text(value),
            _ => {}
        }
        off += 3 + len;
    }
    mac.as_ref()?;
    let mut f = Found::new(ip.unwrap_or(from));
    f.mac = mac;
    f.name = name;
    f.model = full.or(short);
    Some(f)
}

// ---------------------------------------------------------------------------
// Dahua DHIP
// ---------------------------------------------------------------------------

async fn dhip(link: &Link, wait: Duration) -> Vec<Found> {
    let Some(socket) = link_socket(link, DHIP_PORT, Some(DHIP_GROUP)) else {
        return Vec::new();
    };
    let to = SocketAddrV4::new(DHIP_GROUP, DHIP_PORT);
    ask(&socket, &dhip_search(), to, wait, |_, msg| parse_dhip(msg).into_iter().collect()).await
}

/// A DHIP request: the 32-byte header ("DHIP", body length twice, little
/// endian), then the JSON body.
fn dhip_search() -> Vec<u8> {
    let body = br#"{"method":"DHDiscover.search","params":{"mac":"","uni":1}}"#;
    let len = (body.len() as u32).to_le_bytes();
    let mut m = vec![0x20, 0, 0, 0];
    m.extend(b"DHIP");
    m.extend([0; 8]); // session and request id
    m.extend(len);
    m.extend([0; 4]);
    m.extend(len);
    m.extend([0; 4]);
    m.extend(body);
    m
}

/// A `DHDiscover` answer: the JSON after the header, with the device's
/// address, MAC and model somewhere in `params.deviceInfo`.
fn parse_dhip(msg: &[u8]) -> Option<Found> {
    let json = &msg[msg.iter().position(|&b| b == b'{')?..];
    let value: serde_json::Value = serde_json::Deserializer::from_slice(json)
        .into_iter()
        .next()?
        .ok()?;
    let info = json_find(&value, "deviceInfo")?;
    let ip: Ipv4Addr = json_find(info, "IPAddress")?.as_str()?.parse().ok()?;
    let mut f = Found::new(ip);
    f.mac = json_find(info, "Mac").and_then(|m| parse_mac(m.as_str()?));
    f.model = json_find(info, "DeviceType").and_then(|m| text(m.as_str()?.as_bytes()));
    f.name = json_find(info, "MachineName").and_then(|m| text(m.as_str()?.as_bytes()));
    // Dahua models: IPC… and SD… cameras; NVR/XVR/DVR/HCVR recorders.
    f.kind = match f.model.as_deref().map(str::to_ascii_uppercase) {
        Some(m) if ["NVR", "XVR", "DVR", "HCVR"].iter().any(|p| m.contains(p)) => Some(DeviceType::Nvr),
        Some(m) if m.contains("IPC") || m.starts_with("SD") || m.contains("-SD") => Some(DeviceType::Camera),
        _ => None,
    };
    Some(f)
}

/// The first value under `key` (case-insensitive) anywhere in `v`.
fn json_find<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    match v {
        serde_json::Value::Object(map) => map
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
            .or_else(|| map.values().find_map(|v| json_find(v, key))),
        serde_json::Value::Array(items) => items.iter().find_map(|v| json_find(v, key)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// ONVIF WS-Discovery
// ---------------------------------------------------------------------------

async fn onvif(link: &Link, wait: Duration) -> Vec<Found> {
    let Some(socket) = link_socket(link, 0, Some(WSD_GROUP)) else {
        return Vec::new();
    };
    let probe = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <e:Envelope xmlns:e=\"http://www.w3.org/2003/05/soap-envelope\" \
         xmlns:w=\"http://schemas.xmlsoap.org/ws/2004/08/addressing\" \
         xmlns:d=\"http://schemas.xmlsoap.org/ws/2005/04/discovery\" \
         xmlns:dn=\"http://www.onvif.org/ver10/network/wsdl\">\
         <e:Header><w:MessageID>uuid:{}</w:MessageID>\
         <w:To e:mustUnderstand=\"true\">urn:schemas-xmlsoap-org:ws:2005:04:discovery</w:To>\
         <w:Action e:mustUnderstand=\"true\">http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</w:Action>\
         </e:Header><e:Body><d:Probe><d:Types>dn:NetworkVideoTransmitter</d:Types></d:Probe></e:Body></e:Envelope>",
        probe_uuid().to_ascii_lowercase()
    );
    let to = SocketAddrV4::new(WSD_GROUP, WSD_PORT);
    ask(&socket, probe.as_bytes(), to, wait, |from, msg| {
        parse_onvif(from, msg).into_iter().collect()
    })
    .await
}

/// A WS-Discovery `ProbeMatch`: the address from `XAddrs`, model and name
/// from the ONVIF scopes (`onvif://www.onvif.org/hardware/…`, `…/name/…`).
fn parse_onvif(from: Ipv4Addr, msg: &[u8]) -> Option<Found> {
    let xml = std::str::from_utf8(msg).ok()?;
    if !xml.contains("ProbeMatch") {
        return None; // a probe
    }
    let ip = xml_tag(xml, "XAddrs")
        .and_then(|x| {
            x.split_whitespace().find_map(|url| {
                let host = url.split("://").nth(1)?.split(['/', ':']).next()?;
                host.parse::<Ipv4Addr>().ok()
            })
        })
        .unwrap_or(from);
    let scopes = xml_tag(xml, "Scopes").unwrap_or_default();
    let scope = |kind: &str| {
        scopes.split_whitespace().find_map(|s| {
            let value = s.strip_prefix(&format!("onvif://www.onvif.org/{kind}/"))?;
            text(percent_decode(value).as_bytes())
        })
    };
    let mut f = Found::new(ip);
    f.model = scope("hardware");
    // The name scope often just repeats the model.
    f.name = scope("name").filter(|n| Some(n) != f.model.as_ref());
    f.mac = scope("MAC").and_then(|m| parse_mac(&m));
    f.kind = Some(DeviceType::Camera);
    Some(f)
}

/// Decode `%XX` escapes (ONVIF scopes are URIs).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------

fn format_mac(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(":")
}

/// "44-19-B6-01-02-03" or "44:19:b6:01:02:03" → "44:19:b6:01:02:03";
/// `None` for anything but a device's own (unicast, non-zero) MAC.
fn parse_mac(text: &str) -> Option<String> {
    let parts: Vec<u8> = text
        .split(['-', ':'])
        .map(|p| u8::from_str_radix(p, 16))
        .collect::<Result<_, _>>()
        .ok()?;
    let real = parts.len() == 6 && parts[..3] != [0, 0, 0] && parts[0] & 0x01 == 0;
    real.then(|| format_mac(&parts))
}

/// A printable string value, trimmed of NULs and spaces; `None` if empty.
fn text(value: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(value);
    let s = s.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    (!s.is_empty()).then(|| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mdns_query_asks_every_service_type() {
        let q = mdns_query();
        assert_eq!(u16::from_be_bytes([q[4], q[5]]) as usize, SERVICE_TYPES.len());
        assert!(q.ends_with(&[5, b'l', b'o', b'c', b'a', b'l', 0, 0, 12, 0, 1]));
    }

    /// A response with a PTR answer and the A record in the additional section.
    #[test]
    fn mdns_response_yields_its_a_records() {
        let mut m = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 1];
        // answer: _http._tcp.local PTR nas._http._tcp.local
        let ptr_name = m.len();
        for l in ["_http", "_tcp", "local"] {
            m.push(l.len() as u8);
            m.extend(l.as_bytes());
        }
        m.push(0);
        m.extend([0, 12, 0, 1, 0, 0, 0, 120, 0, 6]);
        m.extend([3, b'n', b'a', b's', 0xc0, ptr_name as u8]);
        // additional: nas.local A 10.0.0.5
        m.extend([3, b'n', b'a', b's', 0xc0, (ptr_name + 11) as u8]);
        m.extend([0, 1, 0x80, 1, 0, 0, 0, 120, 0, 4, 10, 0, 0, 5]);
        let found = mdns_hosts(&m);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].ip, Ipv4Addr::new(10, 0, 0, 5));
        assert_eq!(found[0].name.as_deref(), Some("nas.local"));
    }

    #[test]
    fn meaningless_mdns_names_are_dropped() {
        let ip = Ipv4Addr::new(192, 168, 1, 6);
        assert_eq!(meaningful_name("Saeko.local.", ip).as_deref(), Some("Saeko.local"));
        assert_eq!(meaningful_name("192-168-1-6.local", ip), None);
        assert_eq!(meaningful_name("none.local", ip), None);
        assert_eq!(meaningful_name("022A8AB66DA30000.local", ip), None);
        assert_eq!(meaningful_name("cafe.local", ip).as_deref(), Some("cafe.local"));
    }

    #[test]
    fn mdns_ignores_queries() {
        assert!(mdns_hosts(&mdns_query()).is_empty());
    }

    fn tlv16(t: u16, v: &[u8]) -> Vec<u8> {
        let mut out = t.to_be_bytes().to_vec();
        out.extend((v.len() as u16).to_be_bytes());
        out.extend(v);
        out
    }

    #[test]
    fn mndp_announcement() {
        let mut m = vec![0, 0, 0, 1];
        m.extend(tlv16(1, &[0x4c, 0x5e, 0x0c, 1, 2, 3]));
        m.extend(tlv16(5, b"core-router"));
        m.extend(tlv16(8, b"MikroTik"));
        m.extend(tlv16(12, b"RB5009UG+S+"));
        m.extend(tlv16(17, &[192, 168, 88, 1]));
        let f = parse_mndp(Ipv4Addr::new(10, 1, 1, 1), &m).unwrap();
        assert_eq!(f.ip, Ipv4Addr::new(192, 168, 88, 1));
        assert_eq!(f.mac.as_deref(), Some("4c:5e:0c:01:02:03"));
        assert_eq!(f.name.as_deref(), Some("core-router"));
        assert_eq!(f.model.as_deref(), Some("MikroTik RB5009UG+S+"));
        assert_eq!(f.kind, Some(DeviceType::Router));
        assert!(parse_mndp(Ipv4Addr::new(10, 1, 1, 1), &[0, 0, 0, 0]).is_none());
    }

    #[test]
    fn sadp_probe_match() {
        let xml = "<?xml version=\"1.0\"?><ProbeMatch><Uuid>X</Uuid><MAC>44-19-b6-0a-0b-0c</MAC>\
                   <IPv4Address>192.0.0.64</IPv4Address><DeviceDescription>DS-2CD2143G0-I</DeviceDescription></ProbeMatch>";
        let f = parse_sadp(xml.as_bytes()).unwrap();
        assert_eq!(f.ip, Ipv4Addr::new(192, 0, 0, 64));
        assert_eq!(f.mac.as_deref(), Some("44:19:b6:0a:0b:0c"));
        assert_eq!(f.model.as_deref(), Some("DS-2CD2143G0-I"));
        assert_eq!(f.kind, Some(DeviceType::Camera));
        let nvr = xml.replace("DS-2CD2143G0-I", "DS-7608NI-K2");
        assert_eq!(parse_sadp(nvr.as_bytes()).unwrap().kind, Some(DeviceType::Nvr));
        assert!(parse_sadp(b"<Probe><Types>inquiry</Types></Probe>").is_none());
    }

    #[test]
    fn ubnt_answer() {
        let tlv = |t: u8, v: &[u8]| {
            let mut out = vec![t];
            out.extend((v.len() as u16).to_be_bytes());
            out.extend(v);
            out
        };
        let mut body = tlv(2, &[0x24, 0x5a, 0x4c, 1, 2, 3, 192, 168, 1, 20]);
        body.extend(tlv(11, b"UAP-AC-Lite"));
        body.extend(tlv(12, b"U7LT"));
        let mut m = vec![1, 0];
        m.extend((body.len() as u16).to_be_bytes());
        m.extend(body);
        let f = parse_ubnt(Ipv4Addr::new(10, 0, 0, 9), &m).unwrap();
        assert_eq!(f.ip, Ipv4Addr::new(192, 168, 1, 20));
        assert_eq!(f.mac.as_deref(), Some("24:5a:4c:01:02:03"));
        assert_eq!(f.name.as_deref(), Some("UAP-AC-Lite"));
        assert_eq!(f.model.as_deref(), Some("U7LT"));
        assert!(parse_ubnt(Ipv4Addr::new(10, 0, 0, 9), &[1, 0, 0, 0]).is_none());
    }

    /// A service answer: PTR, then SRV, TXT and A in the additional section.
    #[test]
    fn mdns_txt_gives_model_and_mac() {
        fn name(m: &mut Vec<u8>, labels: &[&str]) {
            for l in labels {
                m.push(l.len() as u8);
                m.extend(l.as_bytes());
            }
            m.push(0);
        }
        let mut m = vec![0, 0, 0x84, 0, 0, 0, 0, 0, 0, 0, 0, 3];
        let instance = ["DiskStation", "_http", "_tcp", "local"];
        // SRV → ds.local
        name(&mut m, &instance);
        let mut srv = vec![0, 0, 0, 0, 0x13, 0x88];
        name(&mut srv, &["ds", "local"]);
        m.extend([0, 33, 0x80, 1, 0, 0, 0, 120, 0, srv.len() as u8]);
        m.extend(&srv);
        // TXT
        name(&mut m, &instance);
        let mut txt = Vec::new();
        for s in ["vendor=Synology", "model=DS918+", "mac_address=00:11:32:aa:bb:cc|00:11:32:aa:bb:cd"] {
            txt.push(s.len() as u8);
            txt.extend(s.as_bytes());
        }
        m.extend([0, 16, 0x80, 1, 0, 0, 0, 120, 0, txt.len() as u8]);
        m.extend(&txt);
        // A
        name(&mut m, &["ds", "local"]);
        m.extend([0, 1, 0x80, 1, 0, 0, 0, 120, 0, 4, 192, 168, 0, 10]);
        let found = mdns_hosts(&m);
        let rich = found.iter().find(|f| f.model.is_some()).unwrap();
        assert_eq!(rich.ip, Ipv4Addr::new(192, 168, 0, 10));
        assert_eq!(rich.model.as_deref(), Some("DS918+"));
        assert_eq!(rich.mac.as_deref(), Some("00:11:32:aa:bb:cc"));
        assert!(found.iter().any(|f| f.name.as_deref() == Some("ds.local")));
    }

    #[test]
    fn junk_models_and_macs_are_dropped() {
        assert!(!plausible_model("0,1,2"));
        assert!(!plausible_model("Xserve"));
        assert!(plausible_model("AppleTV3,1"));
        assert_eq!(parse_mac("00:00:00:00:05:09"), None);
        assert_eq!(parse_mac("ff:ff:ff:ff:ff:ff"), None);
        assert_eq!(parse_mac("EC-0D-E4-D4-2A-90").as_deref(), Some("ec:0d:e4:d4:2a:90"));
    }

    #[test]
    fn avahi_instance_names_carry_the_mac() {
        assert_eq!(bracketed_mac("nas [00:11:32:AA:BB:CC]._workstation._tcp.local").as_deref(), Some("00:11:32:aa:bb:cc"));
        assert_eq!(bracketed_mac("printer._ipp._tcp.local"), None);
    }

    #[test]
    fn dhip_answer() {
        let body = br#"{"mac":"","method":"client.notifyDevInfo","params":{"deviceInfo":{"DeviceType":"IPC-HFW2431S-S-S2","IPv4Address":{"IPAddress":"192.168.1.108","SubnetMask":"255.255.255.0"},"Mac":"3c:ef:8c:01:02:03","MachineName":"cam-ingresso"}}}"#;
        let mut m = dhip_search()[..32].to_vec();
        m.extend(body);
        let f = parse_dhip(&m).unwrap();
        assert_eq!(f.ip, Ipv4Addr::new(192, 168, 1, 108));
        assert_eq!(f.mac.as_deref(), Some("3c:ef:8c:01:02:03"));
        assert_eq!(f.model.as_deref(), Some("IPC-HFW2431S-S-S2"));
        assert_eq!(f.name.as_deref(), Some("cam-ingresso"));
        assert_eq!(f.kind, Some(DeviceType::Camera));
        assert!(parse_dhip(&dhip_search()).is_none());
    }

    #[test]
    fn onvif_probe_match() {
        let xml = "<?xml version=\"1.0\"?><SOAP-ENV:Envelope><SOAP-ENV:Body><wsdd:ProbeMatches><wsdd:ProbeMatch>\
                   <wsdd:Types>dn:NetworkVideoTransmitter</wsdd:Types>\
                   <wsdd:Scopes>onvif://www.onvif.org/type/video_encoder onvif://www.onvif.org/hardware/M3046-V \
                   onvif://www.onvif.org/name/AXIS%20M3046-V</wsdd:Scopes>\
                   <wsdd:XAddrs>http://169.254.12.7/onvif/device_service http://[fe80::1]/onvif/device_service</wsdd:XAddrs>\
                   </wsdd:ProbeMatch></wsdd:ProbeMatches></SOAP-ENV:Body></SOAP-ENV:Envelope>";
        let f = parse_onvif(Ipv4Addr::new(10, 0, 0, 1), xml.as_bytes()).unwrap();
        assert_eq!(f.ip, Ipv4Addr::new(169, 254, 12, 7));
        assert_eq!(f.model.as_deref(), Some("M3046-V"));
        assert_eq!(f.name.as_deref(), Some("AXIS M3046-V"));
        assert_eq!(f.kind, Some(DeviceType::Camera));
        assert!(parse_onvif(Ipv4Addr::new(10, 0, 0, 1), b"<e:Envelope><d:Probe/></e:Envelope>").is_none());
    }

    #[test]
    fn found_absorbs_missing_fields() {
        let mut a = Found::new(Ipv4Addr::new(10, 0, 0, 1));
        a.name = Some("a".into());
        let mut b = Found::new(Ipv4Addr::new(10, 0, 0, 1));
        b.name = Some("b".into());
        b.mac = Some("00:11:22:33:44:55".into());
        a.absorb(b);
        assert_eq!(a.name.as_deref(), Some("a"));
        assert_eq!(a.mac.as_deref(), Some("00:11:22:33:44:55"));
    }
}

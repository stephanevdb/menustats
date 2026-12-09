//! Network details for the Network card: adapters with addresses and link speed, Wi‑Fi
//! details, public addresses and ping. Slow calls run on a worker thread.

use crate::pdh::pwstr_to_string;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Default)]
pub struct Adapter {
    /// "Wi-Fi", "Ethernet", "vEthernet (WSL)".
    pub name: String,
    /// The hardware's name, e.g. "Intel(R) Wi-Fi 6E AX211 160MHz".
    #[allow(dead_code)]
    pub description: String,
    pub kind: AdapterKind,
    pub link_speed: u64,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum AdapterKind {
    #[default]
    Wired,
    WiFi,
    Virtual,
    Vpn,
}

impl AdapterKind {
    pub fn title(self) -> &'static str {
        match self {
            AdapterKind::Wired => "Ethernet",
            AdapterKind::WiFi => "Wi‑Fi",
            AdapterKind::Virtual => "Virtual network",
            AdapterKind::Vpn => "VPN",
        }
    }
}

#[derive(Clone, Default)]
pub struct WiFi {
    pub ssid: Option<String>,
    /// 0..100 as Windows reports it.
    pub signal: Option<u32>,
    pub channel: Option<String>,
    pub band: Option<String>,
    pub standard: Option<String>,
    pub security: Option<String>,
    pub rx_mbps: Option<f64>,
}

#[derive(Clone, Default)]
pub struct NetInfo {
    pub adapters: Vec<Adapter>,
    pub wifi: Option<WiFi>,
    pub public_ipv4: Option<String>,
    pub public_ipv6: Option<String>,
    pub ping_ms: Option<f64>,
}

pub fn adapters() -> Vec<Adapter> {
    let mut out = Vec::new();
    unsafe {
        let mut size = 32 * 1024u32;
        let mut buffer: Vec<u64> = vec![0; size as usize / 8];
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut status = GetAdaptersAddresses(AF_UNSPEC as u32, flags, std::ptr::null(), buffer.as_mut_ptr() as *mut _, &mut size);
        if status == 111 {
            // ERROR_BUFFER_OVERFLOW
            buffer = vec![0; size as usize / 8 + 1];
            status = GetAdaptersAddresses(AF_UNSPEC as u32, flags, std::ptr::null(), buffer.as_mut_ptr() as *mut _, &mut size);
        }
        if status != 0 {
            return out;
        }
        let mut p = buffer.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !p.is_null() {
            let a = &*p;
            p = a.Next;
            // IF_OPER_STATUS 1 = up; 24 = loopback.
            if a.OperStatus != 1 || a.IfType == 24 {
                continue;
            }
            let name = pwstr_to_string(a.FriendlyName);
            let description = pwstr_to_string(a.Description);
            let lower = format!("{name} {description}").to_lowercase();
            let kind = if a.IfType == 71 {
                AdapterKind::WiFi
            } else if a.IfType == 53 || lower.contains("vpn") || lower.contains("wireguard") || lower.contains("tap-") || lower.contains("tailscale") {
                AdapterKind::Vpn
            } else if lower.contains("vethernet") || lower.contains("virtual") || lower.contains("hyper-v") || lower.contains("vmware") || lower.contains("virtualbox") || lower.contains("loopback") {
                AdapterKind::Virtual
            } else {
                AdapterKind::Wired
            };
            let mut adapter = Adapter { name, description, kind, link_speed: a.TransmitLinkSpeed.min(a.ReceiveLinkSpeed), ..Default::default() };
            if adapter.link_speed == u64::MAX {
                adapter.link_speed = 0;
            }
            let mut u = a.FirstUnicastAddress;
            while !u.is_null() {
                let sockaddr = (*u).Address.lpSockaddr;
                if !sockaddr.is_null() {
                    match (*sockaddr).sa_family {
                        AF_INET => {
                            let v4 = &*(sockaddr as *const SOCKADDR_IN);
                            let ip = Ipv4Addr::from(u32::from_be(v4.sin_addr.S_un.S_addr));
                            if !ip.is_link_local() {
                                adapter.ipv4.push(ip.to_string());
                            }
                        }
                        AF_INET6 => {
                            let v6 = &*(sockaddr as *const SOCKADDR_IN6);
                            let ip = Ipv6Addr::from(v6.sin6_addr.u.Byte);
                            // Skip fe80:: link-local addresses, like the Mac app.
                            if ip.segments()[0] & 0xffc0 != 0xfe80 {
                                adapter.ipv6.push(ip.to_string());
                            }
                        }
                        _ => {}
                    }
                }
                u = (*u).Next;
            }
            if !adapter.ipv4.is_empty() || !adapter.ipv6.is_empty() {
                out.push(adapter);
            }
        }
    }
    // Wi‑Fi and Ethernet first, virtual adapters last.
    out.sort_by_key(|a| match a.kind {
        AdapterKind::WiFi => 0,
        AdapterKind::Wired => 1,
        AdapterKind::Vpn => 2,
        AdapterKind::Virtual => 3,
    });
    out
}

fn run(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).creation_flags(CREATE_NO_WINDOW).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).to_string())
}

/// Parses `netsh wlan show interfaces`. Its labels are localised, so this matches the
/// English names and falls back to line order for the few that matter most.
pub fn wifi() -> Option<WiFi> {
    let text = run("netsh", &["wlan", "show", "interfaces"])?;
    let mut w = WiFi::default();
    let mut connected = false;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(" : ") else { continue };
        let (key, value) = (key.trim().to_lowercase(), value.trim().to_string());
        match key.as_str() {
            "state" => connected = value.eq_ignore_ascii_case("connected"),
            "ssid" => w.ssid = Some(value),
            "signal" => w.signal = value.trim_end_matches('%').trim().parse().ok(),
            "channel" => w.channel = Some(value),
            "band" => w.band = Some(value),
            "radio type" => {
                w.standard = Some(match value.as_str() {
                    "802.11be" => "Wi‑Fi 7 (be)".into(),
                    "802.11ax" => "Wi‑Fi 6 (ax)".into(),
                    "802.11ac" => "Wi‑Fi 5 (ac)".into(),
                    "802.11n" => "Wi‑Fi 4 (n)".into(),
                    other => other.to_string(),
                })
            }
            "authentication" => w.security = Some(value.replace("-Personal", " Personal").replace("-Enterprise", " Enterprise")),
            "receive rate (mbps)" => w.rx_mbps = value.parse().ok(),
            _ => {}
        }
    }
    (connected || w.ssid.is_some()).then_some(w)
}

pub fn public_ip(v6: bool) -> Option<String> {
    let url = if v6 { "https://api6.ipify.org" } else { "https://api.ipify.org" };
    let flag = if v6 { "-6" } else { "-4" };
    let ip = run("curl.exe", &["-s", flag, "--max-time", "4", url])?.trim().to_string();
    (!ip.is_empty() && ip.len() < 60 && !ip.contains('<')).then_some(ip)
}

pub fn ping(target: [u8; 4]) -> Option<f64> {
    unsafe {
        let handle = IcmpCreateFile();
        if handle.is_null() || handle as isize == -1 {
            return None;
        }
        let payload = [0u8; 32];
        let mut reply = vec![0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + payload.len() + 8];
        let address = u32::from_ne_bytes(target);
        let n = IcmpSendEcho(handle, address, payload.as_ptr() as *const _, payload.len() as u16, std::ptr::null(), reply.as_mut_ptr() as *mut _, reply.len() as u32, 1000);
        IcmpCloseHandle(handle);
        if n == 0 {
            return None;
        }
        let r = &*(reply.as_ptr() as *const ICMP_ECHO_REPLY);
        (r.Status == 0).then_some(r.RoundTripTime as f64)
    }
}

/// Everything at once; called from a worker thread.
pub fn collect(previous: &NetInfo, refresh_public: bool) -> NetInfo {
    NetInfo {
        adapters: adapters(),
        wifi: wifi(),
        public_ipv4: if refresh_public { public_ip(false) } else { previous.public_ipv4.clone() },
        public_ipv6: if refresh_public { public_ip(true) } else { previous.public_ipv6.clone() },
        ping_ms: ping([1, 1, 1, 1]),
    }
}

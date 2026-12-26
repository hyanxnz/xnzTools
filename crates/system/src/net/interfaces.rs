//! `net.interfaces`: what the operating system knows about its own adapters. Sends nothing.

use serde::Serialize;
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use xnz_core::{CallCtx, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterKind {
    Ethernet,
    Wifi,
    Cellular,
    Bluetooth,
    Vpn,
    /// Created by a hypervisor (Hyper-V, WSL, VirtualBox, VMware).
    Virtual,
    Other,
}

#[derive(Debug, Clone, Serialize)]
pub struct Address {
    pub address: IpAddr,
    pub prefix: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mask: Option<Ipv4Addr>,
    pub scope: Scope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Public,
    Private,
    LinkLocal,
    Loopback,
    /// RFC 6598, used by providers that share one public address among customers.
    CarrierNat,
}

#[derive(Debug, Clone, Serialize)]
pub struct Adapter {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: AdapterKind,
    pub mac: Option<String>,
    pub ipv4: Vec<Address>,
    pub ipv6: Vec<Address>,
    pub gateways: Vec<IpAddr>,
    pub dns: Vec<IpAddr>,
    pub dhcp: bool,
    /// Bits per second; absent when the driver does not say.
    pub link_bps: Option<u64>,
    pub mtu: u32,
    /// Internet traffic currently leaves through this one.
    pub primary: bool,
}

pub fn call(_: &CallCtx, _: Value) -> Result<Value> {
    Ok(json!({ "adapters": adapters()? }))
}

/// Adapters that are up, without loopback, the primary one first.
pub fn adapters() -> Result<Vec<Adapter>> {
    let mut list = sys::adapters()?;
    list.sort_by_key(|a| (!a.primary, a.gateways.is_empty(), a.kind == AdapterKind::Virtual, a.name.to_lowercase()));
    Ok(list)
}

/// DNS servers this computer uses, best first.
pub fn system_dns() -> Result<Vec<IpAddr>> {
    let mut out: Vec<IpAddr> = vec![];
    for ip in adapters()?.into_iter().flat_map(|a| a.dns) {
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    Ok(out)
}

pub fn scope(ip: IpAddr) -> Scope {
    match ip {
        IpAddr::V4(a) if a.is_loopback() => Scope::Loopback,
        IpAddr::V4(a) if a.is_private() => Scope::Private,
        IpAddr::V4(a) if a.is_link_local() => Scope::LinkLocal,
        IpAddr::V4(a) if a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 64 => Scope::CarrierNat,
        IpAddr::V6(a) if a.is_loopback() => Scope::Loopback,
        IpAddr::V6(a) if a.is_unique_local() => Scope::Private,
        IpAddr::V6(a) if a.is_unicast_link_local() => Scope::LinkLocal,
        _ => Scope::Public,
    }
}

/// Windows fills unconfigured IPv6 DNS with these long-deprecated placeholders.
#[cfg_attr(not(windows), allow(dead_code))]
fn is_placeholder_dns(ip: &IpAddr) -> bool {
    matches!(ip, IpAddr::V6(a) if a.segments()[..3] == [0xfec0, 0, 0])
}

/// VPN clients and hypervisors usually register as plain Ethernet, so the driver name decides first.
#[cfg_attr(not(windows), allow(dead_code))]
fn classify(if_type: u32, description: &str) -> AdapterKind {
    let d = description.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| d.contains(w));
    if has(&["hyper-v", "virtualbox", "vmware", "wsl"]) {
        return AdapterKind::Virtual;
    }
    if has(&["vpn", "wireguard", "wintun", "tap-windows", "tailscale", "zerotier", "tunnel", "hamachi", "warp", "fortinet"]) {
        return AdapterKind::Vpn;
    }
    if d.contains("bluetooth") {
        return AdapterKind::Bluetooth;
    }
    match if_type {
        6 => AdapterKind::Ethernet,
        71 => AdapterKind::Wifi,
        243 | 244 => AdapterKind::Cellular,
        // PPP, proprietary virtual, tunnel
        23 | 53 | 131 => AdapterKind::Vpn,
        _ => AdapterKind::Other,
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn address(ip: IpAddr, prefix: u8) -> Address {
    let mask =
        matches!(ip, IpAddr::V4(_)).then(|| Ipv4Addr::from(u32::MAX.checked_shl(32 - u32::from(prefix.min(32))).unwrap_or(0)));
    Address { address: ip, prefix, mask, scope: scope(ip) }
}

#[cfg(windows)]
mod sys {
    use super::*;
    use windows::Win32::NetworkManagement::IpHelper::*;
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::*;
    use xnz_core::Error;

    const DHCP_ENABLED: u32 = 0x4;
    const LOOPBACK: u32 = 24;

    pub fn adapters() -> Result<Vec<Adapter>> {
        let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
        let mut size = 32 * 1024u32;
        // u64 elements give the alignment the structures need.
        let mut buf: Vec<u64> = vec![];
        for _ in 0..5 {
            buf.resize(size as usize / 8 + 1, 0);
            let head = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
            // SAFETY: `head` points to at least `size` writable bytes.
            match unsafe { GetAdaptersAddresses(u32::from(AF_UNSPEC.0), flags, None, Some(head), &mut size) } {
                0 => return Ok(collect(head)),
                111 => continue,          // ERROR_BUFFER_OVERFLOW: `size` now holds what is needed
                232 => return Ok(vec![]), // ERROR_NO_DATA
                code => return Err(Error::internal(std::io::Error::from_raw_os_error(code as i32))),
            }
        }
        Err(Error::internal("the adapter list keeps changing"))
    }

    fn collect(head: *const IP_ADAPTER_ADDRESSES_LH) -> Vec<Adapter> {
        let (best4, best6) =
            (best_interface(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))), best_interface("2606:4700:4700::1111".parse().ok()));
        let mut out = vec![];
        let mut next = head;
        // SAFETY: the list was just filled in by GetAdaptersAddresses and its buffer outlives this loop.
        while let Some(a) = unsafe { next.as_ref() } {
            next = a.Next;
            if a.OperStatus != IfOperStatusUp || a.IfType == LOOPBACK {
                continue;
            }
            let index = unsafe { a.Anonymous1.Anonymous.IfIndex };
            let description = unsafe { a.Description.to_string() }.unwrap_or_default();
            let mut ad = Adapter {
                id: unsafe { a.AdapterName.to_string() }.unwrap_or_default(),
                name: unsafe { a.FriendlyName.to_string() }.unwrap_or_default(),
                kind: classify(a.IfType, &description),
                description,
                mac: mac(&a.PhysicalAddress[..(a.PhysicalAddressLength as usize).min(8)]),
                ipv4: vec![],
                ipv6: vec![],
                gateways: vec![],
                dns: vec![],
                dhcp: unsafe { a.Anonymous2.Flags } & DHCP_ENABLED != 0,
                link_bps: Some(a.ReceiveLinkSpeed).filter(|s| *s != u64::MAX && *s > 0),
                mtu: a.Mtu,
                primary: best4.or(best6).is_some_and(|b| b == index || b == a.Ipv6IfIndex),
            };
            let mut p = a.FirstUnicastAddress;
            while let Some(u) = unsafe { p.as_ref() } {
                p = u.Next;
                match unsafe { ip_of(&u.Address) } {
                    Some(ip @ IpAddr::V4(_)) => ad.ipv4.push(address(ip, u.OnLinkPrefixLength)),
                    Some(ip) => ad.ipv6.push(address(ip, u.OnLinkPrefixLength)),
                    None => {}
                }
            }
            let mut p = a.FirstGatewayAddress;
            while let Some(g) = unsafe { p.as_ref() } {
                p = g.Next;
                ad.gateways.extend(unsafe { ip_of(&g.Address) });
            }
            let mut p = a.FirstDnsServerAddress;
            while let Some(d) = unsafe { p.as_ref() } {
                p = d.Next;
                ad.dns.extend(unsafe { ip_of(&d.Address) }.filter(|ip| !is_placeholder_dns(ip)));
            }
            ad.ipv6.sort_by_key(|a| a.scope == Scope::LinkLocal);
            out.push(ad);
        }
        out
    }

    fn mac(bytes: &[u8]) -> Option<String> {
        let real = bytes.iter().any(|b| *b != 0);
        real.then(|| bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":"))
    }

    /// # Safety
    /// `s` must describe a valid socket address of the length it states.
    unsafe fn ip_of(s: &SOCKET_ADDRESS) -> Option<IpAddr> {
        let family = unsafe { s.lpSockaddr.as_ref() }?.sa_family;
        let len = s.iSockaddrLength as usize;
        if family == AF_INET && len >= size_of::<SOCKADDR_IN>() {
            let v4 = unsafe { &*s.lpSockaddr.cast::<SOCKADDR_IN>() };
            Some(Ipv4Addr::from(unsafe { v4.sin_addr.S_un.S_addr }.to_ne_bytes()).into())
        } else if family == AF_INET6 && len >= size_of::<SOCKADDR_IN6>() {
            let v6 = unsafe { &*s.lpSockaddr.cast::<SOCKADDR_IN6>() };
            Some(Ipv6Addr::from(unsafe { v6.sin6_addr.u.Byte }).into())
        } else {
            None
        }
    }

    /// Asks the routing table which adapter would carry traffic to `ip`. Nothing is sent.
    fn best_interface(ip: impl Into<Option<IpAddr>>) -> Option<u32> {
        let addr = socket2::SockAddr::from(std::net::SocketAddr::new(ip.into()?, 0));
        let mut index = 0;
        // SAFETY: `addr` is a complete socket address that outlives the call.
        let code = unsafe { GetBestInterfaceEx(addr.as_ptr().cast(), &mut index) };
        (code == 0).then_some(index)
    }
}

#[cfg(not(windows))]
mod sys {
    use super::*;
    pub fn adapters() -> Result<Vec<Adapter>> {
        Err(xnz_core::Error::unsupported("listing network adapters is only available on Windows for now"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_scopes() {
        assert_eq!(classify(6, "Realtek PCIe GbE Family Controller"), AdapterKind::Ethernet);
        assert_eq!(classify(71, "Intel(R) Wi-Fi 6 AX201"), AdapterKind::Wifi);
        assert_eq!(classify(6, "TAP-Windows Adapter V9"), AdapterKind::Vpn);
        assert_eq!(classify(53, "WireGuard Tunnel"), AdapterKind::Vpn);
        assert_eq!(classify(6, "Hyper-V Virtual Ethernet Adapter #2"), AdapterKind::Virtual);
        assert_eq!(classify(6, "Bluetooth Device (Personal Area Network)"), AdapterKind::Bluetooth);
        for (ip, want) in [
            ("127.0.0.1", Scope::Loopback),
            ("10.1.2.3", Scope::Private),
            ("169.254.3.4", Scope::LinkLocal),
            ("100.64.0.1", Scope::CarrierNat),
            ("100.128.0.1", Scope::Public),
            ("fd00::1", Scope::Private),
            ("fe80::1", Scope::LinkLocal),
            ("2001:db8::1", Scope::Public),
        ] {
            assert_eq!(scope(ip.parse().unwrap()), want, "{ip}");
        }
        assert!(is_placeholder_dns(&"fec0:0:0:ffff::1".parse().unwrap()));
    }

    #[test]
    fn masks() {
        let mask = |p| address("10.0.0.1".parse().unwrap(), p).mask.unwrap().to_string();
        assert_eq!(
            (mask(24), mask(0), mask(32), mask(20)),
            ("255.255.255.0".into(), "0.0.0.0".into(), "255.255.255.255".into(), "255.255.240.0".into())
        );
    }

    /// Runs on any machine, online or not; messages must not print addresses.
    #[cfg(windows)]
    #[test]
    fn real_adapters_are_consistent() {
        let list = adapters().unwrap();
        assert!(list.iter().filter(|a| a.primary).count() <= 1);
        for a in &list {
            assert!(!a.name.is_empty() && a.id.starts_with('{'));
            assert!(a.ipv4.iter().all(|x| x.address.is_ipv4() && x.prefix <= 32), "bad IPv4 entry");
            assert!(a.ipv6.iter().all(|x| x.address.is_ipv6() && x.prefix <= 128), "bad IPv6 entry");
            assert!(a.ipv4.iter().chain(&a.ipv6).all(|x| !x.address.is_unspecified()), "unspecified address");
        }
    }
}

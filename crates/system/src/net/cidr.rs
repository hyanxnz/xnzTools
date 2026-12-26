//! `net.cidr`: subnet arithmetic, offline.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use xnz_core::{Category, Error, Param, Params, Registry, Result, TextOut, ToolSpec};

const MAX_LISTED: u128 = 4096;

pub fn register(r: &mut Registry) {
    r.text(ToolSpec::text("net.cidr", Category::Network).params(vec![Param::int("split", 0, 128, 0).unit("bits")]), run);
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Network {
    v4: bool,
    /// The address as typed, right-aligned.
    address: u128,
    prefix: u32,
}

impl Network {
    fn bits(&self) -> u32 {
        if self.v4 { 32 } else { 128 }
    }
    fn host_mask(&self) -> u128 {
        host_mask(self.bits() - self.prefix)
    }
    fn first(&self) -> u128 {
        self.address & !self.host_mask()
    }
    fn last(&self) -> u128 {
        self.first() | self.host_mask()
    }
    fn show(&self, n: u128) -> String {
        if self.v4 { Ipv4Addr::from(n as u32).to_string() } else { Ipv6Addr::from(n).to_string() }
    }
}

fn host_mask(bits: u32) -> u128 {
    if bits >= 128 { u128::MAX } else { (1 << bits) - 1 }
}

/// 2^bits, which for a whole IPv6 /0 does not fit in 128 bits.
fn power_of_two(bits: u32) -> String {
    if bits >= 128 { "340282366920938463463374607431768211456".into() } else { (1u128 << bits).to_string() }
}

/// Accepts `10.0.0.1/8`, `10.0.0.1/255.0.0.0`, `10.0.0.0 255.0.0.0`, a wildcard mask, or a lone address.
fn parse(line: &str) -> Result<Network, (usize, String)> {
    let split = line.find(|c: char| c == '/' || c.is_whitespace()).unwrap_or(line.len());
    let (addr, rest) = line.split_at(split);
    let mask = rest.trim_start_matches(|c: char| c == '/' || c.is_whitespace()).trim_end();
    let mask_at = line[..line.len() - rest.trim_start_matches(|c: char| c == '/' || c.is_whitespace()).len()].chars().count() + 1;
    let ip: IpAddr = addr.parse().map_err(|_| (1, format!("`{addr}` is not an IP address")))?;
    let (v4, address) = match ip {
        IpAddr::V4(a) => (true, u32::from(a).into()),
        IpAddr::V6(a) => (false, u128::from(a)),
    };
    let max = if v4 { 32 } else { 128 };
    let bad = || (mask_at, format!("`{mask}` is not a mask or a prefix between 0 and {max}"));
    let prefix = if mask.is_empty() {
        max
    } else if let Ok(n) = mask.parse::<u32>() {
        Some(n).filter(|n| *n <= max).ok_or_else(bad)?
    } else {
        let m = u32::from(mask.parse::<Ipv4Addr>().ok().filter(|_| v4).ok_or_else(bad)?);
        // 255.255.255.0 or, as in Cisco access lists, 0.0.0.255.
        let m = if m.leading_ones() == 0 && m.leading_zeros() < 32 { !m } else { m };
        Some(m.leading_ones()).filter(|ones| ones + m.trailing_zeros() == 32 || m == u32::MAX).ok_or_else(bad)?
    };
    Ok(Network { v4, address, prefix })
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let mut lines = input.lines().enumerate().filter(|(_, l)| !l.trim().is_empty());
    let Some((row, line)) = lines.next() else { return Ok(TextOut::default()) };
    if let Some((extra, _)) = lines.next() {
        return Ok(TextOut::invalid(extra + 1, 1, "one network at a time"));
    }
    let indent = line.chars().take_while(|c| c.is_whitespace()).count();
    let net = match parse(line.trim()) {
        Ok(n) => n,
        Err((column, message)) => return Ok(TextOut::invalid(row + 1, indent + column, message)),
    };
    let size = net.bits() - net.prefix;
    let (first, last) = (net.first(), net.last());
    let cidr = |n: u128, prefix: u32| format!("{}/{prefix}", net.show(n));

    let split = p.u32("split");
    let mut out = TextOut::default();
    let mut subnets = None;
    if split != 0 {
        if split <= net.prefix || split > net.bits() {
            return Err(Error::param("split", format!("choose a prefix between /{} and /{}", net.prefix + 1, net.bits())));
        }
        let extra = split - net.prefix;
        let listed = if extra >= 64 { MAX_LISTED } else { (1u128 << extra).min(MAX_LISTED) };
        let step = net.bits() - split;
        let mut rows: Vec<String> = (0..listed)
            .map(|i| {
                let start = first + (i << step);
                format!("{}\t{} - {}", cidr(start, split), net.show(start), net.show(start | host_mask(step)))
            })
            .collect();
        if extra >= 64 || (1u128 << extra) > MAX_LISTED {
            rows.push("…".into());
        }
        out.text = rows.join("\n");
        subnets = Some(power_of_two(extra));
    }

    out = out.fact("network", cidr(first, net.prefix));
    if net.v4 {
        let mask = !(net.host_mask() as u32);
        out = out.fact("mask", Ipv4Addr::from(mask)).fact("wildcard", Ipv4Addr::from(!mask));
        // Links of two (RFC 3021) and single hosts have no broadcast address.
        let usable = if size >= 2 { (first + 1, last - 1) } else { (first, last) };
        if size >= 2 {
            out = out.fact("broadcast", net.show(last));
        }
        let hosts = if size >= 2 { (1u64 << size) - 2 } else { 1 << size };
        out = out.fact("first_host", net.show(usable.0)).fact("last_host", net.show(usable.1)).fact("hosts", hosts);
        out = out.fact("addresses", power_of_two(size)).fact("ip_class", class(net.address as u32));
    } else {
        out =
            out.fact("first_address", net.show(first)).fact("last_address", net.show(last)).fact("addresses", power_of_two(size));
    }
    let (key, reference) = scope(&net);
    out = out.fact(key, reference);
    Ok(match subnets {
        Some(n) => out.fact("subnets", n),
        None => out,
    })
}

fn class(ip: u32) -> char {
    match ip.leading_ones() {
        0 => 'A',
        1 => 'B',
        2 => 'C',
        3 => 'D',
        _ => 'E',
    }
}

/// The label of the fact says what kind of network it is; the value, where that is defined.
fn scope(net: &Network) -> (&'static str, &'static str) {
    let within = |cidr: &str| {
        parse(cidr).is_ok_and(|b| b.v4 == net.v4 && b.prefix <= net.prefix && b.first() <= net.address && net.address <= b.last())
    };
    const BLOCKS: &[(&str, &str, &str)] = &[
        ("10.0.0.0/8", "scope_private", "RFC 1918, 10.0.0.0/8"),
        ("172.16.0.0/12", "scope_private", "RFC 1918, 172.16.0.0/12"),
        ("192.168.0.0/16", "scope_private", "RFC 1918, 192.168.0.0/16"),
        ("100.64.0.0/10", "scope_carrier_nat", "RFC 6598, 100.64.0.0/10"),
        ("127.0.0.0/8", "scope_loopback", "RFC 1122, 127.0.0.0/8"),
        ("169.254.0.0/16", "scope_link_local", "RFC 3927, 169.254.0.0/16"),
        ("192.0.2.0/24", "scope_documentation", "RFC 5737, 192.0.2.0/24"),
        ("198.51.100.0/24", "scope_documentation", "RFC 5737, 198.51.100.0/24"),
        ("203.0.113.0/24", "scope_documentation", "RFC 5737, 203.0.113.0/24"),
        ("198.18.0.0/15", "scope_reserved", "RFC 2544, 198.18.0.0/15"),
        ("224.0.0.0/4", "scope_multicast", "RFC 5771, 224.0.0.0/4"),
        ("240.0.0.0/4", "scope_reserved", "RFC 1112, 240.0.0.0/4"),
        ("0.0.0.0/8", "scope_reserved", "RFC 791, 0.0.0.0/8"),
        ("::1/128", "scope_loopback", "RFC 4291, ::1/128"),
        ("fc00::/7", "scope_private", "RFC 4193, fc00::/7"),
        ("fe80::/10", "scope_link_local", "RFC 4291, fe80::/10"),
        ("ff00::/8", "scope_multicast", "RFC 4291, ff00::/8"),
        ("2001:db8::/32", "scope_documentation", "RFC 3849, 2001:db8::/32"),
        ("2000::/3", "scope_public", "RFC 4291, 2000::/3"),
    ];
    match BLOCKS.iter().find(|b| within(b.0)) {
        Some((_, key, reference)) => (key, reference),
        None if net.v4 => ("scope_public", "IPv4"),
        None => ("scope_reserved", "IPv6"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn out(input: &str, split: i64) -> Result<TextOut> {
        let mut r = Registry::default();
        register(&mut r);
        r.run_text("net.cidr", input, json!({ "split": split }).as_object().unwrap())
    }
    fn fact(o: &TextOut, key: &str) -> String {
        o.facts.iter().find(|f| f.key == key).map(|f| f.value.clone()).unwrap_or_else(|| format!("no {key}"))
    }

    #[test]
    fn a_home_network() {
        let o = out("192.168.1.10/24", 0).unwrap();
        assert!(o.text.is_empty(), "the facts say it all");
        for (key, want) in [
            ("network", "192.168.1.0/24"),
            ("mask", "255.255.255.0"),
            ("wildcard", "0.0.0.255"),
            ("broadcast", "192.168.1.255"),
            ("first_host", "192.168.1.1"),
            ("last_host", "192.168.1.254"),
            ("hosts", "254"),
            ("addresses", "256"),
            ("ip_class", "C"),
            ("scope_private", "RFC 1918, 192.168.0.0/16"),
        ] {
            assert_eq!(fact(&o, key), want, "{key}");
        }
    }

    #[test]
    fn every_way_to_write_it() {
        for s in [
            "10.0.0.0 255.255.0.0",
            "10.0.5.5/16",
            "10.0.0.0/255.255.0.0",
            "  10.0.9.9   /16 ",
            "10.0.0.0 0.0.255.255",
            "\n10.0.0.0/16\n",
        ] {
            assert_eq!(fact(&out(s, 0).unwrap(), "network"), "10.0.0.0/16", "{s:?}");
        }
        assert_eq!(fact(&out("8.8.8.8", 0).unwrap(), "network"), "8.8.8.8/32");
    }

    #[test]
    fn edges() {
        let all = out("0.0.0.0/0", 0).unwrap();
        assert_eq!(
            (fact(&all, "addresses"), fact(&all, "mask"), fact(&all, "hosts")),
            ("4294967296".into(), "0.0.0.0".into(), "4294967294".into())
        );
        assert_eq!(fact(&out("0.0.0.0 0.0.0.0", 0).unwrap(), "mask"), "0.0.0.0");
        let link = out("10.0.0.1/31", 0).unwrap();
        assert_eq!(
            (fact(&link, "hosts"), fact(&link, "first_host"), fact(&link, "broadcast")),
            ("2".into(), "10.0.0.0".into(), "no broadcast".into())
        );
        assert_eq!(fact(&out("10.0.0.1/32", 0).unwrap(), "hosts"), "1");
        let v6 = out("2001:db8:abcd::1/48", 0).unwrap();
        assert_eq!(
            (fact(&v6, "network").as_str(), fact(&v6, "last_address").as_str()),
            ("2001:db8:abcd::/48", "2001:db8:abcd:ffff:ffff:ffff:ffff:ffff")
        );
        assert_eq!(fact(&v6, "addresses"), "1208925819614629174706176");
        assert_eq!(fact(&out("::/0", 0).unwrap(), "addresses"), "340282366920938463463374607431768211456");
    }

    #[test]
    fn splitting() {
        let o = out("192.168.0.0/24", 26).unwrap();
        let rows: Vec<_> = o.text.lines().collect();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[3], "192.168.0.192/26\t192.168.0.192 - 192.168.0.255");
        assert_eq!(fact(&o, "subnets"), "4");
        let big = out("::/0", 128).unwrap();
        assert_eq!((big.text.lines().count(), fact(&big, "subnets").len()), (MAX_LISTED as usize + 1, 39));
        let last = out("ffff:ffff:ffff:ffff::/64", 76).unwrap();
        assert!(
            last.text
                .ends_with("ffff:ffff:ffff:ffff:fff0::/76\tffff:ffff:ffff:ffff:fff0:: - ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff")
        );
        for bad in [24, 8, 33] {
            assert_eq!(out("192.168.0.0/24", bad).unwrap_err().param.as_deref(), Some("split"));
        }
    }

    #[test]
    fn mistakes_point_at_the_place() {
        for (input, line, column) in [
            ("300.1.1.1/24", 1, 1),
            ("10.0.0.0/33", 1, 10),
            ("10.0.0.0 255.0.255.0", 1, 10),
            ("\n  ação", 2, 3),
            ("::1/129", 1, 5),
            ("::1 255.0.0.0", 1, 5),
            ("10.0.0.0/8\n10.0.0.0/8", 2, 1),
            ("10.0.0.0/99999999999999999999", 1, 10),
        ] {
            let d = &out(input, 0).unwrap().diagnostics;
            assert_eq!(d.first().map(|d| (d.line, d.column)), Some((line, column)), "{input:?}");
        }
        assert!(out("", 0).unwrap().facts.is_empty());
    }
}

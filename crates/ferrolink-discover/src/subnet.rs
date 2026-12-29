//! Which addresses the port check may touch: private subnets of the local interfaces only.

use std::collections::BTreeSet;
use std::net::Ipv4Addr;

use crate::DiscoverError;

/// The widest subnet scanned around an address; wider netmasks are cut down to this.
const WIDEST_PREFIX: u32 = 22;
/// Interface name prefixes of tunnels and VPNs, which are never scanned.
const TUNNEL_PREFIXES: [&str; 6] = ["utun", "tun", "tap", "ppp", "ipsec", "wg"];

/// The parts of an interface the scan decides on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Nic {
    /// The interface name, such as `en0`.
    pub name: String,
    /// The IPv4 address of the interface.
    pub ip: Ipv4Addr,
    /// The subnet mask of the address.
    pub netmask: Ipv4Addr,
    /// Whether the interface is up.
    pub up: bool,
    /// Whether the interface is point-to-point.
    pub point_to_point: bool,
    /// Whether the address is a loopback address.
    pub loopback: bool,
}

/// True for the private ranges (10/8, 172.16/12, 192.168/16) and link-local 169.254/16.
pub(crate) fn is_private(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}

/// True for the tunnel and VPN interface names.
pub(crate) fn is_tunnel(name: &str) -> bool {
    TUNNEL_PREFIXES
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

/// The addresses to probe for these interfaces: each usable private subnet once, own address
/// and network and broadcast addresses left out.
pub(crate) fn scan_targets(nics: &[Nic]) -> Vec<Ipv4Addr> {
    let mut targets = BTreeSet::new();
    for nic in nics {
        let usable = nic.up && !nic.loopback && !nic.point_to_point && !is_tunnel(&nic.name);
        if usable && is_private(nic.ip) {
            targets.extend(subnet_hosts(nic.ip, nic.netmask));
        }
    }
    targets.into_iter().collect()
}

/// The host addresses of the subnet of `ip`, cut to at most a /22 around `ip`.
/// Returns nothing for a public address.
pub(crate) fn subnet_hosts(ip: Ipv4Addr, netmask: Ipv4Addr) -> Vec<Ipv4Addr> {
    if !is_private(ip) {
        return Vec::new();
    }
    let own = u32::from(ip);
    let prefix = u32::from(netmask).leading_ones().max(WIDEST_PREFIX);
    let host_bits = 32 - prefix;
    let mask = u32::MAX << host_bits;
    let network = own & mask;
    let broadcast = network | !mask;
    (network..=broadcast)
        .filter(|&address| address != network && address != broadcast && address != own)
        .map(Ipv4Addr::from)
        .collect()
}

/// The interfaces of this computer, as the scan sees them.
pub(crate) fn local_nics() -> Result<Vec<Nic>, DiscoverError> {
    let interfaces = if_addrs::get_if_addrs()?;
    Ok(interfaces
        .iter()
        .filter_map(|interface| match &interface.addr {
            if_addrs::IfAddr::V4(v4) => Some(Nic {
                name: interface.name.clone(),
                ip: v4.ip,
                netmask: v4.netmask,
                up: interface.is_oper_up(),
                point_to_point: interface.is_p2p(),
                loopback: interface.is_loopback(),
            }),
            if_addrs::IfAddr::V6(_) => None,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> Ipv4Addr {
        text.parse().expect("test address")
    }

    fn nic(name: &str, address: &str, netmask: &str) -> Nic {
        Nic {
            name: name.to_owned(),
            ip: ip(address),
            netmask: ip(netmask),
            up: true,
            point_to_point: false,
            loopback: false,
        }
    }

    #[test]
    fn subnet_of_a_home_network_excludes_network_broadcast_and_own() {
        let hosts = subnet_hosts(ip("192.168.1.10"), ip("255.255.255.0"));
        assert_eq!(hosts.len(), 253);
        assert!(hosts.contains(&ip("192.168.1.1")));
        assert!(hosts.contains(&ip("192.168.1.254")));
        assert!(!hosts.contains(&ip("192.168.1.0")));
        assert!(!hosts.contains(&ip("192.168.1.255")));
        assert!(!hosts.contains(&ip("192.168.1.10")));
    }

    #[test]
    fn wider_netmask_is_cut_to_a_slash_22_around_own_address() {
        let hosts = subnet_hosts(ip("10.0.0.5"), ip("255.0.0.0"));
        assert_eq!(hosts.len(), 1021, "a /22 has 1024 addresses, minus three");
        assert!(hosts.contains(&ip("10.0.3.254")));
        assert!(!hosts.contains(&ip("10.0.4.1")));
        let hosts = subnet_hosts(ip("172.16.5.9"), ip("255.240.0.0"));
        assert!(hosts.contains(&ip("172.16.4.1")));
        assert!(!hosts.contains(&ip("172.16.8.1")));
    }

    #[test]
    fn public_address_gives_no_hosts() {
        assert!(subnet_hosts(ip("8.8.8.8"), ip("255.255.255.0")).is_empty());
        assert!(subnet_hosts(ip("203.0.113.7"), ip("255.255.0.0")).is_empty());
        let nics = [nic("en0", "8.8.8.8", "255.255.255.0")];
        assert!(scan_targets(&nics).is_empty());
    }

    #[test]
    fn tunnel_and_unusable_interfaces_are_skipped() {
        for name in ["utun3", "tun0", "tap1", "ppp0", "ipsec0", "wg0"] {
            assert!(is_tunnel(name), "{name} is a tunnel");
            let nics = [nic(name, "10.8.0.2", "255.255.255.0")];
            assert!(scan_targets(&nics).is_empty(), "{name} must be skipped");
        }
        let mut down = nic("en1", "192.168.2.3", "255.255.255.0");
        down.up = false;
        let mut p2p = nic("en2", "192.168.3.3", "255.255.255.0");
        p2p.point_to_point = true;
        let mut lo = nic("lo0", "10.0.0.1", "255.0.0.0");
        lo.loopback = true;
        assert!(scan_targets(&[down, p2p, lo]).is_empty());
        assert!(!is_tunnel("en0"));
    }

    #[test]
    fn usable_interface_is_scanned_once_even_when_listed_twice() {
        let nics = [
            nic("en0", "192.168.1.10", "255.255.255.0"),
            nic("en0", "192.168.1.10", "255.255.255.0"),
        ];
        let targets = scan_targets(&nics);
        assert_eq!(targets.len(), 253);
        let link_local = [nic("en3", "169.254.7.7", "255.255.0.0")];
        assert!(scan_targets(&link_local).contains(&ip("169.254.7.8")));
    }
}

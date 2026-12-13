use std::net::Ipv4Addr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tunnel {
    pub ifname: String,
    pub local_ip: Ipv4Addr,
    pub server_ip: Option<Ipv4Addr>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TunnelDetect {
    None,
    SplitOnly(String),
    Full(Tunnel),
}

struct Route<'a> {
    dest: &'a str,
    gateway: &'a str,
    flags: &'a str,
    netif: &'a str,
}

fn parse_routes(netstat: &str) -> Vec<Route<'_>> {
    netstat
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let (dest, gateway, flags, netif) = (it.next()?, it.next()?, it.next()?, it.next()?);
            if dest == "Destination" {
                return None;
            }
            Some(Route {
                dest,
                gateway,
                flags,
                netif,
            })
        })
        .collect()
}

/// Interface name -> IPv4 address pairs, from `ifconfig` output.
fn parse_inets(ifconfig: &str) -> Vec<(&str, Ipv4Addr)> {
    let mut out = Vec::new();
    let mut cur = "";
    for l in ifconfig.lines() {
        if !l.starts_with(char::is_whitespace) {
            cur = l.split(':').next().unwrap_or("");
        } else if let Some(rest) = l.trim().strip_prefix("inet ") {
            if let Some(ip) = rest.split_whitespace().next().and_then(|a| a.parse().ok()) {
                out.push((cur, ip));
            }
        }
    }
    out
}

fn is_utun(n: &str) -> bool {
    n.starts_with("utun")
}

fn host_ip(dest: &str) -> Option<Ipv4Addr> {
    dest.strip_suffix("/32").unwrap_or(dest).parse().ok()
}

pub fn detect_tunnel(netstat: &str, ifconfig: &str) -> TunnelDetect {
    let routes = parse_routes(netstat);
    let inets = parse_inets(ifconfig);
    let inet_of = |n: &str| inets.iter().find(|(i, _)| *i == n).map(|(_, ip)| *ip);

    // Full: default route via utun, or both halves of the default (0/1 + 128.0/1)
    // on the same utun. Only one half is treated as split.
    let full_if = routes.iter().filter(|r| is_utun(r.netif)).find_map(|r| {
        let both_halves = |a: &str, b: &str| {
            routes.iter().any(|x| x.netif == r.netif && x.dest == a)
                && routes.iter().any(|x| x.netif == r.netif && x.dest == b)
        };
        (r.dest == "default" || both_halves("0/1", "128.0/1")).then_some(r.netif)
    });

    if let Some(ifname) = full_if {
        let Some(local_ip) = inet_of(ifname) else {
            return TunnelDetect::None;
        };
        let phys_gw = routes
            .iter()
            .find(|r| r.dest == "default" && !is_utun(r.netif))
            .map(|r| r.gateway);
        let servers: Vec<(Ipv4Addr, &str)> = routes
            .iter()
            .filter(|r| {
                r.flags.contains('G')
                    && (r.flags.contains('H') || r.dest.ends_with("/32"))
                    && !is_utun(r.netif)
                    && r.netif != "lo0"
            })
            .filter_map(|r| Some((host_ip(r.dest)?, r.gateway)))
            .collect();
        let server_ip = servers
            .iter()
            .find(|(_, gw)| Some(*gw) == phys_gw)
            .or_else(|| servers.first())
            .map(|(ip, _)| *ip);
        return TunnelDetect::Full(Tunnel {
            ifname: ifname.to_string(),
            local_ip,
            server_ip,
        });
    }

    let split = routes.iter().find(|r| {
        is_utun(r.netif)
            && inet_of(r.netif).is_some()
            && !r.dest.starts_with("169.254")
            && !r.dest.starts_with("224.")
            && !r.dest.starts_with("255.")
            && !r.gateway.starts_with("link#")
    });
    match split {
        Some(r) => TunnelDetect::SplitOnly(r.netif.to_string()),
        None => TunnelDetect::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openvpn_full_tunnel() {
        assert_eq!(
            detect_tunnel(
                include_str!("../tests/fixtures/netstat_openvpn.txt"),
                include_str!("../tests/fixtures/ifconfig_openvpn.txt")
            ),
            TunnelDetect::Full(Tunnel {
                ifname: "utun5".into(),
                local_ip: "172.31.77.36".parse().unwrap(),
                server_ip: Some("198.51.100.37".parse().unwrap())
            })
        );
    }
    #[test]
    fn no_vpn() {
        assert_eq!(
            detect_tunnel(include_str!("../tests/fixtures/netstat_novpn.txt"), ""),
            TunnelDetect::None
        );
    }
    #[test]
    fn split_only() {
        assert_eq!(
            detect_tunnel(
                include_str!("../tests/fixtures/netstat_split.txt"),
                include_str!("../tests/fixtures/ifconfig_openvpn.txt")
            ),
            TunnelDetect::SplitOnly("utun5".into())
        );
    }
    #[test]
    fn default_via_utun_without_server_route() {
        match detect_tunnel(
            include_str!("../tests/fixtures/netstat_default_utun.txt"),
            include_str!("../tests/fixtures/ifconfig_openvpn.txt"),
        ) {
            TunnelDetect::Full(t) => {
                assert_eq!(t.ifname, "utun7");
                assert_eq!(t.server_ip, None);
            }
            other => panic!("{other:?}"),
        }
    }
}

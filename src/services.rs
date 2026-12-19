// src/services.rs

/// Curated Top-100 most commonly open TCP ports (ordered roughly by prevalence).
pub const TOP_100_PORTS: &[u16] = &[
    80, 443, 22, 21, 25, 53, 110, 143, 445, 3389, 3306, 8080, 8443, 23, 587, 993, 995, 139, 135,
    111, 5432, 6379, 27017, 1433, 1521, 5900, 8000, 8008, 8888, 9090, 9200, 9300, 3000, 5000, 5001,
    465, 2049, 1723, 5060, 5061, 8081, 8082, 8181, 8200, 8500, 8880, 9000, 9001, 9042, 9100, 11211,
    6443, 2375, 2376, 2379, 2380, 10250, 3128, 1080, 1194, 51820, 389, 636, 88, 464, 514, 515, 548,
    554, 631, 873, 1025, 1434, 1883, 2181, 2222, 3268, 3269, 4369, 5222, 5672, 5984, 5985, 5986,
    6000, 6667, 7001, 7070, 7474, 8009, 8088, 8090, 8333, 9418, 9999, 10000, 15672, 25565, 32400,
    49152,
];

/// Returns the first `count` ports from `TOP_100_PORTS` (clamped to `TOP_100_PORTS.len()`),
/// sorted and deduplicated.
pub fn top_ports(count: usize) -> Vec<u16> {
    let n = count.clamp(1, TOP_100_PORTS.len());
    let mut ports = TOP_100_PORTS[..n].to_vec();
    ports.sort_unstable();
    ports.dedup();
    ports
}

/// Maps well-known TCP port numbers to their common service name.
pub fn service_name(port: u16) -> Option<&'static str> {
    match port {
        20 => Some("ftp-data"),
        21 => Some("ftp"),
        22 => Some("ssh"),
        23 => Some("telnet"),
        25 => Some("smtp"),
        53 => Some("dns"),
        67 | 68 => Some("dhcp"),
        69 => Some("tftp"),
        80 => Some("http"),
        88 => Some("kerberos"),
        110 => Some("pop3"),
        111 => Some("rpcbind"),
        119 => Some("nntp"),
        123 => Some("ntp"),
        135 => Some("msrpc"),
        139 => Some("netbios-ssn"),
        143 => Some("imap"),
        161 => Some("snmp"),
        389 => Some("ldap"),
        443 => Some("https"),
        445 => Some("smb"),
        465 => Some("smtps"),
        514 => Some("syslog"),
        515 => Some("printer"),
        548 => Some("afp"),
        554 => Some("rtsp"),
        587 => Some("submission"),
        631 => Some("ipp"),
        636 => Some("ldaps"),
        873 => Some("rsync"),
        993 => Some("imaps"),
        995 => Some("pop3s"),
        1080 => Some("socks"),
        1194 => Some("openvpn"),
        1433 => Some("mssql"),
        1521 => Some("oracle"),
        1723 => Some("pptp"),
        1883 => Some("mqtt"),
        2049 => Some("nfs"),
        2181 => Some("zookeeper"),
        2222 => Some("ssh-alt"),
        2375 => Some("docker"),
        2376 => Some("docker-tls"),
        2379 | 2380 => Some("etcd"),
        3000 => Some("http-dev"),
        3128 => Some("squid-proxy"),
        3306 => Some("mysql"),
        3389 => Some("rdp"),
        5000 => Some("upnp/http"),
        5060 => Some("sip"),
        5061 => Some("sips"),
        5222 => Some("xmpp"),
        5432 => Some("postgres"),
        5672 => Some("amqp"),
        5900 => Some("vnc"),
        5984 => Some("couchdb"),
        5985 => Some("winrm"),
        5986 => Some("winrm-tls"),
        6379 => Some("redis"),
        6443 => Some("k8s-api"),
        6667 => Some("irc"),
        8000 | 8008 | 8080 | 8081 | 8888 => Some("http-alt"),
        8443 => Some("https-alt"),
        9000 => Some("php-fpm/sonar"),
        9090 => Some("prometheus"),
        9100 => Some("jetdirect"),
        9200 => Some("elasticsearch"),
        9418 => Some("git"),
        10250 => Some("kubelet"),
        11211 => Some("memcached"),
        15672 => Some("rabbitmq-ui"),
        25565 => Some("minecraft"),
        27017 => Some("mongodb"),
        32400 => Some("plex"),
        51820 => Some("wireguard"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_name_identifies_common_ports() {
        assert_eq!(service_name(22), Some("ssh"));
        assert_eq!(service_name(80), Some("http"));
        assert_eq!(service_name(443), Some("https"));
        assert_eq!(service_name(5432), Some("postgres"));
        assert_eq!(service_name(65432), None);
    }

    #[test]
    fn top_ports_returns_sorted_unique_subset() {
        let p = top_ports(10);
        assert_eq!(p.len(), 10);
        assert!(p.contains(&80));
        assert!(p.contains(&443));
        assert!(p.windows(2).all(|w| w[0] < w[1]));

        let all = top_ports(999);
        assert_eq!(all.len(), TOP_100_PORTS.len());
    }
}

//! Turns the configuration of a session into the settings of a VNC session, and says which
//! hosts need no "not encrypted" warning.

use std::net::IpAddr;

use ferrolink_session::api::SessionConfig;
use ferrolink_vnc::{KeyMapping, VncConfig};

/// VNC settings for a session. The login name and password come from the credentials; the
/// domain and every RDP-only setting are ignored. The session is shared with other clients.
pub fn vnc_config(config: SessionConfig) -> VncConfig {
    VncConfig {
        host: config.host,
        port: config.port,
        username: config.credentials.username,
        password: config.credentials.password,
        keys: KeyMapping::default(),
        shared: true,
        wake_ui: config.wake_ui,
    }
}

/// True for `localhost`, any `127.x.x.x` address and `::1`: traffic that never leaves this
/// computer (an SSH tunnel), so the warning is not needed.
pub fn is_loopback(host: &str) -> bool {
    let bare = host.trim().trim_start_matches('[').trim_end_matches(']');
    if bare.eq_ignore_ascii_case("localhost") {
        return true;
    }
    bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrolink_core::model::{Protocol, ResolvedSettings};
    use ferrolink_secrets::Credentials;
    use secrecy::SecretString;

    #[test]
    fn loopback_hosts_are_recognised() {
        for host in [
            "localhost",
            "LOCALHOST",
            "127.0.0.1",
            "127.9.8.7",
            "::1",
            "[::1]",
        ] {
            assert!(is_loopback(host), "{host}");
        }
        for host in [
            "mac.example",
            "192.168.1.20",
            "10.0.0.1",
            "::2",
            "localhost.example",
        ] {
            assert!(!is_loopback(host), "{host}");
        }
    }

    #[test]
    fn vnc_config_takes_login_and_port_and_ignores_domain() {
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        let config = SessionConfig {
            host: "mac.example".to_owned(),
            port: 5901,
            settings: ResolvedSettings::microsoft_rdp_direct(),
            credentials: Credentials::from_input(
                "pascal",
                Some("LAB"),
                SecretString::from("secret".to_owned()),
            ),
            cert_pin: None,
            client_name: String::new(),
            initial_size: (800, 600),
            scale_percent: 100,
            keyboard_layout: 0,
            wake_ui: wake,
            require_nla: false,
            legacy_security: false,
            older_tls: false,
            protocol: Protocol::Vnc,
        };
        let vnc = vnc_config(config);
        assert_eq!(vnc.host, "mac.example");
        assert_eq!(vnc.port, 5901);
        assert_eq!(vnc.username, "pascal");
        assert!(vnc.shared);
        assert_eq!(vnc.keys, KeyMapping::default());
    }
}

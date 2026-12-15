//! Owned by T-014: tokenizer for the mstsc `/name:value` syntax, the mstsc option names and the
//! server-address parser shared with positional arguments.

use crate::resolve::Opt;

/// Splits the text after the `/` or `-` prefix into the option name and its inline value.
pub(crate) fn split(body: &str) -> (&str, Option<&str>) {
    match body.split_once(':') {
        Some((name, value)) => (name, Some(value)),
        None => (body, None),
    }
}

/// Maps a lowercase mstsc option name to its option; `None` if mstsc does not know it.
pub(crate) fn lookup(name: &str) -> Option<Opt> {
    Some(match name {
        "v" => Opt::Host,
        "g" => Opt::Gateway,
        "w" => Opt::Width,
        "h" => Opt::Height,
        "admin" | "console" => Opt::Admin,
        "f" | "fullscreen" => Opt::Fullscreen,
        "public" => Opt::Public,
        "multimon" | "span" => Opt::Multimon,
        "l" => Opt::ListMonitors,
        "edit" => Opt::Edit,
        "restrictedadmin" => Opt::RestrictedAdmin,
        "remoteguard" => Opt::RemoteGuard,
        "prompt" => Opt::Prompt,
        "shadow" => Opt::Shadow,
        "control" => Opt::Control,
        "noconsentprompt" => Opt::NoConsentPrompt,
        "migrate" => Opt::Migrate,
        "debug" => Opt::DebugLog,
        "?" => Opt::Help,
        _ => return None,
    })
}

/// Parses a server address: `host`, `host:port`, `[v6]`, `[v6]:port` or a bare IPv6 address
/// (several colons and no brackets: the whole text is the host and there is no port).
pub(crate) fn parse_host(value: &str) -> Result<(String, Option<u16>), String> {
    if let Some(rest) = value.strip_prefix('[') {
        let (addr, after) = rest
            .split_once(']')
            .ok_or_else(|| "missing ']' after IPv6 address".to_owned())?;
        let port = match after.strip_prefix(':') {
            Some(port) => Some(parse_port(port)?),
            None if after.is_empty() => None,
            None => return Err("expected ':<port>' after ']'".to_owned()),
        };
        return non_empty(addr).map(|host| (host, port));
    }
    let (host, port) = match value.split_once(':') {
        Some((host, port)) if !port.contains(':') => (host, Some(parse_port(port)?)),
        _ => (value, None),
    };
    non_empty(host).map(|host| (host, port))
}

fn parse_port(text: &str) -> Result<u16, String> {
    match text.parse::<u16>() {
        Ok(port) if port != 0 => Ok(port),
        _ => Err(format!("invalid port '{text}'")),
    }
}

fn non_empty(host: &str) -> Result<String, String> {
    if host.is_empty() {
        Err("server name is empty".to_owned())
    } else {
        Ok(host.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::parse_host;

    #[test]
    fn host_forms_parse() {
        assert_eq!(parse_host("srv01"), Ok(("srv01".to_owned(), None)));
        assert_eq!(
            parse_host("srv01:3390"),
            Ok(("srv01".to_owned(), Some(3390)))
        );
        assert_eq!(parse_host("[fe80::1]"), Ok(("fe80::1".to_owned(), None)));
        assert_eq!(parse_host("fe80::1"), Ok(("fe80::1".to_owned(), None)));
    }

    #[test]
    fn bad_hosts_are_rejected() {
        assert!(parse_host("").is_err());
        assert!(parse_host(":3390").is_err());
        assert!(parse_host("srv01:").is_err());
        assert!(parse_host("srv01:0").is_err());
        assert!(parse_host("srv01:70000").is_err());
        assert!(parse_host("[fe80::1").is_err());
        assert!(parse_host("[fe80::1]:").is_err());
    }
}

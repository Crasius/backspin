//! The host and the origin of a whole address, each read and written in one way.

use crate::package::is_host;

/// The host of a whole address in small letters, without its port. `None` for a text that two
/// programs could read as two hosts, and for an address whose host is still a secret's name.
pub fn host_of(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let place = rest.split(['/', '?', '#']).next()?;
    let (host, port) = place.split_once(':').unwrap_or((place, "443"));
    let host = host.to_ascii_lowercase();
    (is_host(&host) && port.parse::<u16>().is_ok()).then_some(host)
}

/// The origin of a whole address in the one way it is written here: `https://example.com`, with the
/// port only where it is not the usual one. `None` where [`host_of`] finds no host, and for what is
/// neither `https` nor `http`.
pub fn origin_of(url: &str) -> Option<String> {
    let host = host_of(url)?;
    let (scheme, rest) = url.split_once("://")?;
    let (scheme, usual) = match scheme.to_ascii_lowercase().as_str() {
        "https" => ("https", 443),
        "http" => ("http", 80),
        _ => return None,
    };
    let place = rest.split(['/', '?', '#']).next()?;
    let port = place.split_once(':').map_or(Ok(usual), |(_, port)| port.parse::<u16>()).ok()?;
    let port = if port == usual { String::new() } else { format!(":{port}") };
    Some(format!("{scheme}://{host}{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_is_read_only_where_nobody_could_read_another() {
        for (url, host) in [
            ("https://Discord.com/api?x=1", Some("discord.com")),
            ("https://127.0.0.1:2999/x", Some("127.0.0.1")),
            ("https://a.net?@evil.net", Some("a.net")),
            (r"https://evil.net\@discord.com", None),
            ("https://discord.com@evil.net/", None),
            ("https://discord.com./", None),
            ("https://[::1]:8080/", None),
            ("{webhook}", None),
            ("discord.com", None),
        ] {
            assert_eq!(host_of(url).as_deref(), host, "{url}");
        }
    }

    #[test]
    fn an_origin_is_written_in_one_way() {
        for (url, origin) in [
            ("https://Lamp.example.com:443/hook?x=1", Some("https://lamp.example.com")),
            ("HTTP://homeassistant.local:8123/api", Some("http://homeassistant.local:8123")),
            ("http://192.168.0.7:80", Some("http://192.168.0.7")),
            ("https://nas.local:80/", Some("https://nas.local:80")),
            ("https://nas.local@evil.net/", None),
            ("ftp://nas.local/", None),
            ("nas.local", None),
        ] {
            assert_eq!(origin_of(url).as_deref(), origin, "{url}");
        }
    }
}

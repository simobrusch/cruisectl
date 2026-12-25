//! What a program asks of the proxy.

use std::fmt;

use super::is_host;

/// The port of encrypted connections.
const HTTPS: u16 = 443;
/// No name is longer, in bytes.
const MOST_NAME: usize = 253;

/// Why the proxy doesn't do it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// It isn't a request for a connection, or none that we understand.
    Strange,
    /// It is an address, or a name that isn't known on the internet.
    NoName(String),
    NotEncrypted(String),
    NotListed(String),
    OtherPort(String, u16),
    /// The name leads nowhere.
    NotFound(String),
    /// It leads to this computer or into a network of its own.
    NotPublic(String),
    NoAnswer(String),
    /// Inside of the connection, another host is meant, or nobody can tell.
    OtherName(String),
    NoLocalPort(u16),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Strange => f.write_str("a request without a valid host was refused"),
            Self::NoName(host) => {
                write!(
                    f,
                    "{host} was refused, because it isn't a full name on the internet"
                )
            }
            Self::NotEncrypted(host) => {
                write!(f, "{host} was refused, because only HTTPS is allowed")
            }
            Self::NotListed(host) => write!(f, "{host} isn't on the list of allowed hosts"),
            Self::OtherPort(host, port) => {
                write!(f, "{host} was refused, because port {port} isn't allowed")
            }
            Self::NotFound(host) => write!(f, "{host} could not be found"),
            Self::NotPublic(host) => {
                write!(f, "{host} was refused, because it isn't on the internet")
            }
            Self::NoAnswer(host) => write!(f, "{host} could not be reached"),
            Self::OtherName(host) => {
                write!(
                    f,
                    "{host} was refused, because the connection didn't name it"
                )
            }
            Self::NoLocalPort(port) => {
                write!(f, "port {port} of this computer could not be reached")
            }
        }
    }
}

/// The host that this request asks for, if it is on the list. `head` is all of the
/// request up to the empty line.
pub(super) fn target(head: &[u8], hosts: &[String]) -> Result<String, Refusal> {
    let line = head.split(|byte| *byte == b'\r').next();
    let line = line.and_then(|line| std::str::from_utf8(line).ok());
    let words: Vec<_> = line.unwrap_or_default().split(' ').collect();
    let [method, place, version] = words[..] else {
        return Err(Refusal::Strange);
    };
    if !version.starts_with("HTTP/1.") {
        return Err(Refusal::Strange);
    }
    if method != "CONNECT" {
        let host = place.strip_prefix("http://").and_then(|rest| {
            let host = rest.split(['/', '?', '#', ':']).next()?;
            shown(host)
        });
        return Err(host.map_or(Refusal::Strange, Refusal::NotEncrypted));
    }
    let (host, port) = place.rsplit_once(':').ok_or(Refusal::Strange)?;
    let host = shown(host).ok_or(Refusal::Strange)?;
    let is_number = port.bytes().all(|byte| byte.is_ascii_digit());
    let port = port.parse().ok().filter(|_| is_number);
    let port = port.ok_or(Refusal::Strange)?;
    if !is_host(&host) {
        return Err(Refusal::NoName(host));
    }
    if !hosts.contains(&host) {
        return Err(Refusal::NotListed(host));
    }
    if port != HTTPS {
        return Err(Refusal::OtherPort(host, port));
    }
    Ok(host)
}

/// The host in lowercase, if it is safe to show and not too long.
fn shown(host: &str) -> Option<String> {
    let inner = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'));
    let host = inner.unwrap_or(host).to_ascii_lowercase();
    let is_safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-');
    ((1..=MOST_NAME).contains(&host.len()) && host.chars().all(is_safe)).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(line: &str) -> Result<String, Refusal> {
        let head = format!("{line}\r\nHost: ignored.example\r\n\r\n");
        target(head.as_bytes(), &["api.example.com".into()])
    }

    #[test]
    fn a_listed_host_is_taken() {
        for line in [
            "CONNECT api.example.com:443 HTTP/1.1",
            "CONNECT API.Example.com:443 HTTP/1.0",
        ] {
            assert_eq!(ask(line).as_deref(), Ok("api.example.com"), "{line}");
        }
    }

    #[test]
    fn only_exactly_the_listed_hosts_are_taken() {
        for host in [
            "example.com",
            "www.api.example.com",
            "api.example.com.evil.example",
            "evil-api.example.com",
        ] {
            let refused = ask(&format!("CONNECT {host}:443 HTTP/1.1"));
            assert_eq!(refused, Err(Refusal::NotListed(host.into())));
        }
    }

    #[test]
    fn only_the_port_of_encrypted_connections_is_taken() {
        for port in [22, 80, 8443] {
            let refused = ask(&format!("CONNECT api.example.com:{port} HTTP/1.1"));
            let expected = Refusal::OtherPort("api.example.com".into(), port);
            assert_eq!(refused, Err(expected));
        }
    }

    #[test]
    fn a_request_that_is_not_encrypted_is_refused_and_named() {
        for line in [
            "GET http://api.example.com/a?b HTTP/1.1",
            "POST http://api.example.com:80 HTTP/1.1",
        ] {
            let expected = Refusal::NotEncrypted("api.example.com".into());
            assert_eq!(ask(line), Err(expected), "{line}");
        }
    }

    /// Package servers of a company often have such a name.
    #[test]
    fn a_short_name_or_an_address_is_refused_and_named() {
        for host in [
            "nexus",
            "localhost",
            "127.0.0.1",
            "2130706433",
            "::1",
            "api.example.com.",
        ] {
            let place = if host.starts_with(':') {
                format!("[{host}]")
            } else {
                host.to_string()
            };
            let refused = ask(&format!("CONNECT {place}:443 HTTP/1.1"));
            assert_eq!(refused, Err(Refusal::NoName(host.into())), "{host}");
            assert!(Refusal::NoName(host.into()).to_string().starts_with(host));
        }
        // Not even if it is on the list.
        let refused = target(b"CONNECT nexus:443 HTTP/1.1\r\n\r\n", &["nexus".into()]);
        assert_eq!(refused, Err(Refusal::NoName("nexus".into())));
        let unencrypted = ask("GET http://nexus/a HTTP/1.1");
        assert_eq!(unencrypted, Err(Refusal::NotEncrypted("nexus".into())));
    }

    #[test]
    fn what_is_no_name_is_refused() {
        for line in [
            "",
            "CONNECT",
            "CONNECT api.example.com HTTP/1.1",
            "CONNECT api.example.com:443",
            "CONNECT api.example.com:+443 HTTP/1.1",
            "CONNECT api.example.com:443 HTTP/1.1 more",
            "CONNECT a@api.example.com:443 HTTP/1.1",
            &format!("CONNECT {}:443 HTTP/1.1", "a".repeat(300)),
            "CONNECT :443 HTTP/1.1",
            "CONNECT api.example.com\u{1b}[31m:443 HTTP/1.1",
            "GET / HTTP/1.1",
        ] {
            assert_eq!(ask(line), Err(Refusal::Strange), "{line:?}");
        }
        assert_eq!(target(b"\xff\xfe\r\n\r\n", &[]), Err(Refusal::Strange));
    }
}

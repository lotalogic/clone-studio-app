/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://https://lotalogic.com/#contact
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

//! Which network addresses the app may reach on the user's behalf: public
//! unicast addresses only, never the user's machine, local network or a
//! cloud metadata service. One rule for the assistant's `web_fetch` and
//! page view (cs-agent `web::ssrf` re-exports it) and for a media link
//! handed to yt-dlp (`media::link`).
//!
//! [`check_url`] judges a URL without a lookup (scheme, credentials, a
//! literal IP, names that never leave the machine); [`resolve_public`]
//! resolves a name and refuses it when any address is not public.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// Whether `ip` is a public unicast address a page may live at.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    let blocked = ip.is_unspecified()          // 0.0.0.0
        || o[0] == 0                            // 0.0.0.0/8 "this network"
        || ip.is_loopback()                     // 127.0.0.0/8
        || ip.is_private()                      // 10/8, 172.16/12, 192.168/16
        || ip.is_link_local()                   // 169.254/16, cloud metadata
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64/10 carrier-grade NAT
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0/24 protocol assignments
        || (o[0] == 192 && o[1] == 0 && o[2] == 2) // TEST-NET-1
        || (o[0] == 192 && o[1] == 88 && o[2] == 99) // 6to4 relay anycast
        || (o[0] == 198 && (o[1] & 0xfe) == 18) // 198.18/15 benchmarking
        || (o[0] == 198 && o[1] == 51 && o[2] == 100) // TEST-NET-2
        || (o[0] == 203 && o[1] == 0 && o[2] == 113) // TEST-NET-3
        || o[0] >= 224; // multicast 224/4, reserved 240/4, broadcast
    !blocked
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    // Addresses that carry an IPv4 one: judged by it.
    if let Some(v4) = embedded_v4(ip) {
        return is_public_v4(v4);
    }
    let blocked = ip.is_unspecified()          // ::
        || ip.is_loopback()                     // ::1
        || s[0..6] == [0, 0, 0, 0, 0, 0]        // ::/96 IPv4-compatible (deprecated)
        || (s[0] & 0xfe00) == 0xfc00            // fc00::/7 unique local (fd00:ec2::254 too)
        || (s[0] & 0xffc0) == 0xfe80            // fe80::/10 link-local
        || (s[0] & 0xffc0) == 0xfec0            // fec0::/10 site-local (deprecated)
        || (s[0] & 0xff00) == 0xff00            // ff00::/8 multicast
        || (s[0] == 0x2001 && s[1] == 0x0db8)   // documentation
        || (s[0] == 0x2001 && s[1] == 0)        // 2001::/32 Teredo (tunnels to anything)
        || (s[0] == 0x0100 && s[1..4] == [0, 0, 0]) // 100::/64 discard
        || (s[0] == 0x2001 && s[1] < 0x0200 && s[1] != 0); // 2001::/23 IETF special purpose
    !blocked
}

/// The IPv4 address inside an IPv4-mapped (`::ffff:a.b.c.d`), NAT64
/// (`64:ff9b::/96`) or 6to4 (`2002:abcd:efgh::/16`) address.
fn embedded_v4(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    let s = ip.segments();
    let v4 = |hi: u16, lo: u16| Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8);
    if s[0..5] == [0, 0, 0, 0, 0] && s[5] == 0xffff {
        return Some(v4(s[6], s[7]));
    }
    if s[0] == 0x0064 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        return Some(v4(s[6], s[7]));
    }
    if s[0] == 0x2002 {
        return Some(v4(s[1], s[2]));
    }
    None
}

/// Why a URL is refused before any connection.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UrlRefused {
    #[error("only http and https addresses can be fetched")]
    Scheme,
    #[error("the address has no host")]
    NoHost,
    #[error("addresses with a user name or password are not fetched")]
    Credentials,
    #[error(
        "this address is on the user's machine or local network, which the assistant may not reach"
    )]
    Private,
}

/// Checks a URL before a request (and before following a redirect):
/// scheme, credentials, and a literal IP host. Names are checked when
/// resolved ([`PublicResolver`]).
pub fn check_url(u: &url::Url) -> Result<(), UrlRefused> {
    if !matches!(u.scheme(), "http" | "https") {
        return Err(UrlRefused::Scheme);
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err(UrlRefused::Credentials);
    }
    match u.host() {
        None => Err(UrlRefused::NoHost),
        Some(url::Host::Ipv4(ip)) if !is_public(IpAddr::V4(ip)) => Err(UrlRefused::Private),
        Some(url::Host::Ipv6(ip)) if !is_public(IpAddr::V6(ip)) => Err(UrlRefused::Private),
        Some(url::Host::Domain(d)) => {
            let d = d.trim_end_matches('.').to_ascii_lowercase();
            // Names that never leave the machine or the local network.
            if d == "localhost"
                || d.ends_with(".localhost")
                || d.ends_with(".local")
                || d.ends_with(".internal")
                || d.ends_with(".home.arpa")
                || d.ends_with(".lan")
                || !d.contains('.')
            {
                Err(UrlRefused::Private)
            } else {
                Ok(())
            }
        }
        Some(_) => Ok(()),
    }
}

/// Keeps the public addresses of a resolution; none left is an error.
pub fn public_only(
    addrs: impl IntoIterator<Item = SocketAddr>,
) -> Result<Vec<SocketAddr>, UrlRefused> {
    let v: Vec<SocketAddr> = addrs.into_iter().filter(|a| is_public(a.ip())).collect();
    if v.is_empty() {
        Err(UrlRefused::Private)
    } else {
        Ok(v)
    }
}

/// How names are resolved by [`resolve_public`].
#[derive(Debug, Clone, Default, PartialEq)]
pub enum NameCheck {
    /// The system's resolver.
    #[default]
    System,
    /// Every name resolves to these addresses (tests: no network).
    Fixed(Vec<IpAddr>),
}

/// The longest a name's lookup may take before the link is refused.
pub const LOOKUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// Why [`resolve_public`] refused a host.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LookupRefused {
    #[error("{0}")]
    Refused(UrlRefused),
    /// The name did not resolve (offline, unknown name, timeout).
    #[error("the name could not be resolved: {0}")]
    Unresolved(String),
}

/// `u` checked by [`check_url`], then its name resolved: refused when it
/// resolves to nothing or when **any** of its addresses is not public (a
/// name with one private address among public ones is not trusted).
pub async fn resolve_public(u: &url::Url, how: &NameCheck) -> Result<(), LookupRefused> {
    check_url(u).map_err(LookupRefused::Refused)?;
    let Some(url::Host::Domain(host)) = u.host() else {
        // A literal address was judged by `check_url`.
        return Ok(());
    };
    let host = host.trim_end_matches('.').to_string();
    let found: Vec<IpAddr> = match how {
        NameCheck::Fixed(ips) => ips.clone(),
        NameCheck::System => {
            let lookup = tokio::net::lookup_host((host.as_str(), 443));
            match tokio::time::timeout(LOOKUP_TIMEOUT, lookup).await {
                Ok(Ok(addrs)) => addrs.map(|a| a.ip()).collect(),
                Ok(Err(e)) => return Err(LookupRefused::Unresolved(e.to_string())),
                Err(_) => return Err(LookupRefused::Unresolved("timed out".into())),
            }
        }
    };
    if found.is_empty() {
        return Err(LookupRefused::Unresolved("no address".into()));
    }
    if found.iter().any(|ip| !is_public(*ip)) {
        return Err(LookupRefused::Refused(UrlRefused::Private));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_and_local_names_are_refused_without_a_lookup() {
        let c = |s: &str| check_url(&url::Url::parse(s).unwrap());
        assert_eq!(c("https://media.example.org/watch?v=abc"), Ok(()));
        assert_eq!(c("https://192.168.1.10/a.mp3"), Err(UrlRefused::Private));
        assert_eq!(c("https://nas.local/a.mp3"), Err(UrlRefused::Private));
        assert_eq!(
            c("https://u:p@media.example.org/"),
            Err(UrlRefused::Credentials)
        );
        assert!(is_public("93.184.215.14".parse().unwrap()));
        assert!(!is_public("::ffff:10.0.0.1".parse().unwrap()));
        let a: SocketAddr = "10.0.0.1:0".parse().unwrap();
        assert_eq!(public_only([a]), Err(UrlRefused::Private));
    }

    #[tokio::test]
    async fn any_private_address_refuses_the_name() {
        let u = url::Url::parse("https://media.example.org/watch?v=abc").unwrap();
        let public: IpAddr = "93.184.215.14".parse().unwrap();
        let private: IpAddr = "10.1.2.3".parse().unwrap();
        assert_eq!(
            resolve_public(&u, &NameCheck::Fixed(vec![public])).await,
            Ok(())
        );
        assert_eq!(
            resolve_public(&u, &NameCheck::Fixed(vec![public, private])).await,
            Err(LookupRefused::Refused(UrlRefused::Private))
        );
        assert!(matches!(
            resolve_public(&u, &NameCheck::Fixed(vec![])).await,
            Err(LookupRefused::Unresolved(_))
        ));
        let local = url::Url::parse("https://127.0.0.1/a.mp3").unwrap();
        assert_eq!(
            resolve_public(&local, &NameCheck::Fixed(vec![public])).await,
            Err(LookupRefused::Refused(UrlRefused::Private))
        );
    }
}

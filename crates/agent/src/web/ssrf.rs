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

//! Which addresses `web_fetch` may connect to: public unicast addresses
//! only. The assistant must not reach the user's router or printer, the
//! app's own servers on 127.0.0.1 (the local API, the stage, the model
//! servers), other machines of the local network, or a cloud metadata
//! service (169.254.169.254, fd00:ec2::254).
//!
//! The rule is applied to the address actually connected to: names are
//! resolved once by [`PublicResolver`], which drops every non-public
//! address, and the HTTP client connects to what it returned (no second
//! lookup a DNS-rebinding server could answer differently). Literal IP
//! hosts never reach a resolver, so [`check_url`] checks them before every
//! request, redirects included.

// The address rules live in cs-engine, which checks a media link before
// yt-dlp runs with the same rules (`cs_engine::net_guard`).
pub use cs_engine::net_guard::{UrlRefused, check_url, is_public, public_only};

/// The HTTP client's resolver: the system's lookup, then [`public_only`].
/// The client connects to exactly the addresses returned.
#[derive(Debug, Default, Clone)]
pub struct PublicResolver;

impl reqwest::dns::Resolve for PublicResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let found = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let addrs = public_only(found).map_err(|e| {
                Box::new(std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))
                    as Box<dyn std::error::Error + Send + Sync>
            })?;
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, SocketAddr};

    #[test]
    fn address_table() {
        let blocked = [
            "0.0.0.0",
            "0.1.2.3",
            "127.0.0.1",
            "127.255.255.254",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "100.127.255.255",
            "192.0.0.8",
            "192.0.2.1",
            "198.18.0.1",
            "198.51.100.7",
            "203.0.113.9",
            "224.0.0.1",
            "239.255.255.250",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::127.0.0.1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:192.168.0.1",
            "64:ff9b::7f00:1",
            "64:ff9b::a9fe:a9fe",
            "2002:7f00:1::1",
            "2002:c0a8:101::1",
            "fc00::1",
            "fd00:ec2::254",
            "fe80::1",
            "fec0::1",
            "ff02::1",
            "2001:db8::1",
            "2001::1",
            "100::1",
        ];
        for a in blocked {
            let ip: IpAddr = a.parse().unwrap();
            assert!(!is_public(ip), "{a} must be blocked");
        }
        let public = [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.215.14",
            "172.32.0.1",
            "100.128.0.1",
            "192.169.0.1",
            "2606:4700:4700::1111",
            "2a00:1450:4007:80c::200e",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
            "2002:808:808::1",
        ];
        for a in public {
            let ip: IpAddr = a.parse().unwrap();
            assert!(is_public(ip), "{a} is public");
        }
    }

    #[test]
    fn urls() {
        let c = |s: &str| check_url(&url::Url::parse(s).unwrap());
        assert_eq!(c("https://example.org/a"), Ok(()));
        assert_eq!(c("http://93.184.215.14/"), Ok(()));
        assert_eq!(c("ftp://example.org/"), Err(UrlRefused::Scheme));
        assert_eq!(c("file:///etc/passwd"), Err(UrlRefused::Scheme));
        assert_eq!(c("https://u:p@example.org/"), Err(UrlRefused::Credentials));
        for private in [
            "http://127.0.0.1:47615/mcp",
            "http://[::1]:47616/stage/",
            "http://[::ffff:7f00:1]/",
            "http://169.254.169.254/latest/meta-data/",
            "http://192.168.1.1/",
            "http://localhost:8080/",
            "http://LOCALHOST./",
            "http://app.localhost/",
            "http://printer.local/",
            "http://metadata.google.internal/",
            "http://router/",
            "http://0x7f000001/",
            "http://2130706433/",
            "http://0177.0.0.1/",
        ] {
            assert_eq!(c(private), Err(UrlRefused::Private), "{private}");
        }
    }

    #[test]
    fn resolutions_keep_public_addresses_only() {
        let a = |s: &str| -> SocketAddr { format!("{s}:0").parse().unwrap() };
        assert_eq!(
            public_only([a("10.0.0.1"), a("93.184.215.14")]).unwrap(),
            [a("93.184.215.14")]
        );
        // A name that resolves to the machine itself (DNS rebinding, or a
        // record pointing at 127.0.0.1) yields nothing to connect to.
        assert_eq!(public_only([a("127.0.0.1")]), Err(UrlRefused::Private));
        assert_eq!(
            public_only(["[::1]:0".parse().unwrap()]),
            Err(UrlRefused::Private)
        );
    }

    #[tokio::test]
    async fn the_resolver_refuses_localhost() {
        use reqwest::dns::Resolve;
        let name: reqwest::dns::Name = "localhost".parse().unwrap();
        assert!(PublicResolver.resolve(name).await.is_err());
    }
}

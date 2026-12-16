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

//! Bot-authenticated setup. The browser's user session stays inside Discord.
use cs_server::workflows::settings::discord::{Owner, Room};
use reqwest::{
    Client,
    header::{AUTHORIZATION, HeaderMap, HeaderValue},
};
use serde_json::{Value, json};
use std::time::Duration;

const CONTENT: u64 = (1 << 18) | (1 << 19);
const LIMITED: u64 = (1 << 13) | (1 << 15) | (1 << 19);

pub struct Setup {
    client: Client,
    voice: bool,
    base: String,
}

fn snowflake(value: &Value) -> Option<&str> {
    let s = value.as_str()?;
    ((15..=20).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_digit())
        && s.parse::<u64>().ok()? > 0)
        .then_some(s)
}

fn personal(app: &Value) -> Option<Owner> {
    if !app["team"].is_null() {
        return None;
    }
    Some(Owner {
        app: snowflake(&app["id"])?.into(),
        id: snowflake(&app["owner"]["id"])?.into(),
        username: app["owner"]["username"].as_str()?.into(),
    })
}

impl Setup {
    pub fn new(token: &str, voice: bool) -> Option<Self> {
        let mut auth = HeaderValue::from_str(&format!("Bot {}", token.trim())).ok()?;
        auth.set_sensitive(true);
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, auth);
        let client = Client::builder()
            .default_headers(headers)
            .timeout(Duration::from_secs(6))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .ok()?;
        Some(Self {
            client,
            voice,
            base: super::discord::DEFAULT_API_BASE.into(),
        })
    }

    async fn get(&self, path: &str) -> Option<Value> {
        let response = self
            .client
            .get(format!("{}{path}", self.base))
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        response.json().await.ok()
    }

    pub async fn owner(&self) -> Option<Owner> {
        personal(&self.get("/applications/@me").await?)
    }

    fn invite(&self, app: &str) -> String {
        // View, send, embed, create public threads and post in threads.
        let permissions: u64 = (1 << 10)
            | (1 << 11)
            | (1 << 14)
            | (1 << 35)
            | (1 << 38)
            | if self.voice { 1 << 15 } else { 0 };
        format!(
            "https://discord.com/oauth2/authorize?client_id={app}&scope=bot&permissions={permissions}"
        )
    }

    /// Called only from the checked account confirmation. Preserve the other
    /// writable intent flags. Discord rejects read-only flags in a PATCH.
    pub async fn prepare(&self, owner: &Owner) -> Option<Option<String>> {
        let app = self.get("/applications/@me").await?;
        if personal(&app)?.ne(owner) {
            return None;
        }
        let flags = app["flags"].as_u64()?;
        let guilds = self.get("/users/@me/guilds").await?;
        let needs_install = guilds.as_array()?.is_empty();
        if flags & CONTENT == 0 {
            let response = self
                .client
                .patch(format!("{}/applications/@me", self.base))
                .json(&json!({"flags":(flags & LIMITED) | (1<<19)}))
                .send()
                .await
                .ok()?;
            if !response.status().is_success()
                || response.json::<Value>().await.ok()?["flags"].as_u64()? & CONTENT == 0
            {
                return None;
            }
        }
        Some(needs_install.then(|| self.invite(&owner.app)))
    }

    pub async fn rooms(&self, owner: &Owner) -> Option<Vec<Room>> {
        if self.owner().await?.ne(owner) {
            return None;
        }
        let guilds = self.get("/users/@me/guilds").await?;
        let mut rooms = vec![];
        for guild in guilds.as_array()? {
            let id = snowflake(&guild["id"])?;
            let name = guild["name"].as_str()?;
            let Some(channels) = self.get(&format!("/guilds/{id}/channels")).await else {
                continue;
            };
            for channel in channels.as_array()? {
                if channel["type"] == 0
                    && let Some(cid) = snowflake(&channel["id"])
                    && let Some(title) = channel["name"].as_str()
                {
                    rooms.push(Room {
                        id: cid.into(),
                        label: format!("{name} / #{title}"),
                    });
                }
            }
        }
        Some(rooms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, routing::get};
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };

    #[tokio::test]
    async fn owner_bound_setup_preserves_intents_and_lists_only_text_rooms() {
        let id = "1".repeat(18);
        let app = json!({"id":id,"owner":{"id":id,"username":"Alice"},"flags":(1<<13)|(1<<17)});
        let mut team = app.clone();
        team["team"] = json!({});
        assert!(personal(&team).is_none());
        let flags = Arc::new(AtomicU64::default());
        let writes = flags.clone();
        let routes = Router::new()
            .route(
                "/applications/@me",
                get(move || async move { app.to_string() }).patch(
                    move |bytes: axum::body::Bytes| async move {
                        let body: Value = serde_json::from_slice(&bytes).unwrap();
                        writes.store(body["flags"].as_u64().unwrap(), Ordering::SeqCst);
                        body.to_string()
                    },
                ),
            )
            .route(
                "/users/@me/guilds",
                get(move || async move { (json!([{"id":id,"name":"A"}])).to_string() }),
            )
            .route(
                &format!("/guilds/{}/channels", "1".repeat(18)),
                get(|| async {
                    (json!([
                {"type":0,"id":"2".repeat(18),"name":"a"},{"type":2,"id":"3".repeat(18),"name":"b"}
            ])).to_string()
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut api = Setup::new("fake", false).unwrap();
        api.base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        let mut owner = api.owner().await.unwrap();
        owner.id.clear();
        assert!(api.prepare(&owner).await.is_none());
        assert_eq!(flags.load(Ordering::SeqCst), 0);
        let owner = api.owner().await.unwrap();
        assert_eq!(api.prepare(&owner).await, Some(None));
        assert_eq!(flags.load(Ordering::SeqCst), (1 << 13) | (1 << 19));
        let rooms = api.rooms(&owner).await.unwrap();
        assert_eq!(rooms.len(), 1);
        assert_eq!(rooms[0].label, "A / #a");
        let bits = |api: &Setup| {
            api.invite(&owner.app)
                .rsplit('=')
                .next()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        };
        assert_eq!(
            bits(&api),
            (1 << 10) | (1 << 11) | (1 << 14) | (1 << 35) | (1 << 38)
        );
        api.voice = true;
        assert_ne!(bits(&api) & (1 << 15), 0);
        server.abort();
    }
}

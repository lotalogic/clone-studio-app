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

//! Wire format between the engine and the Python sidecar: JSON, one object
//! per line. Requests go to the sidecar's stdin; everything on its stdout is
//! a [`Message`]. Its stderr is free-form log text.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PROTOCOL_VERSION: u32 = 1;

/// Encodes `{"id": .., "op": .., ...params}` as one line (with `\n`).
pub fn encode_request(id: u64, op: &str, params: &Value) -> String {
    let mut obj = serde_json::Map::new();
    if let Value::Object(p) = params {
        for (k, v) in p {
            obj.insert(k.clone(), v.clone());
        }
    }
    obj.insert("id".into(), Value::from(id));
    obj.insert("op".into(), Value::from(op));
    let mut line = Value::Object(obj).to_string();
    line.push('\n');
    line
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    Hello {
        protocol: u32,
        #[serde(default)]
        pid: Option<u32>,
        #[serde(default)]
        python: Option<String>,
    },
    Progress {
        id: Option<u64>,
        stage: String,
        #[serde(default)]
        message: Option<String>,
    },
    Result {
        id: Option<u64>,
        #[serde(default)]
        result: Value,
    },
    Error {
        id: Option<u64>,
        kind: String,
        message: String,
    },
}

/// Parses one stdout line. `None` for blank lines; `Err` keeps the raw text
/// so it can be logged.
pub fn decode_line(line: &str) -> Option<Result<Message, String>> {
    let t = line.trim();
    if t.is_empty() {
        return None;
    }
    Some(serde_json::from_str(t).map_err(|e| format!("{e}: {t}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn encodes_requests_as_one_line() {
        let line = encode_request(7, "generate", &json!({"text": "a\nb", "num_step": 16}));
        assert!(line.ends_with('\n'));
        assert_eq!(
            line.matches('\n').count(),
            1,
            "embedded newline must be escaped"
        );
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(
            v,
            json!({"id": 7, "op": "generate", "text": "a\nb", "num_step": 16})
        );
        // id and op cannot be overridden by params.
        let v: Value =
            serde_json::from_str(&encode_request(1, "load", &json!({"id": 9, "op": "x"}))).unwrap();
        assert_eq!(v, json!({"id": 1, "op": "load"}));
    }

    #[test]
    fn decodes_messages() {
        assert_eq!(
            decode_line(r#"{"type":"hello","protocol":1,"pid":42,"python":"3.12.1"}"#),
            Some(Ok(Message::Hello {
                protocol: 1,
                pid: Some(42),
                python: Some("3.12.1".into())
            }))
        );
        assert_eq!(
            decode_line(r#"{"type":"progress","id":3,"stage":"generating","message":null}"#),
            Some(Ok(Message::Progress {
                id: Some(3),
                stage: "generating".into(),
                message: None
            }))
        );
        assert_eq!(
            decode_line(r#"{"type":"result","id":3,"result":{"duration_secs":1.5}}"#),
            Some(Ok(Message::Result {
                id: Some(3),
                result: json!({"duration_secs": 1.5})
            }))
        );
        assert_eq!(
            decode_line(r#"{"type":"error","id":null,"kind":"bad_request","message":"x"}"#),
            Some(Ok(Message::Error {
                id: None,
                kind: "bad_request".into(),
                message: "x".into()
            }))
        );
        assert_eq!(decode_line("   "), None);
        assert!(matches!(decode_line("Loading weights: 10%"), Some(Err(_))));
        assert!(matches!(decode_line(r#"{"type":"bogus"}"#), Some(Err(_))));
    }
}

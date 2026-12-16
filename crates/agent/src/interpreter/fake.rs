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

//! A deterministic backend: a table from utterance to answer, for the
//! tests and the evaluation harness's own check (`interpreter_eval
//! --backend fake`). It never calls a model.

use async_trait::async_trait;
use std::collections::HashMap;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use super::{Backend, BackendError, Prompt};

#[derive(Debug, Default, Clone)]
pub struct FakeBackend {
    /// The utterance (as the prompt carries it: a JSON string) → the
    /// model's text.
    answers: HashMap<String, String>,
    /// Waits this long before answering (the deadline's tests).
    pub delay: Duration,
}

impl FakeBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Answers `raw` to the utterance `utterance`.
    pub fn answer(mut self, utterance: &str, raw: &str) -> Self {
        self.answers
            .insert(serde_json::Value::from(utterance).to_string(), raw.into());
        self
    }

    pub fn insert(&mut self, utterance: &str, raw: &str) {
        self.answers
            .insert(serde_json::Value::from(utterance).to_string(), raw.into());
    }
}

#[async_trait]
impl Backend for FakeBackend {
    fn name(&self) -> String {
        "fake".into()
    }

    async fn interpret(
        &self,
        prompt: &Prompt,
        _cancel: &CancellationToken,
    ) -> Result<String, BackendError> {
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        // The utterance is the request's last JSON string.
        self.answers
            .iter()
            .filter(|(u, _)| prompt.user.ends_with(u.as_str()))
            .max_by_key(|(u, _)| u.len())
            .map(|(_, a)| a.clone())
            .ok_or_else(|| BackendError::Unavailable("no answer in the table".into()))
    }
}

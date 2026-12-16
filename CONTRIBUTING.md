# Contributing to Clone Studio

Thank you for contributing to Clone Studio.

## Dual Licence & Contributor License Agreement (CLA)

Clone Studio's own code is dual-licensed under the **GNU Affero General Public
License version 3** (`LICENSE`) and a **commercial licence** (`COMMERCIAL.md`).

Before your pull request can be merged, you must sign the [Contributor License
Agreement](CLA.md) so the copyright holder can distribute your contribution
under both licences. A Git `Signed-off-by` trailer (DCO) alone is not enough.

When you open a pull request on GitHub, an automated check will prompt you to
post the following comment once you have read `CLA.md`:

```text
I have read the CLA Document and I hereby sign the CLA
```

You only need to sign once per CLA version.

## Rules for Code Contributions

See `AGENTS.md` for the full architecture and engineering rules. In short:

- **Licence header**: every Rust and TypeScript file must start with the same
  dual-licence header (`SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial`).
- **Dependencies**: any dependency linked into the app must stay compatible
  with both `AGPL-3.0-only` and a commercial licence (no GPL or AGPL libraries;
  MIT, Apache-2.0, BSD, ISC, and MPL-2.0 are fine).
- **No private data**: never commit real personal names, emails, phone numbers,
  local machine paths, or conversation transcripts (enforced by tests in
  `cs-lang`).
- **Language files**: user-facing strings live in `crates/lang/`, not hardcoded
  in Rust or TypeScript.

## Checks to Run Before Opening a PR

```sh
npm run build
npm run i18n:check
cargo test --workspace
cargo clippy --workspace --all-targets
```

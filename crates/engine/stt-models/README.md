# Speech-to-text catalogue data

`recommended.toml`: for each of the twelve interface languages, an ordered
list of one to four speech-to-text model ids of the registry
(`src/stt/registry.rs`), each with `why` (English, for maintainers) and
`source` (the upstream card or page the fact comes from). Compiled in
(`stt::recommended`), checked by its tests: every id exists, every model
covers the language, one to four per language, `why` and `source` set.

Rules: facts from the upstream cards only (the languages a model lists,
whether it was fine-tuned for one, its size), never an accuracy or speed
claim the app did not measure. A model that does not list a language is
never recommended for it. The family order is Nemotron 3.5 ASR Streaming
0.6B Q8_0 (the default, first wherever its 32 production locales cover the
language), then Qwen3-ASR 0.6B Q8_0, then Parakeet TDT 0.6B v3 Q8_0 where
it covers the language, then Whisper (a language fine-tune present in the
registry such as French large-v3, else large-v3-turbo). Models that fit a
16 GB machine first. A model whose entry declares a caution (Voxtral:
`may-answer`, it can reply to a short command instead of transcribing it,
measured 2026-11-28) is not recommended.

Not yet: a user override under the data root.

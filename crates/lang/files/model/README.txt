Clone Studio's texts for the assistant's model: what tools say they do,
what their results explain, the guidance and refusals the model reads.

They are English for every language, on purpose: they are rules for the
model, never shown to you, and the model answers in your language by the
prompt's own line.

Copy a file from the app's source (crates/lang/files/model/<domain>.toml)
here, keep only the keys you change, and edit them. Keep every {{name}} of
the shipped text: a file with an unknown key or different placeholders is
ignored (one log line). Changes apply within a few seconds.

These texts only steer the model. Nothing written here can let it do what
the code forbids: consent, approvals, deletions, installs and settings are
checked in code.

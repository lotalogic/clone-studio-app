# cs-lang: the words of every language

Clone Studio's code contains no word of a human language. It handles
*concepts* ("cancel", "the second one", "a microphone") and *text keys*
("the summary of the audio devices"); the words are in these files, one
folder per language:

```
files/en/language.toml      the language: name, prompt pack, matching, numbers
files/en/clone_voice.toml   one file per screen, flow or tool ("domain")
files/fr/clone_voice.toml   the same keys in French
```

English is the reference: its files define the keys. Any other language
may lack a key: English is used for it. French and English must be
complete (the tests fail otherwise).

You do not need to program to translate. Open the English file and the
file of your language side by side and write the same keys.

## A domain file

```toml
# The audio inputs and outputs.

[texts]
input = "Entrée"
in_use = "{{kind}} : {{device}}."
[texts.other_inputs]          # plural forms, chosen by the count
one = "Une autre entrée disponible."
other = "{{count}} autres entrées disponibles."

[lexicon]
default = ["défaut", "système", "par"]
previous = ["ancien", "ancienne", "précédent", "précédente", "avant"]

[patterns]
name = ["je m'appelle {name}", "mon nom est {name}", "{_} c'est {name}"]
```

- **`[texts]`**: what the app shows or says. `{{name}}` is a value the app
  fills in (a device's name, a count): keep the same names, move them where
  your language needs them. A table of `zero`, `one`, `two`, `few`,
  `many`, `other` is a text with plural forms; write the categories your
  language uses (CLDR: Arabic all six, Hebrew `one` `two` `other`, Chinese,
  Japanese and Korean `other` only, the others `one` and `other`; `other`
  is always needed). `{{n}}` is the count in digits.
- **`[lexicon]`**: every way a speaker says a concept, as speech to text
  writes it. Case, accents and punctuation never count ("Écoute !" is
  "ecoute"). A phrase of several words matches those words in that order.
  Recognition accepts your language's forms and English's.
- **`[patterns]`**: phrases with slots. `{name}` takes one word or more (as
  said, with its case and accents), `{_}` any words or none. The first
  phrase that fits the whole utterance wins.

## `language.toml`

Besides the name and the assistant's prompt pack (`[prompt]`,
`[examples]`, `[phrases]`):

```toml
[matching]
prefixes = ["و", "ال", "وال", "بال"]   # stuck before a word (Arabic, Hebrew)
suffixes = ["을", "를", "은", "는"]     # stuck after a word (Korean)

[numbers]
decimal = ","                 # 2,5
and = ["et"]                  # vingt et un
inner_and = ["und"]           # einundzwanzig: units, joiner, tens in one word
ten = ["十"]                  # 二十一: ten as a multiplier
half = ["demi", "demie"]
last = ["dernier", "dernière"]
[numbers.words]               # value = its spoken forms; the first is said
1 = ["un", "une"]
80 = ["quatre-vingts", "quatre-vingt"]
[numbers.ordinals]
2 = ["deuxième", "second", "seconde", "2e"]
```

Digits always work. Tens followed by units ("vingt-deux") need no entry.
Chinese and Japanese characters are compared one by one: write forms as
people write them, without spaces.

## Checking your work

```sh
cargo run -p cs-lang --example check -- crates/lang/files it      # errors, and what Italian lacks
LIST_MISSING=1 cargo run -p cs-lang --example check -- crates/lang/files it
cargo test -p cs-agent --test recognition                          # the recognition tables
```

`tests/recognition/<code>.toml` lists what a language must recognise and
must not (cancel, sleep and wake with the assistant's name, stop,
ordinals, numbers, device kinds, concepts, patterns): add your
utterances there.

## Correcting a word without rebuilding

Put a file in the user's language folder, `<data root>/lang/` (Assistant →
Settings → Languages shows where and opens it): `lang/fr/voice.toml` with
only the keys you change, or `lang/fr.toml` for `[matching]` and
`[numbers]`. A key there replaces the shipped one; a concept's list
replaces the shipped list. The prompt (`[prompt]`, `[examples]`) and the
rules are never read from there. A file that does not parse or check is
ignored (the settings say why). In debug builds, `CLONE_STUDIO_PROMPTS_DIR`
with a `lang/` folder laid out as `files/` replaces whole files, prompt
included.

## For programmers

- Keys are constants generated from the English files: `tr!(lang,
  audio_devices::IN_USE, kind = label, device = name)`, `trn!(lang,
  audio_devices::OTHER_INPUTS, n, count = spelled)`, a concept
  `cs_lang::lex::voice::CANCEL`, a pattern `cs_lang::pat::owner_voice::NAME`.
  A key the English file lacks does not compile.
- `cs_lang::lexicon(lang)`: `is`, `has`, `find`, `word`, `any_word`,
  `strip_start`, `strip_end`, `number`, `number_at`, `ordinal`,
  `ordinal_at`, `is_last`, `half_at`, `pattern`. `cs_lang::universal()`:
  every language at once, for what does not depend on the language spoken
  (polite words at the ends, what speech to text invents on silence, a
  site's own buttons).
- `cs_lang::fold`, `tokens`: the one normalisation.
- Adding a language: a folder here, its code in `CODES` (`src/lib.rs`).

## Texts for the model (`files/model/`)

What the app writes for the assistant's model (tool descriptions, argument
help, tool-result guidance, refusals) is in `files/model/<domain>.toml`,
`[texts]` only, **English for every language**: these are rules for the
model, never shown to the user, and they are not translated. Keys are typed
(`cs_lang::model::tools::...`) and `mt!(tools::KEY, name = value)` fails to
compile when the values are not exactly the template's `{{placeholders}}`.
The user's `lang/model/<domain>.toml` (and `CLONE_STUDIO_PROMPTS_DIR/lang/model/`
in debug builds) may replace keys without a rebuild; they only steer the
model, safety is enforced in code.

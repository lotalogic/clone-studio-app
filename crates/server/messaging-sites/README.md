# Messaging sites

One file per messaging site the app can send to, `<id>.toml`, compiled in
(`cs_server::messaging_sites`). WhatsApp and Discord ship here. Discord is
covered by synthetic page fixtures and fake hosts, not an authenticated
session; see `docs/decisions/messaging.md` for the verification limits.
Other example descriptors stay in `untested/`, which is not loaded. A
service named that no descriptor describes is refused
in the user's language, never replaced by another site. A user's file with the same id under
`<data root>/messaging-sites/<id>.toml` replaces it, and a new id adds a
site; a file that does not parse or check is ignored with one log line. The folder is listed in Artifacts
(`messaging-sites`) once it exists.

```toml
id = "example"                 # lower case, letters, digits and dashes
name = "Example Chat"          # as the site calls itself, shown
hosts = ["chat.example.org"]   # the page's host when it is this site
open = "https://chat.example.org/"   # where it is opened (https)
said = ["example chat"]        # how its name is said, any language
[said_in]                      # optional, per language code
ja = ["エグザンプル"]

[send]                         # the forms a send takes, per content kind
audio = ["voice_message", "document"]   # the first is offered first
other = ["document"]           # anything that is not audio

[delete]                       # optional: deleting the user's own message
menu = ["Message menu"]        # the control hovering a message reveals
item = ["Delete"]              # the menu's item that deletes
everyone = ["Delete for everyone"]   # the confirmation's button (never "for me")
cancel = ["Cancel"]            # closes the confirmation without deleting

[own]                          # optional: a page that draws no sides
revealed = ["Edit"]            # revealed by hovering the user's own messages only
kinds = ["text"]               # the kinds it shows on (all when not given)
```

Send forms are generic gestures in code, never a site's own: a
`voice_message` is recorded through the page's own recorder with the
app's virtual microphone; a `document` is attached as a file (dropped on
the composer, pasted, or set on the page's file input, then the preview's
send pressed). When a kind has more than one form and the user did not say
which ("as a document", "as a voice message"), it is asked once, in the
descriptor's order; the confirmation then has the one button of the form
chosen. A document goes as it is (64 MB at most).

Deleting (`delete_sent_message`) is generic too: the last message on the
user's side of the open discussion is hovered, the control named as in
`menu` pressed, the item named as in `item` chosen, then the button named
as in `everyone`, only after the user's click on the app's confirmation.
Labels are compared whole (case and accents aside), in every interface
language the site was seen in. A site without `[delete]` does not delete:
the request is refused, naming the site.

Whose message it is comes from the page's sides (the user's on the right).
A site that draws every message on the same side (Discord) declares
`[own]`: the app hovers a message (nothing pressed) and reads what the
hover revealed; a control named as in `revealed` makes it the user's, and
teaches the name the user's messages are shown under, by which the others
are then told without hovering. On a kind not listed in `kinds`, a hover
without the control tells nothing (Discord shows no edit on a voice note).
A message that cannot be told is answered by the discussion watch as no
one's and is never deleted (`crate::own_messages`).

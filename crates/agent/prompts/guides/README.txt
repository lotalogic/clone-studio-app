Clone Studio: your task guides
==============================

Each .md file in this folder tells the assistant how to do a task on a site
(the order of steps), in plain words. Edit, add or delete files freely: the
change applies to your next request, without restarting the app.

A guide only steers the assistant. What the app enforces stays enforced
whatever a guide says: consent and approvals need your click, user-only
settings stay yours, a voice message is sent only after you confirm, the
assistant never types into password, code or card fields, and it never
opens addresses on this computer or your local network. The assistant
cannot create or change these files, and nothing from a web page becomes a
guide. If your assistant runs on a hosted service (Claude, ChatGPT, Gemini,
a custom endpoint), the text of a guide is sent to it when the guide is used.

Format: TOML between two +++ lines, then the text.

    +++
    id = "messaging-voice-note"      # letters, digits, - and _
    title = "Voice messages on a messaging site"
    hosts = ["web.whatsapp.com", "*.telegram.org"]   # the page shown is one of these
    when = ["voice message", "vocal", "whatsapp"]    # or your words contain one of these
    tools = ["open_page", "control_page"]            # optional, for you
    enabled = true                                   # optional, false turns it off
    +++
    1. open_page the site. If it asks to sign in, say so and stop.
    2. control_page open_item with the person's name.
    ...

At least one of hosts or when is needed. A guide is used only when the page
shown is on one of its hosts (exact, or *. for any subdomain), or when your
words contain one of its when phrases (case and accents aside).

Built-in guides ship with the app; a file here with the same id replaces the
built-in one (Assistant > Settings > Guides lists them, with their ids).
Limits: 1,500 characters of text per guide (longer is cut), 3,000 in all per
request (later guides are left out). A file that does not parse is skipped
and shown as invalid in the settings.

+++
id = "messaging-voice-note"
title = "Voice messages on a messaging site"
hosts = ["web.whatsapp.com", "web.telegram.org", "*.messenger.com", "www.facebook.com"]
when = ["voice message", "voice note", "vocal", "message vocal", "note vocale", "envoie un vocal", "send a voice message", "whatsapp", "telegram", "messenger"]
tools = ["open_page", "control_page", "clone_voice", "send_voice_message"]
+++
You can both take a voice from a voice message and send voice messages spoken in the user's voices.
Send a voice message ("send Alice a voice message with the voice of Alice saying …"): one call, workflow_start {"name": "send_voice_message", "args": {"to": "<recipient as said>", "voice": "<voice as said>", "text": "<their words>"}} (each only if said). The app takes the open discussion when the name fits it, else opens or asks it, finds the record button and asks what is missing; the user confirms on screen. "With the voice of X" names one of the user's voices: it is no clone request, never clone_voice (the app offers to clone it when none is named so). Never say you cannot send one.
Clone a voice from a voice message ("clone Alice's voice from WhatsApp"): one call, workflow_start {"name": "clone_voice", "args": {"site": "<site as said>", "person": "<person as said>"}} (person only if named in this request; never an earlier name). The app opens the site itself (shown or not), waits for the sign-in, opens that person's discussion (or asks which), picks up to three notes and the user chooses. Do not open the page, inspect or download the notes yourself. "Un autre vocal" later is the app's too. None found: say so; never join short ones. Never request_voice_clone with a path. Never ask about authorisation yourself.

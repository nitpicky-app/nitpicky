// ui-strings.json for the content script: a page script can't read a file at load, so this is its copy (rules.js does the same).
// The one source of the card and button wording is ui-strings.json; desktop/app/tests/card.test.mjs fails when the two differ.
globalThis.NitpickyStrings = {
  "card": {
    "label": "Suggestion",
    "types": {
      "grammar": "Grammar",
      "spelling": "Spelling",
      "punctuation": "Punctuation",
      "clarity": "Clarity",
      "maybe": "Maybe"
    },
    "position": "{n} of {total}",
    "changeTo": "change to",
    "remove": "(remove)",
    "accept": "Accept",
    "dismiss": "Dismiss",
    "addWord": "Add to dictionary",
    "next": "Next",
    "tip": "Tip",
    "report": "Report as wrong",
    "reportTitle": "Report this suggestion",
    "reportShould": "What should it say? (optional)",
    "reportSends": "Sends this sentence and the suggestion. Emails, links and numbers are hidden. We can't reply.",
    "reportSend": "Send report",
    "reportCancel": "Cancel",
    "reportDone": "Done",
    "reportSent": "Sent. Thank you.",
    "reportFailed": "Couldn't send. Check your connection and try again.",
    "reportCant": "This one can't be sent, because the words are part of an email address or a link.",
    "copy": "Copy",
    "neverBox": "Never check this box",
    "neverBoxMaybe": "This box has no id, name or label, so this may not stick if the page changes.",
    "neverBoxNone": "Nitpicky can't tell this box from the other boxes on this page, so it can't turn off just this one. Turn the site off in Settings instead.",
    "neverBoxDone": "Nitpicky won't check this box. You can undo this in Settings."
  },
  "selection": {
    "rewrite": "Rewrite",
    "sources": "Find sources",
    "read": "Read aloud"
  },
  "word": {
    "synonyms": "Synonyms",
    "antonyms": "Opposites",
    "also": "also listed",
    "general": "a more general word",
    "source": "Wiktionary",
    "hear": "Hear {word}",
    "hearTitle": "Hear it",
    "close": "Close",
    "looking": "Looking up \"{word}\".",
    "offline": "Couldn't reach the dictionary. Check your connection and try again.",
    "none": "No dictionary entry for \"{word}\".",
    "back": "Back to {word}",
    "replace": "Replace with \"{word}\"",
    "credit": " (CC BY-SA 4.0) and Open English WordNet (CC BY 4.0)."
  },
  "extras": {
    "wordLookup": {
      "label": "Word lookup",
      "help": "Double-click a word for its meaning, synonyms and more. Sends only the words you look up or click in the card, and their base forms, to Wiktionary."
    },
    "citations": {
      "label": "Find sources",
      "help": "Sends the text you select to Crossref, and only when you click Find sources."
    },
    "readAloud": {
      "label": "Read aloud",
      "help": "Reads selected text on your computer. Nothing you read leaves it. The first use downloads the voice."
    },
    "voice": {
      "label": "Voice"
    }
  },
  "dictation": {
    "label": "Dictation",
    "mic": "Dictate",
    "stop": "Stop dictation",
    "listening": "Listening…",
    "slow": "Too slow to show your words live. The text comes when you stop.",
    "writing": "Writing…",
    "nothing": "Didn't hear anything.",
    "copied": "Copied. Paste it where you want it.",
    "kept": "Kept as typed.",
    "keptCopied": "Kept as typed. The cleaned text is on the clipboard.",
    "silent": "Dictation stopped answering. Try again.",
    "usingDesktop": "Using the desktop app's dictation ({model})",
    "privacy": "Dictation runs on your computer; your voice is never sent or saved.",
    "undo": "Undo",
    "undone": "Undone",
    "undoFailed": "Couldn't undo: the text has changed.",
    "nothingToUndo": "Nothing to undo",
    "undoHint": "Undo, or press Ctrl+Shift+Z.",
    "layout": {
      "label": "Lay out emails",
      "auto": "Automatic",
      "always": "Always",
      "off": "Off"
    },
    "levels": {
      "b": "Clean up, keep my words",
      "a": "Exactly as I said it"
    },
    "fixes": {
      "label": "Grammar fixes",
      "auto": "Fix them for me",
      "suggest": "Show them as suggestions"
    },
    "live": {
      "bar": "In the bar",
      "type": "Type them into the app"
    }
  }
};

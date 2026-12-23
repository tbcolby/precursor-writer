# Writer

A writing suite for [Precursor](https://precursor.dev): a markdown editor for documents, a journal with one entry per day, and a forward-only typewriter mode. Everything is stored in the PDDB, which encrypts it on the device. Nothing leaves the device unless you export it.

Status: builds at the toolkit's xous-core anchor, clippy-clean, host tests pass (`cd core && cargo test`). Used on real Xous in an emulator, with documents of 30 and 62 KB written by the version before. **Not tested on a real device.** Screenshots in `screenshots/` are from version 0.2 and show the old layout.

## Features

- **Documents**: create, open, rename, delete (asks first). Soft-wrapped editing in a monospace font so the caret sits where the text is. Optional line numbers. Word count in the status line. Emoji, accents and CJK can be typed and edited; the cursor never lands inside a multi-byte character.
- **Long documents**: a key press costs the same in a long text as in a short one. Typing into 62 KB took 600 ms of processor time a key in 0.4 and takes 35 ms now (counted at the device's 100 MHz in an emulator; a real device is slower).
- **It saves by itself** when you pause for a few seconds (longer for long texts, which take longer to save), so a flat battery costs a sentence at most. "Back to how it was" (F1 `b`) takes back everything since you opened the text.
- **Just the page** (F1 `w`, or settings): nothing on the screen but your words.
- **Two weeks of words** on the home screen, a bar a day, whatever you wrote them in, and how many days in a row. Up to 400 days are kept. Words you take out again come off the day.
- **Search all documents** for a word, and open one at the line that has it.
- **Undo and redo**, a word at a time, for as long as the document is open.
- **Find and replace**, one by one or all at once, in documents and journal entries. Replacing all is one step to undo.
- **Go to a heading** from a list of the document's headings, its top and its end.
- **Word goal** (settings): a bar fills up as you write, and the home screen says how far today's entry is.
- **Preview**: headings, lists, block quotes, fenced code blocks and horizontal rules rendered line by line; `**bold**`, `__bold__`, backticks and `[links](url)` are shown as plain text. Opens where the cursor is. Turn pages, and F2 puts the cursor where you were reading: the quick way through a long text.
- **Journal**: one entry per day from the device clock. Previous / next day and today from the menu; switching days saves first. Search across all entries (case-insensitive, newest first, up to 50 matching lines); Enter opens a result. Clearing an entry deletes it. If the clock isn't set the journal won't open (0.2 filed entries under 1970-01-01).
- **Typewriter**: append only, no backspace, no cursor movement. The session is kept as a draft when you leave or the app loses focus, and resumes next time. The summary shows words, characters and lines and lets you save it as a document ("Freewrite", "Freewrite 2", …), discard it (asks first) or keep the draft.
- **Export** from the editor menu:
  - **TCP**: the device listens on port 7879 and shows a one-time six-digit code. Send the code first: `echo 123456 | nc <device-ip> 7879 > doc.md`. Three wrong codes or two minutes without a client end the export; F4 cancels. The text travels unencrypted on your local network. The code comes from the TRNG; if the TRNG fails, there is no export.
  - **USB keyboard**: types the document on the connected computer through the USB HID autotype API. Characters a USB keyboard can't type are counted first and you're asked before they're dropped.
- **Settings**: saving by itself (on by default), line numbers, a word goal, and which home item is selected at start.

## Keys

The device has no Escape key, and `∴` opens the system menu without reaching the app. Commands are on F-keys.

| Key | Action |
|---|---|
| F1 | Menu for the current screen (Up/Down and Enter, or the letter beside an item: F1 `u` undoes, F1 `f` finds; F1, F4 or Backspace closes it) |
| F2 | Preview on/off (editor, journal) |
| F3 | Save (editor, journal, preview) |
| F4 | Back. If saving by itself is off, the editor asks about unsaved changes: `y` save, `n` discard, F4 cancel |
| Backspace | Delete on text screens; back on lists, settings and help |
| Arrows | Move the cursor (editing) / choose (lists) / scroll (preview: ←→ page) |
| Enter | New line (editing) / open or choose (lists) |

| Screen | Key | Action |
|---|---|---|
| Home | Enter | Documents, Journal, Typewriter, Settings, Help |
| | F4 / Backspace | Leave the app (it keeps running; unsaved work is autosaved if enabled) |
| Documents | `n` / `/` or `s` / `d` | New document / search them all / delete selected (asks) |
| Editor menu | `s p x m d n u r f h ?` | Save, Preview, Export, Rename, Delete document, New document, Undo, Redo, Find and replace, Go to a heading, Help |
| | `b` / `w` | Back to how it was / just the page |
| | `g` / `e` | After a search: find next / replace this one |
| Find and replace | type, ↑ ↓ | The text to find, and what to put in its place |
| | Enter / F3 | Go to the next match / replace all |
| Journal menu | `s [ ] t / p u r f ?` | Save, Previous day, Next day, Today, Search all days, Preview, Undo, Redo, Find and replace, Help |
| Search | type, Enter | Search; Enter again opens the selected result. F4 back |
| Typewriter | F4 | Finish and show the summary |
| Summary | Enter or `s` / `d` / `k` / F4 | Save as document / discard (asks) / keep draft and go home / keep typing |
| Rename | type, Enter | Rename (an existing name is refused). F4 cancel |
| Confirm | `y` / `n` / F4 | Yes / No / Cancel. Enter also saves, but never deletes or discards |

## Storage

| PDDB dictionary | Key | Contents |
|---|---|---|
| `writer.docs` | `_index` | JSON: `version`, document names |
| `writer.docs` | `doc_<name>` | JSON: `version`, title, content |
| `writer.journal` | `_index` | JSON: `version`, dates with an entry |
| `writer.journal` | `YYYY-MM-DD` | JSON: `version`, text |
| `writer.settings` | `config` | JSON: `version`, default mode, autosave, line numbers, word goal, just the page |
| `writer.settings` | `days` | JSON: `version`, words written per day |
| `writer.settings` | `typewriter_draft` | JSON: `version`, text |

- Every write goes through `precursor-appkit`'s `Store`, which writes the new version next to the old one first: a power cut halfway leaves one of the two.
- Saves happen after a pause, on F3, on leaving a screen and on focus loss, only when something changed. A failed save says "Not saved", keeps the changes marked unsaved and is tried again.
- 0.2 binary records (documents, index, settings) and raw-text journal entries still load and are rewritten as JSON the next time they're saved. A record written by a newer version, isn't opened or overwritten. A damaged document, entry or draft opens with whatever text can still be read. The lists of documents and days come from the records themselves, so a damaged `_index` only loses their order.
- Data is reloaded when a PDDB basis is locked or unlocked. A document with unsaved edits stays open and the status line says so.
- The home screen shows how many documents there are, whether today is written and whether a draft is waiting.
- Names: up to 40 characters, no control characters.

## Limitations

- Not tested on a real device.
- Turning a page of the preview takes about three quarters of a second: that is how long Xous needs to measure and draw a page of text.
- Saving takes about 2 s for 30 KB. Keys pressed meanwhile arrive afterwards.
- Inline markdown is stripped, not styled (one font per line).
- No selection, copy or paste, no Home/End keys. Undo reaches back through about 128 KB of changes and is forgotten when the document is closed.
- Journal dates come from the local time setting; there is no time-zone handling beyond that.
- TCP export is plaintext; use it only on a network you trust, or use USB autotype.

## Layout

```
core/            writer-core: pure logic, no Xous deps, host-tested
  buffer.rs      UTF-8-safe text buffer
  wrap.rs        soft wrap and cursor placement
  markdown.rs    line classification and preview model
  library.rs     versioned records over a key-value trait
  app.rs         screen state machine (F-key commands)
  export.rs      one-time code and handshake check
  tests.rs       key-sequence tests for every screen
src/
  main.rs        GAM registration and message loop (precursor-appkit)
  app.rs         PDDB-backed store, clock, exports
  export.rs      TCP export thread, USB autotype
  ui.rs          drawing
```

## Building

Integrate into xous-core with the toolkit, which adds the workspace member and merges `manifest-fragment.json` into `apps/manifest.json`:

```bash
cd xous-dev-toolkit
bin/integrate --grade /path/to/precursor-writer
cargo xtask renode-image writer      # from xous-core
```

Host tests: `cd core && cargo test`.

## Changelog

### v0.5.0

- Typing in a long document no longer slows down with its length.
- Saves by itself when you pause. Search across documents. Just the page. Two weeks of words. Back to how it was.
- The document written in last is on top of the list. The preview opens at the cursor and leaves you where you read.
- Cancelling a TCP export needs no network, and the port is free again at once.

### v0.3.0

- F-key commands replace the Esc-prefix commands (the device has no Esc key).
- UTF-8-safe cursor; monospace editing with a correct caret; soft wrap.
- Saves through appkit `Store` (no stale tails), versioned JSON records, save errors shown.
- Deletes and discards ask first; rename can't overwrite another document.
- Preview scrolls the whole document; fenced code blocks handled.
- Journal refuses to open with the clock unset; search finds words starting with `q`.
- Typewriter draft survives leaving the app; arrow keys no longer type glyphs.
- TCP export requires a one-time code and no longer blocks the app.
- Built on `precursor-appkit` (framebuffer canvas, focus handling, basis reloads).

### v0.2.0

- USB autotype, settings persistence, line numbers, rename, journal weekday and search navigation.

### v0.1.0

- Editor, Journal and Typewriter modes.

## Author

Made by Tyler Colby, [Colby's Data Movers, LLC](https://colbysdatamovers.com). Issues: [GitHub](https://github.com/tbcolby/precursor-writer/issues).

## License

Apache License, Version 2.0. See [LICENSE](LICENSE).

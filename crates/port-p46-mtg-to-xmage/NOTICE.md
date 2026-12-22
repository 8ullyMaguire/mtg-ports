# NOTICE — port-p46-mtg-to-xmage

Clean-room behaviour port of **thebear132/MTG-To-XMage** (no upstream licence file; behaviour
study only) for the `mtg-ports` workspace.

- No upstream code, fixture, HTML page, deck listing or asset is copied. Every file under
  `fixtures/` (Moxfield/MTGGoldfish/Archidekt/TappedOut user lists and deck pages) is authored for
  this port and embedded in the binary; hashes are reported by `provenance` and `/healthz`.
- No network access: the port never scrapes Moxfield, MTGGoldfish, Archidekt or TappedOut and has
  no HTTP client dependency. Decks come only from the embedded authored fixtures or from
  user-supplied public-deck payloads (`import-deck` / `/api/import-deck`), and every fetch/import
  is recorded in `<data-dir>/provenance.jsonl`.
- No Python runtime: the upstream Python/batchflow tool is reimplemented as one Rust binary
  (CLI, legacy single-dash flags, HTTP `serve`, embedded UI, SQLite state).
- Licence: GPL-3.0-only for this port (workspace default); upstream attribution recorded above
  and in `ATTRIBUTION` in the binary.

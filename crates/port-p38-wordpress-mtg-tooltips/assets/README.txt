Static assets for mtg-ports are embedded at compile time via rust-embed.

This crate's assets:
- index.html: standalone playground shell
- app.js: playground renderer + fixture examples loader
- tooltip.js: local tooltip hover/click bundle (replaces external deckbox.org tooltip.js)
- wp_deckbox_mtg.css: parity styles for .mtg_deck / .deckbox_link / local tooltip
- app.css: page shell theme

No CDN or runtime asset directory is required.

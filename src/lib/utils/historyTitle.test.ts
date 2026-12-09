import assert from "node:assert/strict";
import { importedTitle } from "./historyTitle";

// Recorded entries get Rust's "%B %e, %Y - %l:%M%p" title: not shown.
assert.equal(importedTitle("December  9, 2026 - 10:30AM"), null);
assert.equal(importedTitle("November 19, 2026 -  9:05PM"), null);
assert.equal(importedTitle("Recording 1765000000"), null);
// Imported files are titled after the file: shown.
assert.equal(importedTitle("Reunión Q4"), "Reunión Q4");
assert.equal(importedTitle("  notas voz  "), "notas voz");
assert.equal(importedTitle(""), null);

console.log("historyTitle: all assertions passed");

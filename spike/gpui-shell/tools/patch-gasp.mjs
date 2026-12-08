// Turns off grid fitting in the bundled TTFs by rewriting their `gasp` table.
//
// The static Inter and JetBrains Mono TTFs are hinted and their `gasp` asks
// for grid fitting at every size (0x000F). GPUI renders with DirectWrite's
// recommended mode, which honors that and snaps outlines to whole pixels:
// at 14px Inter's cap height (10.2px) becomes 11px, so text looks taller and
// narrower than the web, whose Inter Variable is unhinted. Rewriting every
// range to 0x000A (gray + symmetric smoothing, no grid fit) makes DirectWrite
// render the outlines as designed. The glyphs are untouched.
//
// Allowed by the SIL OFL 1.1 (neither font declares a Reserved Font Name).
// Usage: node tools/patch-gasp.mjs assets/fonts/*.ttf

import { readFileSync, writeFileSync } from "node:fs";

const NO_GRIDFIT = 0x000a;

function checksum(buf, offset, length) {
  let sum = 0;
  const padded = (length + 3) & ~3;
  for (let i = 0; i < padded; i += 4) {
    const at = offset + i;
    const word =
      ((at < buf.length ? buf[at] : 0) << 24) |
      ((at + 1 < buf.length ? buf[at + 1] : 0) << 16) |
      ((at + 2 < buf.length ? buf[at + 2] : 0) << 8) |
      (at + 3 < buf.length ? buf[at + 3] : 0);
    sum = (sum + (word >>> 0)) >>> 0;
  }
  return sum;
}

function patch(path) {
  const buf = Buffer.from(readFileSync(path));
  const numTables = buf.readUInt16BE(4);
  const records = {};
  for (let i = 0; i < numTables; i++) {
    const at = 12 + i * 16;
    records[buf.toString("latin1", at, at + 4)] = {
      record: at,
      offset: buf.readUInt32BE(at + 8),
      length: buf.readUInt32BE(at + 12),
    };
  }
  const gasp = records.gasp;
  if (!gasp) return `${path}: no gasp table, unchanged`;
  const ranges = buf.readUInt16BE(gasp.offset + 2);
  const before = [];
  for (let i = 0; i < ranges; i++) {
    const at = gasp.offset + 4 + i * 4 + 2;
    before.push(`0x${buf.readUInt16BE(at).toString(16)}`);
    buf.writeUInt16BE(NO_GRIDFIT, at);
  }
  buf.writeUInt32BE(checksum(buf, gasp.offset, gasp.length), gasp.record + 4);

  // head.checkSumAdjustment = 0xB1B0AFBA - checksum(whole file with it zeroed).
  const head = records.head;
  buf.writeUInt32BE(0, head.offset + 8);
  const whole = checksum(buf, 0, buf.length);
  buf.writeUInt32BE((0xb1b0afba - whole) >>> 0, head.offset + 8);
  writeFileSync(path, buf);
  return `${path}: gasp ${before.join(",")} -> 0x${NO_GRIDFIT.toString(16)}`;
}

for (const path of process.argv.slice(2)) console.log(patch(path));

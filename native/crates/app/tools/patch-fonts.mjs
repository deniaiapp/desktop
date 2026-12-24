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
// GPUI has no letter spacing, and the web sets all text tight (`tracking-tight`,
// -0.025em) and medium (`font-medium`). `--tracking` takes that much off every
// glyph's advance width, once per file: a patched font carries the vendor id
// `DENI`. `--weight` makes a face answer to another weight, so Inter Medium
// becomes the text face (400) without asking the Japanese fallback for its
// bolder 500.
//
// Allowed by the SIL OFL 1.1 (neither font declares a Reserved Font Name).
// Usage, on the official static builds:
//   node tools/patch-fonts.mjs --tracking=-0.025 assets/fonts/Inter-{Italic,SemiBold,Bold}.ttf
//   node tools/patch-fonts.mjs --tracking=-0.025 --weight=400 assets/fonts/Inter-Medium.ttf
//   node tools/patch-fonts.mjs --tracking=-0.025 assets/fonts/JetBrainsMono-*.ttf
//   node tools/patch-fonts.mjs assets/fonts/InterDisplay-SemiBold.ttf

import { readFileSync, writeFileSync } from "node:fs";

const NO_GRIDFIT = 0x000a;
const PATCHED = "DENI";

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

/** Changes the advance widths and the weight; returns what it did. */
function restyle(buf, records, { tracking, weight }) {
  const os2 = records["OS/2"];
  const vendor = buf.toString("latin1", os2.offset + 58, os2.offset + 62);
  if (vendor === PATCHED) return "already restyled";
  const done = [];
  if (tracking) {
    const step = Math.round(tracking * buf.readUInt16BE(records.head.offset + 18));
    const metrics = buf.readUInt16BE(records.hhea.offset + 34);
    for (let i = 0; i < metrics; i++) {
      const at = records.hmtx.offset + i * 4;
      const advance = buf.readUInt16BE(at);
      // Marks that sit on another glyph take no room.
      if (advance > 0) buf.writeUInt16BE(Math.max(1, advance + step), at);
    }
    done.push(`advance ${step}`);
  }
  if (weight) {
    buf.writeUInt16BE(weight, os2.offset + 4);
    done.push(`weight ${weight}`);
  }
  if (done.length) buf.write(PATCHED, os2.offset + 58, "latin1");
  for (const table of [records.hmtx, os2])
    buf.writeUInt32BE(checksum(buf, table.offset, table.length), table.record + 4);
  return done.join(", ");
}

function patch(path, options) {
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

  const restyled = restyle(buf, records, options);

  // head.checkSumAdjustment = 0xB1B0AFBA - checksum(whole file with it zeroed).
  const head = records.head;
  buf.writeUInt32BE(0, head.offset + 8);
  const whole = checksum(buf, 0, buf.length);
  buf.writeUInt32BE((0xb1b0afba - whole) >>> 0, head.offset + 8);
  writeFileSync(path, buf);
  return `${path}: gasp ${before.join(",")} -> 0x${NO_GRIDFIT.toString(16)}; ${restyled}`;
}

const options = {};
const paths = [];
for (const arg of process.argv.slice(2)) {
  const option = /^--(tracking|weight)=(.+)$/.exec(arg);
  if (option) options[option[1]] = Number(option[2]);
  else paths.push(arg);
}
for (const path of paths) console.log(patch(path, options));

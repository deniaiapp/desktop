// Writes assets/icons/brands/*.svg, the model provider marks the web app draws
// with @icons-pack/react-simple-icons (Simple Icons, CC0) and its own OpenAI
// component. Usage: node tools/gen-brand-icons.mjs [path to deni-ai-new]

import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const web = resolve(
  process.argv[2] ?? process.env.DENI_AI_WEB_REPO ?? join(here, "../../../../../deni-ai-new"),
  "apps/web",
);
const icons = join(web, "node_modules/@icons-pack/react-simple-icons/icons");
const sources = {
  openai: join(web, "src/components/openai.tsx"),
  anthropic: join(icons, "SiAnthropic.mjs"),
  google: join(icons, "SiGooglegemini.mjs"),
  xai: join(icons, "SiX.mjs"),
  deepseek: join(icons, "SiDeepseek.mjs"),
};
for (const [name, file] of Object.entries(sources)) {
  const path = /\bd[=:]\s*"([^"]+)"/.exec(readFileSync(file, "utf8"))?.[1];
  if (!path) throw new Error(`no path in ${file}`);
  writeFileSync(
    join(here, `../assets/icons/brands/${name}.svg`),
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="${path}"/></svg>\n`,
  );
}
console.log(`wrote ${Object.keys(sources).length} icons`);

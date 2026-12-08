// Generates assets/aizome.json (a gpui-kit ThemeSet) from the Aizome OKLCH
// tokens in deni-ai-new/docs/design-system.md. gpui-kit theme files only
// accept hex or Tailwind color names, so the conversion happens here, at
// build time, instead of at startup.
//
// Usage: node tools/gen-theme.mjs

import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const HUE = 272;

function oklchToHex(l, c, h, alpha = 1) {
  const hr = (h * Math.PI) / 180;
  const a = c * Math.cos(hr);
  const b = c * Math.sin(hr);
  const l_ = l + 0.3963377774 * a + 0.2158037573 * b;
  const m_ = l - 0.1055613458 * a - 0.0638541728 * b;
  const s_ = l - 0.0894841775 * a - 1.291485548 * b;
  const L = l_ ** 3;
  const M = m_ ** 3;
  const S = s_ ** 3;
  const lin = [
    4.0767416621 * L - 3.3077115913 * M + 0.2309699292 * S,
    -1.2684380046 * L + 2.6097574011 * M - 0.3413193965 * S,
    -0.0041960863 * L - 0.7034186147 * M + 1.707614701 * S,
  ];
  const toByte = (x) => {
    const v = x <= 0.0031308 ? 12.92 * x : 1.055 * x ** (1 / 2.4) - 0.055;
    return Math.round(Math.min(1, Math.max(0, v)) * 255);
  };
  const hex = lin.map((x) => toByte(x).toString(16).padStart(2, "0")).join("");
  const alphaHex =
    alpha < 1
      ? Math.round(alpha * 255)
          .toString(16)
          .padStart(2, "0")
      : "";
  return `#${hex}${alphaHex}`;
}

/** `ink(l, c)` uses the indigo hue; pass `h` for the few non-indigo roles. */
const ink = (l, c, h = HUE, alpha = 1) => oklchToHex(l, c, h, alpha);

// Values from deni-ai-new apps/web/src/styles/globals.css (:root and .dark of
// the "next" UI). Hover/active shades are derived for gpui-kit buttons.
const light = {
  background: ink(0.975, 0.006),
  foreground: ink(0.22, 0.045),
  card: ink(0.995, 0.002),
  popover: "#ffffff",
  primary: ink(0.42, 0.15),
  primaryHover: ink(0.38, 0.15),
  primaryActive: ink(0.34, 0.14),
  primaryForeground: ink(0.99, 0.004),
  secondary: ink(0.935, 0.022),
  secondaryHover: ink(0.915, 0.026),
  secondaryActive: ink(0.895, 0.03),
  secondaryForeground: ink(0.28, 0.08),
  muted: ink(0.95, 0.012),
  mutedForeground: ink(0.47, 0.04),
  accent: ink(0.93, 0.026),
  border: ink(0.89, 0.016),
  input: ink(0.62, 0.04),
  ring: ink(0.5, 0.17),
  highlight: ink(0.8, 0.15, 78),
  destructive: ink(0.53, 0.2, 25),
  success: ink(0.5, 0.12, 160),
  sidebar: ink(0.27, 0.09),
  sidebarForeground: ink(0.96, 0.012),
  sidebarAccent: ink(0.34, 0.1),
  sidebarBorder: ink(0.37, 0.085),
  selection: ink(0.42, 0.15, HUE, 0.22),
};

const dark = {
  background: ink(0.185, 0.03),
  foreground: ink(0.94, 0.012),
  card: ink(0.215, 0.034),
  popover: ink(0.235, 0.036),
  primary: ink(0.78, 0.1),
  primaryHover: ink(0.82, 0.09),
  primaryActive: ink(0.74, 0.1),
  primaryForeground: ink(0.18, 0.05),
  secondary: ink(0.27, 0.045),
  secondaryHover: ink(0.3, 0.048),
  secondaryActive: ink(0.33, 0.05),
  secondaryForeground: ink(0.93, 0.016),
  muted: ink(0.245, 0.034),
  mutedForeground: ink(0.73, 0.03),
  accent: ink(0.29, 0.05),
  border: ink(0.31, 0.04),
  input: ink(0.5, 0.05),
  ring: ink(0.76, 0.12),
  highlight: ink(0.83, 0.14, 80),
  destructive: ink(0.7, 0.17, 25),
  success: ink(0.75, 0.13, 160),
  sidebar: ink(0.14, 0.03),
  sidebarForeground: ink(0.92, 0.014),
  sidebarAccent: ink(0.23, 0.045),
  sidebarBorder: ink(0.25, 0.04),
  selection: ink(0.78, 0.1, HUE, 0.22),
};

function colors(t) {
  return {
    background: t.background,
    foreground: t.foreground,
    caret: t.primary,
    border: t.border,
    "input.border": t.input,
    ring: t.ring,
    "selection.background": t.selection,
    "popover.background": t.popover,
    "popover.foreground": t.foreground,
    "primary.background": t.primary,
    "primary.hover.background": t.primaryHover,
    "primary.active.background": t.primaryActive,
    "primary.foreground": t.primaryForeground,
    "secondary.background": t.secondary,
    "secondary.hover.background": t.secondaryHover,
    "secondary.active.background": t.secondaryActive,
    "secondary.foreground": t.secondaryForeground,
    "muted.background": t.muted,
    "muted.foreground": t.mutedForeground,
    "accent.background": t.accent,
    "accent.foreground": t.foreground,
    "danger.background": t.destructive,
    "danger.foreground": "#ffffff",
    "success.background": t.success,
    "success.foreground": "#ffffff",
    "warning.background": t.highlight,
    "warning.foreground": light.foreground,
    "link.foreground": t.primary,
    "link.hover.foreground": t.primaryHover,
    "link.active.foreground": t.primaryActive,
    "list.background": t.background,
    "list.hover.background": t.accent,
    "list.active.background": t.secondary,
    "list.active.border": t.ring,
    "group_box.background": t.card,
    "group_box.foreground": t.foreground,
    "sidebar.background": t.sidebar,
    "sidebar.foreground": t.sidebarForeground,
    "sidebar.accent.background": t.sidebarAccent,
    "sidebar.accent.foreground": t.sidebarForeground,
    "sidebar.border": t.sidebarBorder,
    "sidebar.primary.background": t.sidebarForeground,
    "sidebar.primary.foreground": t.sidebar,
    "title_bar.background": t.sidebar,
    "title_bar.border": t.sidebar,
    "window.border": t.sidebar,
    "scrollbar.background": `${t.background.slice(0, 7)}00`,
  };
}

// Fonts are bundled (src/fonts.rs registers assets/fonts before the theme).
const shared = {
  // The web root size (16px): gpui-kit uses it as the rem, so text_sm is 14px
  // and text_xs 12px as in Tailwind. Chat text sets its own 15px.
  "font.size": 16,
  "font.family": "Inter",
  "mono_font.family": "JetBrains Mono",
  "mono_font.size": 13,
  radius: 10,
  "radius.lg": 14,
  shadow: false,
};

const themeSet = {
  name: "Aizome",
  author: "Deni AI",
  themes: [
    { name: "Aizome Light", mode: "light", ...shared, colors: colors(light) },
    { name: "Aizome Dark", mode: "dark", ...shared, colors: colors(dark) },
  ],
};

const out = fileURLToPath(new URL("../assets/aizome.json", import.meta.url));
writeFileSync(out, `${JSON.stringify(themeSet, null, 2)}\n`);
console.log(`wrote ${out}`);

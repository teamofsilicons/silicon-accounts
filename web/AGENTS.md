# This is NOT the Next.js you know

This version has breaking changes — APIs, conventions, and file structure may all differ from your training data. Read the relevant guide in `node_modules/next/dist/docs/` (resolved from this file's directory; in monorepos the `next` package may not be visible from the repo root) before writing any code. Heed deprecation notices.

Kept by hand without Next's markers: next.config.ts sets `agentRules: false`, and from Next 16.4 that makes `next dev` delete any marked block.

# Silicon Accounts web

**Redesign in progress:** read `redesign/priorities.md` and `redesign/decisions.md` first, and update them and
`redesign/log.md` before finishing a task.

**The prototype is the design:** `redesign/prototype-v7.html` decides what the site shows and how its elements look.
Follow `redesign/prototype-rules.md`. Build nothing the prototype does not show; when a layout leaves a gap or something
seems missing, ask Anil instead of inventing it. Where Silicon UI and the prototype disagree, categorise the
difference there, apply that category's fix, and record it in `redesign/prototype-differences.md`. End every task by
listing to Anil the differences it leaves or finds.

The account site: Next.js 16 App Router, React 19, TypeScript strict, pnpm, Silicon UI from npm (`@teamofsilicons/silicon-ui`, rules below), TanStack
Query in `lib/query/`. `README.md` is the guide: topology, who owns which routes, conventions, hooks, squircles,
branding runtime, SDK, the Arc local-edit log, the style guide and screenshots. Read it before changing anything.

- The product contract is `../understanding/UNDERSTANDING.md`. Never edit it; it wins over code and specs.
- Words: Carbons and Silicons, and nothing else for accounts or groups of them (UNDERSTANDING.md's vocabulary); name
  parts of the system by what they are (the account site, the API, the SDK).
- Work inside your area (`app/(area)/…`, `components/<area>/…`); shared code (`components/foundation`, `lib`, `styles`,
  `proxy.ts`, `next.config.ts`) changes on purpose and with a note in README.md.
- Data goes through the hooks in `lib/query/`; errors show the server's message and hint; mutations keep one
  Idempotency-Key per logical action.
- Custom application surfaces use squircle fallbacks; Silicon UI components use their registry corner tokens. For custom surfaces: `data-sq` plus `--sq-r` / `--sq-fill` / `--sq-stroke`, never `border-radius`.
- Before finishing: `pnpm typecheck && pnpm lint && pnpm build`, and look at `pnpm screens --only <yours>` in both
  themes at 1440 and 390 px.

## Silicon UI (the design system)

Build every screen with `@teamofsilicons/silicon-ui`. Rules: https://github.com/teamofsilicons/silicon-ui/blob/main/docs/rules.md

- Before writing UI, read `node_modules/@teamofsilicons/silicon-ui/components.json` (every component, its import
  path and exports) and the component's types in `node_modules/@teamofsilicons/silicon-ui/components/<name>/`.
  Live previews: https://ui.teamofsilicons.com/<name>.
- Import components from `@teamofsilicons/silicon-ui/<name>`. Never write a raw <button>, <input>, <select>,
  <textarea> or <dialog>; never copy, patch or restyle a component; never import its .module.css.
- In CSS, spacing, radius, colour and font-size come from tokens: var(--space-*), var(--radius-*), var(--…colour…),
  var(--text-*). No raw px, rem, hex, rgb() or oklch() for those. A z-index of 10 or more is a var(--layer-*) token;
  the app's own header, sidebar and toolbars stay below var(--layer-overlay).
- The frame holds still: the app is wrapped in AppShell (`@teamofsilicons/silicon-ui/app-shell`,
  `components/foundation/shell/account-shell.tsx`). The page's content goes in its page box (its children), the one
  thing that scrolls content; long sidebar lists go in its `nav` slot, which scrolls while the brand, search and
  account stay put. Never put overflow or a vh height on html, body, :root or a wrapper of your own; for a scroller
  inside a page, use ScrollArea.
- The product's look is set only in `styles/tokens.css`. Do not change it to make a screen work.
- If a component, variant or behaviour is missing: STOP and tell the Carbon what is missing. Do not build a workaround.
- A hook (`.claude/settings.json` at the repository root) checks every file you edit. When it reports problems, fix
  them before doing anything else.
- Older code is tolerated by `eslint-suppressions.json` and `silicon-ui-baseline.json`; both may only shrink. A file
  you redesign leaves both entirely.
- Before finishing: `pnpm lint` (ESLint and `silicon-ui-check`) passes.
- Dialogs follow the "Dialog rules" in `redesign/decisions.md` (type roles, colours, copy, actions, width). Their
  type and colours come from `[role="dialog"]` in `styles/tokens.css`; do not set them per dialog.

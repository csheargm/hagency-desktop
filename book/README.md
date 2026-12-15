# Hagency Usage & Deployment Docs (`book/`)

Bilingual Astro + ReactFlow (`@xyflow/react`) usage and deployment documentation for **Hagency Server** and **Hagency Desktop**, matching the visual language of [hagency-website](https://github.com/hagency-org/hagency-website) and grounded in real-world workflows verified on `v0.5.0-rc.22`.

Start with the [入门手册](src/content/book/zh-cn/quick-start.md) or [Quick Start](src/content/book/en/quick-start.md) for installation, signup, a resource pool request, and a first chat. This unnumbered guide appears before the 12 chapters at `/{lang}/quick-start/`.

## Develop and verify

Requires Node 22.12+.

```sh
cd book
npm install
npm run dev       # http://127.0.0.1:4330/
npm run verify    # astro check + astro build + tests
```

To build for a custom origin or sub-path (for example GitHub Pages):

```sh
SITE_URL=https://hagency-org.github.io/hagency-desktop/ npm run verify
```

## GitHub Pages deployment

[`.github/workflows/book-pages.yml`](../.github/workflows/book-pages.yml) verifies `book/` on PRs and deploys `book/dist` to this repository's isolated GitHub Pages sub-path (`https://hagency-org.github.io/hagency-desktop/`, with no `CNAME`, so it never collides with `https://hagency.org/` or sibling repos) on push to `main` or manual `workflow_dispatch`. Set the optional repository variable `BOOK_SITE_URL` only if you later point a dedicated custom subdomain to this repo.

## Structure

- `src/content/book/zh-cn/` & `src/content/book/en/`: 12 bilingual Markdown chapters (`01` through `12`) organized across 4 parts — **Deployment & Setup** (`01–04`), **Core Usage** (`05–08`), **Team Playbook & Pools** (`09–10`), and **Operations & Reference** (`11–12`).
- `src/components/HeroWhatIs.astro` & `src/components/ArchitectureMap.astro`: Structured cover narrative starting with **What is Hagency** (definition, concept illustration, 3 value pillars) → **4 Running & Deployment Modes** → **Clickable 12-module Overall Architecture Diagram** that highlights each mode's path and links directly to every chapter.
- `src/components/ScenarioFlow.tsx` & `src/data/flows*.ts`: Interactive `@xyflow/react` workflow diagrams with clickable node/edge inspectors, copyable command templates, and multi-view tabs for the cover page and every chapter.
- `src/data/book.ts` & `src/data/screenshots.ts`: Site metadata, Deployment/Usage dual tracks, bilingual UI copy, and sanitized UI screenshot metadata.
- `src/styles/book.css`: Design tokens and responsive 3-column documentation layout inherited from `hagency-website` (Geist / Geist Mono fonts, dark & light themes, `⌘K` search modal, screenshot lightbox, and ReactFlow styling).
- `public/fonts/`, `public/brand/`, `public/images/screenshots/`: Local Geist fonts (SIL OFL), Hagency SVG mark, and sanitized UI screenshots.
- `tests/book.test.mjs`: Automated verification of all 29 static routes, privacy/sanitization guardrails, interactive flowchart islands, visible prose rendering, and internal link integrity.

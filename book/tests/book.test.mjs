import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';

const distDir = path.resolve(import.meta.dirname, '..', 'dist');
const chapters = [
  '01-overview',
  '02-deploy-server',
  '03-install-and-signin',
  '04-local-hosting-and-clis',
  '05-create-first-agent',
  '06-projects-spaces-rooms',
  '07-quotas-permissions-approvals',
  '08-daily-agent-collaboration',
  '09-multi-agent-team-scenario',
  '10-resource-pools',
  '11-lifecycle-recovery-troubleshooting',
  '12-quick-reference',
];

const locales = ['zh-cn', 'en'];

function readPage(relPath) {
  const full = path.join(distDir, relPath);
  assert.ok(fs.existsSync(full), `Expected built page to exist: ${relPath}`);
  return fs.readFileSync(full, 'utf8');
}

test('root redirect, covers, quick starts and all 12 chapters are built in both languages', () => {
  readPage('index.html');
  for (const lang of locales) {
    readPage(path.join(lang, 'index.html'));
    readPage(path.join(lang, 'quick-start', 'index.html'));
    for (const slug of chapters) {
      readPage(path.join(lang, slug, 'index.html'));
    }
  }
});

test('Quick Start leads from the cover to a copyable task with working section links', () => {
  for (const lang of locales) {
    const cover = readPage(path.join(lang, 'index.html'));
    const guide = readPage(path.join(lang, 'quick-start', 'index.html'));
    const other = lang === 'zh-cn' ? 'en' : 'zh-cn';
    assert.ok(cover.match(/class="whatis-actions"[^>]*>\s*<a [^>]+href="[^"]*\/quick-start\/"/));
    assert.ok(guide.includes(`/${other}/quick-start/"`));
    assert.ok(guide.includes('https://github.com/hagency-org/hagency-desktop/releases'));
    assert.ok(guide.includes('hagency-desktop-macos-arm64.dmg'));
    assert.ok(guide.includes('hagency-desktop-windows-amd64.exe'));
    const samples = [...guide.matchAll(/<pre [^>]*data-language="text"[^>]*>([\s\S]*?)<\/pre>/g)];
    assert.equal(samples.length, 3);
    assert.deepEqual(samples.slice(0, 2).map(([, code]) => code.replace(/<[^>]+>/g, '').trim()), [
      'https://hagency1.meldry.com/',
      'https://hagency2.meldry.com/',
    ]);
    assert.ok(samples.some(([, code]) => code.includes(lang === 'zh-cn' ? '小林周三前' : 'Sam will deliver')));
    const figures = [...guide.matchAll(/<figure class="guide-shot[^"]*">([\s\S]*?)<\/figure>/g)];
    const shots = [
      'entry', 'methods', 'registration', 'welcome', 'agent-manager',
      'pool-filter', 'pool-request', 'request-form', 'request-submit', 'request-list', 'request-pending',
      'owner-approved', 'agent-ready', 'agent-quota', 'responses',
      'local-agent', 'chat-draft', 'chat', 'open-pools',
    ];
    assert.equal(figures.length, shots.length);
    for (const [index, [, figure]] of figures.entries()) {
      const src = `../../images/screenshots/preview-${shots[index]}.png`;
      assert.ok(figure.includes(`href="${src}"`) && figure.includes('data-screenshot'));
      assert.ok(figure.includes(`src="${src}"`) && /alt="[^"]+"/.test(figure));
      const bytes = fs.readFileSync(path.join(distDir, 'images', 'screenshots', path.basename(src)));
      const [width, height] = [bytes.readUInt32BE(16), bytes.readUInt32BE(20)];
      assert.ok(figure.includes(`width="${width}" height="${height}"`), src);
      assert.match(figure, /<figcaption>[^<]+<\/figcaption>/);
    }
    const steps = lang === 'zh-cn'
      ? ['注册账号', '可申请名单', '申请 Agent', '0.001 M', '提交给资源 owner', '等待审批', '启用消息响应', '小林周三前']
      : ['Create an account', 'eligible applicants', 'Request Agent', '0.001 M', 'Submit to resource owner', 'Awaiting approval', 'Enable message responses', 'Sam will deliver'];
    let pos = guide.indexOf('class="prose chapter-prose"');
    for (const step of steps) {
      pos = guide.indexOf(step, pos + 1);
      assert.ok(pos >= 0, `Missing or out of order in ${lang}: ${step}`);
    }
    const pools = readPage(path.join(lang, '10-resource-pools', 'index.html'));
    for (const name of ['owner-requests', 'owner-approve']) {
      assert.ok(pools.includes(`href="../../images/screenshots/preview-${name}.png" data-screenshot`));
    }
    const pages = { 'quick-start': guide, '10-resource-pools': pools };
    for (const page of Object.values(pages)) {
      for (const [, slug, hash] of page.matchAll(/href="(?:\.\.\/(quick-start|10-resource-pools)\/)?#([^"]+)"/g)) {
        const target = slug ? pages[slug] : page;
        assert.ok(target.includes(`id="${decodeURIComponent(hash)}"`), `Broken anchor in ${lang}: ${hash}`);
      }
    }
  }
});

test('all built HTML pages exclude private test hostnames, local user paths and internal defect IDs', () => {
  const forbidden = [
    /\/Users\/[a-zA-Z0-9._-]+\//,
    /\/home\/[a-zA-Z0-9._-]+\//,
    /C:\\Users\\[a-zA-Z0-9._-]+\\/i,
    /river\.ominix\.io/i,
    /qa1205/i,
    /QA-1205/,
    /\bD-(?:3[4-9]|4\d|5\d|60)\b/,
  ];

  const htmlFiles = [];
  function walk(dir) {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith('.html')) htmlFiles.push(full);
    }
  }
  walk(distDir);
  assert.ok(htmlFiles.length >= 29, `Expected at least 29 HTML pages, got ${htmlFiles.length}`);

  for (const file of htmlFiles) {
    const html = fs.readFileSync(file, 'utf8');
    for (const pattern of forbidden) {
      assert.equal(
        pattern.test(html),
        false,
        `Forbidden internal/private pattern ${pattern} found in ${path.relative(distDir, file)}`,
      );
    }
  }
});

test('What-is-Hagency -> 4 modes -> clickable 12-module architecture map narrative order, ReactFlow islands, prose docs, and screenshots render cleanly', () => {
  for (const lang of locales) {
    const cover = readPage(path.join(lang, 'index.html'));
    assert.ok(cover.includes('data-search-index='), `${lang} cover missing search index`);
    const whatIsPos = cover.indexOf('data-whatis-hero');
    const modesPos = cover.indexOf('id="hagency-modes"');
    const archPos = cover.indexOf('id="overall-architecture"');
    assert.ok(whatIsPos !== -1, `${lang} cover missing What-is-Hagency hero`);
    assert.ok(modesPos !== -1, `${lang} cover missing 4 Hagency modes section`);
    assert.ok(archPos !== -1, `${lang} cover missing overall architecture section`);
    assert.ok(
      whatIsPos < modesPos && modesPos < archPos,
      `${lang} cover narrative order broken: expected What-is (${whatIsPos}) < Modes (${modesPos}) < Architecture (${archPos})`,
    );
    const archNodeCount = (cover.match(/data-arch-node="/g) ?? []).length;
    assert.equal(archNodeCount, 12, `${lang} cover expected 12 clickable architecture nodes, got ${archNodeCount}`);
    assert.ok(cover.includes('data-flow-fallback="cover"'), `${lang} cover missing ScenarioFlow island`);
    assert.ok(cover.includes('ScenarioFlow'), `${lang} cover missing ScenarioFlow client bundle`);
    assert.ok(cover.includes('GeistVF.woff2'), `${lang} cover missing Geist font`);
    assert.ok(cover.includes('data-language-switch'), `${lang} cover missing language switcher`);

    for (const slug of chapters) {
      const page = readPage(path.join(lang, slug, 'index.html'));
      assert.ok(
        page.includes(`data-flow-fallback="${slug}"`),
        `${lang}/${slug} missing ScenarioFlow island`,
      );
      assert.ok(
        page.includes('chapter-prose'),
        `${lang}/${slug} missing directly visible documentation prose`,
      );
      assert.ok(
        page.includes('book-toc'),
        `${lang}/${slug} missing right-hand On-This-Page TOC`,
      );
    }

    const ch1 = readPage(path.join(lang, '01-overview', 'index.html'));
    assert.ok(ch1.includes('data-screenshot'), `${lang} ch01 missing screenshot viewer link`);

    const ch2 = readPage(path.join(lang, '02-deploy-server', 'index.html'));
    assert.ok(ch2.includes('just init-docker'), `${lang} ch02 missing Server Docker bootstrap command`);

    const ch10 = readPage(path.join(lang, '10-resource-pools', 'index.html'));
    assert.ok(ch10.includes('coding-agents-dark.png'), `${lang} ch10 missing pool screenshot`);
  }
});

test('every local internal href and asset src resolves inside dist', () => {
  const site = new URL(process.env.SITE_URL || 'http://localhost:4330/');
  const basePath = site.pathname.endsWith('/') ? site.pathname : `${site.pathname}/`;

  const htmlFiles = [];
  function walk(dir) {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith('.html')) htmlFiles.push(full);
    }
  }
  walk(distDir);

  const attrPattern = /(?:href|src)="([^"]+)"/g;
  for (const file of htmlFiles) {
    const html = fs.readFileSync(file, 'utf8');
    let match;
    while ((match = attrPattern.exec(html)) !== null) {
      const raw = match[1];
      if (
        !raw ||
        raw.startsWith('#') ||
        raw.startsWith('http://') ||
        raw.startsWith('https://') ||
        raw.startsWith('mailto:') ||
        raw.startsWith('data:')
      ) {
        continue;
      }
      const clean = raw.split('#')[0].split('?')[0];
      if (!clean) continue;

      let resolved;
      if (clean.startsWith('/')) {
        if (basePath !== '/') {
          assert.ok(
            clean.startsWith(basePath),
            `Root-absolute path "${raw}" in ${path.relative(distDir, file)} does not include basePath "${basePath}"`,
          );
        }
        const stripped = clean.slice(basePath.length);
        resolved = path.join(distDir, stripped);
      } else {
        resolved = path.resolve(path.dirname(file), clean);
      }

      const exists =
        fs.existsSync(resolved) ||
        fs.existsSync(path.join(resolved, 'index.html'));
      assert.ok(
        exists,
        `Broken internal link "${raw}" in ${path.relative(distDir, file)} -> ${resolved}`,
      );
    }
  }
});

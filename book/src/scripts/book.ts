// Theme switcher (shared localStorage key with hagency-website)
const themeButton = document.querySelector<HTMLButtonElement>('.theme-toggle');
themeButton?.addEventListener('click', () => {
  const theme = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
  document.documentElement.dataset.theme = theme;
  themeButton.blur();
  try {
    localStorage.setItem('hagency-theme', theme);
  } catch {
    // Theme still applies for the current page session.
  }
});

// Mobile chapter drawer
const mobileToggle = document.querySelector<HTMLButtonElement>('.mobile-toggle');
const mobileDrawer = document.querySelector<HTMLElement>('#mobile-drawer');
mobileToggle?.addEventListener('click', () => {
  if (!mobileDrawer) return;
  mobileDrawer.hidden = !mobileDrawer.hidden;
  mobileToggle.setAttribute('aria-expanded', String(!mobileDrawer.hidden));
});
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && mobileDrawer && !mobileDrawer.hidden) {
    mobileDrawer.hidden = true;
    mobileToggle?.setAttribute('aria-expanded', 'false');
    mobileToggle?.focus();
  }
});

// Preserve hash on language switch
document.querySelectorAll<HTMLAnchorElement>('[data-language-switch]').forEach(link => {
  if (location.hash) link.href += location.hash;
});

// Auto-open collapsible detailed notes drawer when clicking quick-jump anchor
document.querySelectorAll<HTMLAnchorElement>('[data-open-details]').forEach(link => {
  link.addEventListener('click', () => {
    const details = document.querySelector<HTMLDetailsElement>('#chapter-details');
    if (details) details.open = true;
  });
});
if (location.hash === '#chapter-details') {
  const details = document.querySelector<HTMLDetailsElement>('#chapter-details');
  if (details) details.open = true;
}

// Interactive 4-Mode selector + Overall Architecture Diagram highlighting
const archHub = document.querySelector<HTMLElement>('[data-arch-hub]');
if (archHub) {
  const modeNodes: Record<string, string[]> = JSON.parse(archHub.dataset.modeNodes ?? '{}');
  const cards = [...archHub.querySelectorAll<HTMLElement>('[data-mode-card]')];
  const cardButtons = [...archHub.querySelectorAll<HTMLButtonElement>('[data-mode-toggle]')];
  const filterPills = [...archHub.querySelectorAll<HTMLButtonElement>('[data-mode-filter]')];
  const archNodes = [...archHub.querySelectorAll<HTMLAnchorElement>('[data-arch-node]')];
  let activeMode = 'all';

  const applyMode = (mode: string) => {
    activeMode = mode;
    const activeIds = mode === 'all' ? null : new Set(modeNodes[mode] ?? []);

    cards.forEach(card => {
      card.classList.toggle('is-active', card.dataset.modeCard === mode);
    });
    cardButtons.forEach(btn => {
      btn.setAttribute('aria-pressed', String(btn.dataset.modeToggle === mode));
    });
    filterPills.forEach(pill => {
      pill.setAttribute('aria-pressed', String(pill.dataset.modeFilter === mode));
    });
    archNodes.forEach(node => {
      const id = node.dataset.archNode ?? '';
      if (!activeIds) {
        node.classList.remove('is-highlighted', 'is-dimmed');
      } else {
        const hit = activeIds.has(id);
        node.classList.toggle('is-highlighted', hit);
        node.classList.toggle('is-dimmed', !hit);
      }
    });
  };

  filterPills.forEach(pill => {
    pill.addEventListener('click', () => {
      const target = pill.dataset.modeFilter ?? 'all';
      applyMode(target === activeMode && target !== 'all' ? 'all' : target);
    });
  });

  cardButtons.forEach(btn => {
    btn.addEventListener('click', event => {
      event.stopPropagation();
      const target = btn.dataset.modeToggle ?? 'all';
      const next = target === activeMode ? 'all' : target;
      applyMode(next);
      if (next !== 'all') {
        document.getElementById('overall-architecture')?.scrollIntoView({
          behavior: 'smooth',
          block: 'nearest',
        });
      }
    });
  });

  cards.forEach(card => {
    card.addEventListener('click', event => {
      if ((event.target as HTMLElement).closest('a, button')) return;
      const target = card.dataset.modeCard ?? 'all';
      const next = target === activeMode ? 'all' : target;
      applyMode(next);
    });
  });
}

// Search modal (⌘/Ctrl + K)
const dialog = document.querySelector<HTMLDialogElement>('.search-dialog');
const input = dialog?.querySelector<HTMLInputElement>('input');
const results = dialog?.querySelector<HTMLElement>('.search-results');

interface SearchItem {
  title: string;
  description: string;
  href: string;
  type: string;
  keywords?: string;
}

const items: SearchItem[] = JSON.parse(dialog?.dataset.searchIndex ?? '[]');

function renderSearch() {
  if (!results || !input) return;
  const query = input.value.trim().toLocaleLowerCase();
  const terms = query.split(/\s+/).filter(Boolean);
  const score = (item: SearchItem) =>
    terms.reduce(
      (sum, term) =>
        sum +
        (item.title.toLocaleLowerCase().includes(term)
          ? 4
          : item.description.toLocaleLowerCase().includes(term)
            ? 2
            : 1),
      0,
    );
  const matches = (
    terms.length
      ? items.filter(item =>
          terms.every(term =>
            `${item.title} ${item.description} ${item.type} ${item.keywords ?? ''}`
              .toLocaleLowerCase()
              .includes(term),
          ),
        )
      : items
  )
    .sort((a, b) => score(b) - score(a))
    .slice(0, 12);

  results.replaceChildren();
  for (const item of matches) {
    const a = document.createElement('a');
    a.href = item.href;
    const type = document.createElement('span');
    type.className = 'eyebrow';
    type.textContent = item.type;
    const title = document.createElement('strong');
    title.textContent = item.title;
    const description = document.createElement('p');
    description.textContent = item.description;
    a.append(type, title, description);
    results.append(a);
  }
  if (!matches.length) {
    const p = document.createElement('p');
    p.className = 'search-empty';
    p.textContent = dialog?.dataset.empty ?? '';
    results.append(p);
  }
}

const openSearch = () => {
  if (dialog && !dialog.open && !document.querySelector('.screenshot-dialog[open]')) {
    dialog.showModal();
    renderSearch();
    input?.focus();
  }
};

document.querySelectorAll('.search-open').forEach(btn => btn.addEventListener('click', openSearch));
document.querySelector('.search-close')?.addEventListener('click', () => dialog?.close());
dialog?.addEventListener('click', event => {
  if (event.target === dialog) {
    const rect = dialog.getBoundingClientRect();
    if (
      event.clientX < rect.left ||
      event.clientX > rect.right ||
      event.clientY < rect.top ||
      event.clientY > rect.bottom
    ) {
      dialog.close();
    }
  }
});
input?.addEventListener('input', renderSearch);
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && dialog?.open) {
    event.preventDefault();
    dialog.close();
  }
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
    event.preventDefault();
    openSearch();
  }
});

// Interactive walkthrough steppers
document.querySelectorAll<HTMLElement>('[data-demo]').forEach(demo => {
  const buttons = [...demo.querySelectorAll<HTMLButtonElement>('[data-step]')];
  const panels = [...demo.querySelectorAll<HTMLElement>('[data-panel]')];
  const prev = demo.querySelector<HTMLButtonElement>('[data-prev]');
  const next = demo.querySelector<HTMLButtonElement>('[data-next]');
  let active = 0;

  const show = (index: number) => {
    active = Math.max(0, Math.min(index, panels.length - 1));
    panels.forEach((panel, i) => {
      panel.hidden = i !== active;
    });
    buttons.forEach((button, i) => {
      button.classList.toggle('active', i === active);
      button.setAttribute('aria-pressed', String(i === active));
    });
    if (prev) prev.disabled = active === 0;
    const label = next?.querySelector('span');
    if (label && next) {
      label.textContent =
        (active === panels.length - 1 ? next.dataset.replayLabel : next.dataset.nextLabel) ?? '';
    }
    const count = demo.querySelector('[data-progress] span');
    if (count) count.textContent = String(active + 1);
  };

  buttons.forEach((button, i) => button.addEventListener('click', () => show(i)));
  prev?.addEventListener('click', () => show(active - 1));
  next?.addEventListener('click', () => show(active === panels.length - 1 ? 0 : active + 1));
});

// Enhance Markdown code blocks with crisp header bar + pill Copy button, and wrap tables
const proseEl = document.querySelector<HTMLElement>('.prose');
if (proseEl) {
  const copyLabel = proseEl.dataset.copy ?? 'Copy';
  const copiedLabel = proseEl.dataset.copied ?? 'Copied';
  const copyIconSvg =
    '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="9" width="12" height="12" rx="1.5"></rect><path d="M5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1"></path></svg>';

  proseEl.querySelectorAll<HTMLPreElement>('pre').forEach(pre => {
    if (pre.parentElement?.classList.contains('code-frame')) return;
    const frame = document.createElement('div');
    frame.className = 'code-frame';
    const header = document.createElement('div');
    header.className = 'code-header';
    const langSpan = document.createElement('span');
    langSpan.textContent = (pre.dataset.language || 'text').toUpperCase();
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'copy-button';
    btn.innerHTML = `${copyIconSvg}<span>${copyLabel}</span>`;
    btn.addEventListener('click', async () => {
      const code = pre.querySelector('code')?.textContent ?? pre.textContent ?? '';
      const span = btn.querySelector('span');
      try {
        await navigator.clipboard.writeText(code);
        btn.classList.add('is-copied');
        if (span) span.textContent = copiedLabel;
        setTimeout(() => {
          btn.classList.remove('is-copied');
          if (span) span.textContent = copyLabel;
        }, 1600);
      } catch {
        if (span) span.textContent = copyLabel;
      }
    });
    header.append(langSpan, btn);
    pre.parentNode?.insertBefore(frame, pre);
    frame.append(header, pre);
  });

  proseEl.querySelectorAll<HTMLTableElement>('table').forEach(table => {
    if (table.parentElement?.classList.contains('table-wrap')) return;
    const wrap = document.createElement('div');
    wrap.className = 'table-wrap';
    table.parentNode?.insertBefore(wrap, table);
    wrap.append(table);
  });
}

// Scrollspy for right-hand "On this page" TOC
const tocLinks = [...document.querySelectorAll<HTMLAnchorElement>('.book-toc .toc-link')];
if (tocLinks.length && 'IntersectionObserver' in window) {
  const headings = tocLinks
    .map(link => document.getElementById(link.getAttribute('href')?.slice(1) ?? ''))
    .filter((el): el is HTMLElement => Boolean(el));

  const observer = new IntersectionObserver(
    entries => {
      const visible = entries.filter(e => e.isIntersecting);
      if (!visible.length) return;
      const id = visible[0].target.id;
      tocLinks.forEach(link => {
        link.classList.toggle('active', link.getAttribute('href') === `#${id}`);
      });
    },
    { rootMargin: '-90px 0px -70% 0px', threshold: 0 },
  );
  headings.forEach(h => observer.observe(h));
}

// Screenshot lightbox viewer (theme-aware image selection)
const screenshotDialog = document.querySelector<HTMLDialogElement>('[data-screenshot-dialog]');
if (screenshotDialog) {
  const viewport = screenshotDialog.querySelector<HTMLElement>('[data-screenshot-image]')!;
  const status = screenshotDialog.querySelector<HTMLElement>('[data-screenshot-status]')!;
  const zoom = screenshotDialog.querySelector<HTMLButtonElement>('[data-screenshot-zoom]')!;
  const original = screenshotDialog.querySelector<HTMLAnchorElement>('[data-screenshot-original]')!;
  let opener: HTMLAnchorElement | undefined;

  const resetZoom = () => {
    screenshotDialog.classList.remove('is-zoomed');
    zoom.setAttribute('aria-pressed', 'false');
    zoom.textContent = zoom.dataset.actual ?? '';
    viewport.scrollTo(0, 0);
  };

  document.querySelectorAll<HTMLAnchorElement>('[data-screenshot]').forEach(link =>
    link.addEventListener('click', event => {
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) {
        return;
      }
      event.preventDefault();
      opener = link;
      const isLight = document.documentElement.dataset.theme === 'light';
      const lightImg = link.querySelector<HTMLImageElement>('img.shot-light');
      const targetSrc = isLight && lightImg ? lightImg.src : link.href;
      const preview = link.querySelector('img');

      screenshotDialog.querySelector('#screenshot-title')!.textContent = link.dataset.title ?? preview?.alt ?? '';
      screenshotDialog.querySelector('#screenshot-description')!.textContent =
        link.dataset.description ?? link.closest('figure')?.querySelector('figcaption')?.textContent ?? '';
      screenshotDialog.querySelector('[data-screenshot-metadata]')!.textContent =
        link.dataset.metadata ?? '';
      original.href = targetSrc;
      resetZoom();
      status.textContent = screenshotDialog.dataset.loading ?? '';
      status.hidden = false;

      const image = new Image();
      image.alt = link.dataset.alt ?? preview?.alt ?? '';
      image.width = Number(link.dataset.width ?? preview?.getAttribute('width'));
      image.height = Number(link.dataset.height ?? preview?.getAttribute('height'));
      image.addEventListener('load', () => {
        if (image.isConnected) status.hidden = true;
      });
      image.addEventListener('error', () => {
        if (!image.isConnected) return;
        image.hidden = true;
        status.textContent = screenshotDialog.dataset.error ?? '';
        status.hidden = false;
      });
      viewport.replaceChildren(image);
      image.src = targetSrc;
      screenshotDialog.showModal();
    }),
  );

  zoom.addEventListener('click', () => {
    const enlarged = screenshotDialog.classList.toggle('is-zoomed');
    zoom.setAttribute('aria-pressed', String(enlarged));
    zoom.textContent = (enlarged ? zoom.dataset.fit : zoom.dataset.actual) ?? '';
    viewport.scrollTo(0, 0);
  });

  screenshotDialog
    .querySelector('[data-screenshot-close]')
    ?.addEventListener('click', () => screenshotDialog.close());
  screenshotDialog.addEventListener('click', event => {
    if (event.target !== screenshotDialog) return;
    const rect = screenshotDialog.getBoundingClientRect();
    if (
      event.clientX < rect.left ||
      event.clientX > rect.right ||
      event.clientY < rect.top ||
      event.clientY > rect.bottom
    ) {
      screenshotDialog.close();
    }
  });
  screenshotDialog.addEventListener('close', () => {
    viewport.replaceChildren();
    opener?.focus({ preventScroll: true });
  });
}

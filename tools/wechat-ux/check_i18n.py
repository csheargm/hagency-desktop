#!/usr/bin/env python3
"""Check catalog parity, placeholders, and explicit Rust UI translation keys."""
import json
import re
from itertools import chain
from pathlib import Path


# A native window's title is user-visible (OS title bar, Dock, window lists, and
# the caption Makepad draws from it), so it must be translated. These titles are
# brand or product names that read the same in every language.
WINDOW_TITLE_EXCEPTIONS={'Hagency','Hagency · Web'}


def bare_window_titles(text):
    """Literal `window.title: "…"` values that are not translated or excepted."""
    found=[]
    for match in re.finditer(r'window\.title\s*:\s*("(?:\\.|[^"\\])*")',text):
        title=json.loads(match[1])
        if title and title not in WINDOW_TITLE_EXCEPTIONS and re.search(r'[A-Za-z]',title):found.append(title)
    return found


def main():
    root=Path(__file__).resolve().parents[2]
    en=json.loads((root/'resources/i18n/en.json').read_text(encoding='utf-8'))
    zh=json.loads((root/'resources/i18n/zh-CN.json').read_text(encoding='utf-8'))
    assert en.keys()==zh.keys(), 'English/Chinese catalog keys differ'
    def fields(text):return sorted(set(re.findall(r'\{([^{}]+)\}',text)))
    for key,value in en.items():
        assert key==value, 'English source keys must retain their English fallback'
        assert zh[key].strip(), 'Empty translation: '+key
        assert fields(key)==fields(zh[key]), 'Placeholder mismatch: '+key
    assert bare_window_titles('window.title: "Moments"')==['Moments']
    assert bare_window_titles('window.title: #(crate::i18n::tr("Moments"))')==[]
    assert bare_window_titles('window.title: "Hagency"')==[]
    missing=[]
    bare=[]
    sites=0
    for path in chain((root/'src').rglob('*.rs'), (root/'apps').rglob('*.rs')):
        bare+=[(str(path.relative_to(root)),title) for title in bare_window_titles(path.read_text(encoding='utf-8'))]
        for match in re.finditer(r'i18n::(?:tr|format)\(\s*("(?:\\.|[^"\\])*")',path.read_text(encoding='utf-8')):
            sites+=1
            key=json.loads(match[1])
            if key not in en:missing.append((str(path.relative_to(root)),key))
    # Mini-app consent translates these contract descriptions dynamically;
    # scanning only literal i18n::tr calls misses newly added permissions.
    contract=root/'vendor/octosense-app-contract/src/hagency.rs'
    descriptions=contract.read_text(encoding='utf-8').split('pub fn words(',1)[1]
    permissions=0
    for match in re.finditer(r'"[^"\\]+"\s*=>\s*("(?:\\.|[^"\\])*")', descriptions):
        permissions+=1
        key=json.loads(match[1])
        if key not in en:missing.append((str(contract.relative_to(root)),key))
    assert not missing, 'Missing UI translations: '+repr(missing)
    assert not bare, 'Untranslated window.title (use #(crate::i18n::tr("…")) or add a brand exception): '+repr(bare)
    print(json.dumps({'catalog_entries':len(en),'translated_call_sites':sites,'management_permissions':permissions,'missing':0},ensure_ascii=False))


if __name__=='__main__':main()

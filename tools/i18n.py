#!/usr/bin/env python3
"""Interface texts and translation tables.

English is the key; Spanish sits beside it in the code. Every other language is
a table in assets/i18n/<code>.tsv: one line per text, `English<TAB>translation`,
with \\n for a line break. A text missing from a table shows in English.

    python3 tools/i18n.py status          # how much of each table is done
    python3 tools/i18n.py missing pt      # texts still missing (English<TAB>Spanish)
    python3 tools/i18n.py stale pt        # lines whose English text is no longer used
    python3 tools/i18n.py keys            # every text (English<TAB>Spanish)

Texts are found in calls `l("English", "Spanish")`, `lf(...)` and `t(...)`, and in
the `EN`/`ES` tables of src/i18n.rs.
"""
import glob
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LIT = r'"((?:[^"\\]|\\.)*)"'
CALL = re.compile(r'\b(?:l|lf|t)\(\s*' + LIT + r'\s*,\s*' + LIT, re.S)
LANGS = ["pt", "fr", "de", "ru", "zh", "ja", "hi", "bn", "id"]


def unrust(s):
    """A Rust string literal's text, as the table stores it (\\n stays escaped)."""
    s = re.sub(r'\\\n\s*', '', s)  # line continuation
    return s.replace('\\"', '"').replace("\\'", "'").replace('\\\\', '\\')


def keys():
    """{english: spanish}, in order of first use."""
    out = {}
    for f in sorted(glob.glob(os.path.join(ROOT, 'src', '**', '*.rs'), recursive=True)):
        src = open(f, encoding='utf-8').read()
        if f.endswith(os.path.join('src', 'i18n.rs')):
            en = dict(re.findall(r'^\s+(\w+):\s*' + LIT + r',', src[src.index('pub const EN'):src.index('pub const ES')], re.M))
            es = dict(re.findall(r'^\s+(\w+):\s*' + LIT + r',', src[src.index('pub const ES'):src.index('pub fn tr(')], re.M))
            for k, v in en.items():
                out.setdefault(unrust(v), unrust(es.get(k, '')))
            src = src[src.index('pub fn tr('):]
        for en, es in CALL.findall(src):
            out.setdefault(unrust(en), unrust(es))
    return out


def table(code):
    path = os.path.join(ROOT, 'assets', 'i18n', f'{code}.tsv')
    t = {}
    if os.path.exists(path):
        for line in open(path, encoding='utf-8').read().split('\n'):
            if line.lstrip().startswith('#') or '\t' not in line:
                continue
            k, v = line.split('\t', 1)
            if v.strip():
                t[k] = v
    return t


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else 'status'
    k = keys()
    if cmd == 'keys':
        for en, es in k.items():
            print(f'{en}\t{es}')
    elif cmd == 'status':
        print(f'{len(k)} texts')
        for code in LANGS:
            t = table(code)
            done = sum(1 for en in k if en in t)
            print(f'  {code}: {done}/{len(k)} ({100 * done // max(len(k), 1)}%)')
    elif cmd == 'missing':
        t = table(sys.argv[2])
        for en, es in k.items():
            if en not in t:
                print(f'{en}\t{es}')
    elif cmd == 'stale':
        t = table(sys.argv[2])
        for en in t:
            if en not in k:
                print(en)
    else:
        print(__doc__)
        return 2
    return 0


if __name__ == '__main__':
    sys.exit(main())

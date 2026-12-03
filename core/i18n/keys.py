#!/usr/bin/env python3
# keys.py: en.toml from the code: every tr!("...") text, the tabs, the first start's list, the
# help text and the account's warning. es.toml and ca.toml must have the same keys (a test
# checks). Run from the repository: python3 core/i18n/keys.py
import ast, glob, json, re

def rust(s):
    # a Rust string literal's text, its escapes read (it may span lines)
    return ast.literal_eval('"""' + s.replace('"""', '\\"\\"\\"') + '"""')

keys = []
lit = r'"((?:[^"\\]|\\.)*)"'
for f in sorted(glob.glob("core/src/*.rs") + glob.glob("tui/src/*.rs")):
    src = open(f).read()
    keys += [rust(m) for m in re.findall(r"(?<![a-z_])tr!\(" + lit, src)]
    if f.endswith("ui.rs"):
        tabs = re.search(r"const TABS:.*?= \[(.*?)\];", src, re.S).group(1)
        keys += [rust(m) for m in re.findall(r'Tab::\w+, ' + lit, tabs)]
    if f.endswith("sources.rs"):
        all_ = re.search(r"pub const ALL:.*?= \[(.*?)\];", src, re.S).group(1)
        keys += [rust(m) for m in re.findall(r'\(' + lit + r', ' + lit + r'\)', all_) and [b for a, b in re.findall(r'\(' + lit + r', ' + lit + r'\)', all_)]]
    if f.endswith("main.rs"):
        keys.append(rust(re.search(r'const HELP: &str = "(.*?)";\n', src, re.S).group(1)))
    if f.endswith("account.rs"):
        keys.append(rust(re.search(r'pub const WARNING: &str = ' + lit, src).group(1)))
keys = list(dict.fromkeys(k for k in keys if k))
with open("core/i18n/en.toml", "w") as out:
    out.write("# nekozame-tunes in English: the keys (the English itself). es.toml and ca.toml have the\n# same keys. Made by keys.py from the code.\n\n")
    for k in keys:
        q = json.dumps(k, ensure_ascii=False)
        out.write(f"{q} = {q}\n")
print(len(keys), "keys")

# SPDX-License-Identifier: MIT OR Apache-2.0
"""Read YAML files with the parser of ansible-core and write the trees in the parity form.

The test tests/ci/yaml-parity.sh runs this script in a container with a pinned ansible-core and
no network. It has two commands.

  ansible_tree.py gen  <fixtures> <out> <count> <seed>   write mutated texts to <out>/mut
  ansible_tree.py tree <fixtures> <out> <name>           write <out>/<name>/<path>.txt for each text

The parity form is one line for each value. The Rust test in crates/pupitre-core/src/yaml/parity.rs
writes the same form for the tree of its own reader, and compares the two lines.

  N null, T true, F false, I<decimal> integer, D<16 hex digits> float (Dnan for NaN),
  S"..." string, U"..." string that is not trusted for templates (the tag !unsafe),
  V"..." vault value (the tag !vault), with its cipher text,
  Z<date> date, Zt time stamp, [a,b] sequence, {k:v,k:v} mapping.

A text that ansible-core refuses gives the line ERR and the error class on the second line.
"""

import datetime
import os
import random
import struct
import sys

from ansible._internal._datatag._tags import TrustedAsTemplate
from ansible.parsing.utils.yaml import from_yaml
from ansible.parsing.vault import EncryptedString


def quote(text):
    out = ['"']
    for ch in text:
        code = ord(ch)
        if ch == "\\":
            out.append("\\\\")
        elif ch == '"':
            out.append('\\"')
        elif 0x20 <= code < 0x7F:
            out.append(ch)
        else:
            out.append("\\u{%x}" % code)
    out.append('"')
    return "".join(out)


def form(x):
    if isinstance(x, EncryptedString):
        return "V" + quote(x._ciphertext)
    if x is None:
        return "N"
    if isinstance(x, bool):
        return "T" if x else "F"
    if isinstance(x, int):
        return "I%d" % int(x)
    if isinstance(x, float):
        if x != x:
            return "Dnan"
        return "D" + struct.pack(">d", float(x)).hex()
    if isinstance(x, str):
        trusted = TrustedAsTemplate.is_tagged_on(x)
        return ("S" if trusted else "U") + quote(str(x))
    if isinstance(x, datetime.datetime):
        return "Zt"
    if isinstance(x, datetime.date):
        return "Z" + x.isoformat()
    if isinstance(x, (list, tuple)):
        return "[" + ",".join(form(i) for i in x) + "]"
    if isinstance(x, dict):
        return "{" + ",".join(form(k) + ":" + form(v) for k, v in x.items()) + "}"
    return "E" + type(x).__name__


def read_text(path):
    with open(path, encoding="utf-8", newline="") as handle:
        return handle.read()


def load(text):
    data = TrustedAsTemplate().tag(text)
    return from_yaml(data, "/parity/text.yml")


def result(text):
    try:
        return "OK\n" + form(load(text)) + "\n"
    except RecursionError:
        return "ERR\nRecursionError\n"
    except Exception as exc:  # the class names the cause; the message can hold a part of the text
        return "ERR\n" + type(exc).__name__ + "\n"


def texts(root):
    for base, _dirs, files in sorted(os.walk(root)):
        for name in sorted(files):
            if name.endswith((".yml", ".yaml", ".json")):
                path = os.path.join(base, name)
                yield os.path.relpath(path, root), path


# The characters of YAML that change the structure, and some that must be refused.
ALPHABET = [
    ":", "-", "?", "[", "]", "{", "}", ",", "#", "&", "*", "!", "|", ">", "'", '"', "%", "@", "`", "\t",
    " ", " ", "\n", "\n", "...", "---", "<<", "=", "~", "!unsafe ", "!!str ", "&a ", "*a", "? ", ": ", "- ",
    "yes", "no", "null", "0", "1", "0x1", "0b1", "07", "08", "1_0", ".5", "1e3", "1.0e+3", ".inf", ".nan",
    "2001-12-14", "2001-12-14 10:00:00", "a", "b", "key", "\\", "\\u0041", "\\N", "é", "\u0085", " ",
    " ", "‮", "​", "\x7f", "\x01", "﻿", "\r",
]


def mutate(rng, text):
    chars = list(text)
    for _ in range(rng.choice([1, 1, 2, 3])):
        kind = rng.choice(["insert", "delete", "replace", "swap"])
        at = rng.randrange(len(chars) + 1) if chars else 0
        if kind == "insert" or not chars:
            chars[at:at] = list(rng.choice(ALPHABET))
        elif kind == "delete" and at < len(chars):
            del chars[at]
        elif kind == "replace" and at < len(chars):
            chars[at:at + 1] = list(rng.choice(ALPHABET))
        elif kind == "swap" and at + 1 < len(chars):
            chars[at], chars[at + 1] = chars[at + 1], chars[at]
    return "".join(chars)


def command_gen(fixtures, out, count, seed):
    rng = random.Random(seed)
    corpus = []
    for rel, path in texts(fixtures):
        text = read_text(path)
        if len(text) <= 4000:
            corpus.append(text)
    target = os.path.join(out, "mut")
    os.makedirs(target, exist_ok=True)
    for number in range(count):
        text = mutate(rng, rng.choice(corpus))
        with open(os.path.join(target, "%05d.yml" % number), "w", encoding="utf-8", newline="") as handle:
            handle.write(text)


LINE_ENDS = {"\u0085": "\n", "\u2028": "\n", "\u2029": "\n"}


def command_tree(fixtures, out, name):
    base = os.path.join(out, name)
    for root, prefix in ((fixtures, "fixtures"), (os.path.join(out, "mut"), "mut")):
        if not os.path.isdir(root):
            continue
        for rel, path in texts(root):
            target = os.path.join(base, prefix, rel + ".txt")
            os.makedirs(os.path.dirname(target), exist_ok=True)
            text = read_text(path)
            with open(target, "w", encoding="utf-8") as handle:
                handle.write(result(text))
            if rel.startswith("line-ends" + os.sep):
                # The same text with a U+000A in place of each YAML 1.1 line end.
                with open(target[:-4] + ".nl.txt", "w", encoding="utf-8") as handle:
                    handle.write(result(text.translate(str.maketrans(LINE_ENDS))))


def main(argv):
    if len(argv) == 6 and argv[1] == "gen":
        command_gen(argv[2], argv[3], int(argv[4]), int(argv[5]))
    elif len(argv) == 5 and argv[1] == "tree":
        command_tree(argv[2], argv[3], argv[4])
    else:
        print(__doc__)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))

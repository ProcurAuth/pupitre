# SPDX-License-Identifier: MIT OR Apache-2.0
"""The search for secrets (8.12 row Acceptance, 11.16).

After a scenario the harness reads the store, the run folder, the logs and the process environments. It searches them
for the private key, the passphrase and the vault password. None may be found.

The private key is searched in each form that a leak could take: the bytes, their hexadecimal text, their base64 text at
the three alignments, and the lines of the key file (encrypted and not encrypted). The reader of the OpenSSH key format
is small and reads only the format with no cipher, which the harness makes from its own test keys.
"""
import base64
import json
import os
import struct

MIN_PATTERN = 12


class KeyFormatError(ValueError):
    """The text is not an OpenSSH private key with the cipher `none`."""


class _Reader:
    def __init__(self, data: bytes) -> None:
        self.data = data
        self.pos = 0

    def take(self, count: int) -> bytes:
        if count < 0 or self.pos + count > len(self.data):
            raise KeyFormatError("the key is cut short")
        out = self.data[self.pos : self.pos + count]
        self.pos += count
        return out

    def u32(self) -> int:
        return struct.unpack(">I", self.take(4))[0]

    def string(self) -> bytes:
        return self.take(self.u32())


def key_secrets(plain_text: str) -> list:
    """The secret byte strings of an OpenSSH private key with the cipher `none`.

    Ed25519: the seed and the 64 bytes seed + public key. ECDSA: the scalar. RSA: `d`, `p`, `q` and `iqmp`.
    """
    lines = [l for l in plain_text.strip().splitlines() if l and not l.startswith("-----")]
    raw = base64.b64decode("".join(lines))
    magic = b"openssh-key-v1\x00"
    if not raw.startswith(magic):
        raise KeyFormatError("no OpenSSH magic")
    r = _Reader(raw[len(magic) :])
    cipher, kdf, _options = r.string(), r.string(), r.string()
    if cipher != b"none" or kdf != b"none":
        raise KeyFormatError("the key is encrypted")
    if r.u32() != 1:
        raise KeyFormatError("one key only")
    r.string()  # the public blob
    body = _Reader(r.string())
    if body.u32() != body.u32():
        raise KeyFormatError("the check integers differ")
    kind = body.string().decode("ascii")
    secrets = []
    if kind == "ssh-ed25519":
        body.string()
        private = body.string()
        secrets += [private[:32], private]
    elif kind.startswith("ecdsa-sha2-"):
        body.string()
        body.string()
        secrets.append(_mpint(body.string()))
    elif kind == "ssh-rsa":
        for _ in range(3):  # n, e, d: only d is secret
            value = body.string()
        secrets.append(_mpint(value))
        iqmp, p, q = body.string(), body.string(), body.string()
        secrets += [_mpint(p), _mpint(q), _mpint(iqmp)]
    else:
        raise KeyFormatError("key type %s" % kind)
    return [s for s in secrets if len(s) >= MIN_PATTERN]


def _mpint(value: bytes) -> bytes:
    return value.lstrip(b"\x00")


def byte_patterns(secret: bytes) -> list:
    """The forms of a byte string that a leak can take: raw, hexadecimal and base64 at the three alignments."""
    patterns = {secret, secret.hex().encode(), secret.hex().upper().encode()}
    for offset in range(3):
        encoded = base64.b64encode(bytes(offset) + secret).decode()
        # Keep the characters whose six bits all come from the secret: they do not depend on the bytes around it.
        start = -(-offset * 8 // 6)
        end = (offset + len(secret)) * 8 // 6
        text = encoded[start:end]
        if len(text) >= MIN_PATTERN:
            patterns.add(text.encode())
    return sorted(patterns)


def text_patterns(text: str) -> list:
    """The forms of a text secret: the bytes, the JSON escape and the hexadecimal text."""
    raw = text.encode("utf-8")
    patterns = {raw, raw.hex().encode(), json.dumps(text).encode()[1:-1]}
    return sorted(patterns)


def key_file_patterns(key_text: str) -> list:
    """The long lines of a key file. A line of the encrypted file or of the plain file is a leak of the key."""
    return sorted({l.encode() for l in key_text.splitlines() if len(l) >= 40 and not l.startswith("-----")})


class Secrets:
    """The named patterns of one lab. `name` is shown in a finding, never the pattern."""

    def __init__(self) -> None:
        self.items: list = []  # (name, bytes)

    def add_patterns(self, name: str, patterns) -> None:
        for pattern in patterns:
            if len(pattern) >= MIN_PATTERN:
                self.items.append((name, pattern))

    def add_key(self, name: str, encrypted_text: str, plain_text: str, public_text: str = "") -> None:
        """Add the patterns of a key. A line of a key file that lies in the public key text is no secret: the file holds the public blob."""
        for secret in key_secrets(plain_text):
            self.add_patterns(name + " (private key)", byte_patterns(secret))
        lines = key_file_patterns(encrypted_text) + key_file_patterns(plain_text)
        self.add_patterns(name + " (key file line)", [l for l in lines if l.decode() not in public_text])

    def add_text(self, name: str, text: str) -> None:
        self.add_patterns(name, text_patterns(text))

    def find(self, source: str, data: bytes) -> list:
        """The findings in one blob: `source: name` for each secret that the blob holds."""
        found = []
        for name, pattern in self.items:
            if pattern in data:
                finding = "%s: %s" % (source, name)
                if finding not in found:
                    found.append(finding)
        return found

    def find_in_tree(self, root: str, skip=()) -> list:
        """Search each regular file below `root`. `skip` is a list of base names, or a function of the relative path, that the caller allows."""
        found = []
        for base, _dirs, files in os.walk(root):
            for name in files:
                path = os.path.join(base, name)
                if callable(skip):
                    if skip(os.path.relpath(path, root)):
                        continue
                elif name in skip:
                    continue
                if os.path.islink(path):
                    continue
                try:
                    with open(path, "rb") as handle:
                        data = handle.read()
                except OSError:
                    continue
                found += self.find(os.path.relpath(path, root), data)
        return found

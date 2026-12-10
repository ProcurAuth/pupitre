// SPDX-License-Identifier: MIT OR Apache-2.0
// Edit the fields of the container of an OpenSSH key in the tests: the rounds, the cipher name, the public key name.
// These cases cannot come from `ssh-keygen`.

export function containerOf(text) {
  const body = text.split("\n").filter((l) => l && !l.startsWith("-----")).join("");
  const bytes = new Uint8Array(Buffer.from(body, "base64"));
  let at = 15; // "openssh-key-v1\0"
  const u32 = () => { const v = new DataView(bytes.buffer, bytes.byteOffset + at, 4).getUint32(0); at += 4; return v; };
  const str = () => { const n = u32(); const s = bytes.slice(at, at + n); at += n; return s; };
  const cipher = Buffer.from(str()).toString();
  const kdf = Buffer.from(str()).toString();
  const kdfOptions = str();
  const nkeys = u32();
  const publicBlob = str();
  const privateSection = str();
  const tag = bytes.slice(at);
  return { cipher, kdf, kdfOptions, nkeys, publicBlob, privateSection, tag };
}

export function bytesOf(c) {
  const parts = [];
  const u32 = (n) => Uint8Array.of((n >>> 24) & 255, (n >>> 16) & 255, (n >>> 8) & 255, n & 255);
  const str = (b) => { const x = typeof b === "string" ? new TextEncoder().encode(b) : b; parts.push(u32(x.length), x); };
  parts.push(new TextEncoder().encode("openssh-key-v1\0"));
  str(c.cipher); str(c.kdf); str(c.kdfOptions);
  parts.push(u32(c.nkeys));
  str(c.publicBlob); str(c.privateSection);
  parts.push(c.tag);
  return Buffer.concat(parts);
}

export function textOf(c) {
  const b64 = bytesOf(c).toString("base64");
  const lines = b64.match(/.{1,70}/g);
  return "-----BEGIN OPENSSH PRIVATE KEY-----\n" + lines.join("\n") + "\n-----END OPENSSH PRIVATE KEY-----\n";
}

/** The kdf options with other rounds. */
export function withRounds(c, rounds) {
  const salt = c.kdfOptions.slice(4, 4 + new DataView(c.kdfOptions.buffer, c.kdfOptions.byteOffset, 4).getUint32(0));
  const out = Buffer.alloc(4 + salt.length + 4);
  out.writeUInt32BE(salt.length, 0);
  Buffer.from(salt).copy(out, 4);
  out.writeUInt32BE(rounds, 4 + salt.length);
  return { ...c, kdfOptions: new Uint8Array(out) };
}

/** A public blob with another type name and the same rest. */
export function withPublicBlob(c, blob) {
  return { ...c, publicBlob: blob };
}

export function sshString(...items) {
  const parts = [];
  for (const x of items) {
    const b = typeof x === "string" ? new TextEncoder().encode(x) : x;
    const n = Buffer.alloc(4);
    n.writeUInt32BE(b.length);
    parts.push(n, Buffer.from(b));
  }
  return new Uint8Array(Buffer.concat(parts));
}

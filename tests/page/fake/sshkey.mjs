// SPDX-License-Identifier: MIT OR Apache-2.0
// Public keys of OpenSSH and the header of a stored key (11.5), as far as the server reads them (5.25).
import crypto from 'node:crypto';

/** Read the text of a public key: `<type> <base64>`. Gives `{type, blob, bits}` or `null`. */
export function parsePublicKey(text) {
  const m = /^(ssh-ed25519|ssh-rsa|ecdsa-sha2-nistp256|ecdsa-sha2-nistp384) ([A-Za-z0-9+/]+={0,2})$/.exec(text);
  if (!m) return null;
  const blob = Buffer.from(m[2], 'base64');
  let off = 0;
  const str = () => { if (off + 4 > blob.length) throw new Error('short'); const n = blob.readUInt32BE(off); off += 4; if (off + n > blob.length) throw new Error('short'); const s = blob.subarray(off, off + n); off += n; return s; };
  try {
    const t = str().toString('latin1');
    if (t !== m[1]) return null;
    let bits = 0;
    if (t === 'ssh-rsa') { str(); const n = str(); bits = (n.length - (n[0] === 0 ? 1 : 0)) * 8; }
    if (t === 'ssh-ed25519') bits = 256;
    return { type: { 'ssh-ed25519': 'ed25519', 'ssh-rsa': 'rsa', 'ecdsa-sha2-nistp256': 'ecdsa-p256', 'ecdsa-sha2-nistp384': 'ecdsa-p384' }[t], blob, bits };
  } catch { return null; }
}

/** The fingerprint of a public key blob: `SHA256:` and the base64 text of the SHA-256, with no padding (11.4). */
export function fingerprint(blob) {
  return 'SHA256:' + crypto.createHash('sha256').update(blob).digest('base64').replace(/=+$/, '');
}

/** A public key of the type ed25519 made of 32 fixed bytes. The test keys are never real keys. */
export function demoKey(seedByte) {
  const raw = Buffer.alloc(32, seedByte);
  const t = Buffer.from('ssh-ed25519');
  const head = Buffer.alloc(4); head.writeUInt32BE(t.length);
  const kl = Buffer.alloc(4); kl.writeUInt32BE(raw.length);
  const blob = Buffer.concat([head, t, kl, raw]);
  return { text: 'ssh-ed25519 ' + blob.toString('base64'), blob, fingerprint: fingerprint(blob) };
}

/** Make a blob of a stored key (11.5) with a valid header and a ciphertext of fixed bytes. The page of the real server makes the real one. */
export function demoBlob(name, fp, createdAtSeconds) {
  const nameBytes = Buffer.from(name, 'utf8');
  const fpRaw = Buffer.from(fp.slice('SHA256:'.length), 'base64');
  const m = Buffer.alloc(4); m.writeUInt32BE(65536);
  const created = Buffer.alloc(8); created.writeBigUInt64BE(BigInt(createdAtSeconds));
  const header = Buffer.concat([Buffer.from('PUPK'), Buffer.from([1, 1]), m, Buffer.from([3, 1]), Buffer.alloc(16, 7), Buffer.from([1, nameBytes.length]), nameBytes, fpRaw, created]);
  return Buffer.concat([header, Buffer.alloc(12, 9), Buffer.alloc(96, 5)]);
}

/** Check the header of a blob. Gives an array of `{path, message}` (empty when the header is valid). */
export function checkBlob(blob, name, fp) {
  const errors = [];
  if (blob.length > 8192) return [{ path: 'blob', message: 'the blob has more than 8192 bytes' }];
  if (blob.length < 4 + 2 + 4 + 2 + 16 + 2 || blob.subarray(0, 4).toString('latin1') !== 'PUPK') return [{ path: 'blob', message: 'the magic is not PUPK' }];
  if (blob[4] !== 1) errors.push({ path: 'blob', message: 'the version is not 1' });
  if (blob[5] !== 1) errors.push({ path: 'blob', message: 'the kdf is not 1' });
  const m = blob.readUInt32BE(6), t = blob[10], p = blob[11];
  if (m < 19456 || m > 262144 || t < 2 || t > 10 || p !== 1) errors.push({ path: 'blob', message: 'the parameters of the kdf are outside the bounds' });
  if (blob[28] !== 1) errors.push({ path: 'blob', message: 'the aead is not 1' });
  const nl = blob[29]; const n = blob.subarray(30, 30 + nl).toString('utf8');
  if (n !== name) errors.push({ path: 'blob', message: 'the name of the header is not the name of the key' });
  const f = blob.subarray(30 + nl, 62 + nl);
  if (f.length !== 32 || 'SHA256:' + f.toString('base64').replace(/=+$/, '') !== fp) errors.push({ path: 'blob', message: 'the fingerprint of the header is not the fingerprint of the key' });
  return errors;
}

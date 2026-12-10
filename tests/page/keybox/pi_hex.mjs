// SPDX-License-Identifier: MIT OR Apache-2.0
// The hexadecimal digits of the fraction of pi, by the formula of Machin. The Blowfish tables are these digits (11.15).
// The test of bcrypt_pbkdf compares the table of the page with this computation. No other file uses this code.

function arctanInv(x, scale) {
  // arctan(1/x) * scale, with integers.
  const x2 = BigInt(x) * BigInt(x);
  let term = scale / BigInt(x);
  let sum = term;
  let n = 1n;
  let sign = -1n;
  while (term !== 0n) {
    term /= x2;
    n += 2n;
    sum += (sign * term) / n;
    sign = -sign;
  }
  return sum;
}

/** The first `words` 32-bit words of the fraction of pi, as 8 lower-case hexadecimal digits each. */
export function piFractionHex(words) {
  const bits = BigInt(words * 32);
  const guard = 64n;
  const scale = 1n << (bits + guard);
  const pi = 16n * arctanInv(5, scale) - 4n * arctanInv(239, scale);
  const fraction = (pi - 3n * scale) >> guard; // the fraction in `bits` bits
  return fraction.toString(16).padStart(words * 8, "0");
}

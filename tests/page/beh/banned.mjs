// SPDX-License-Identifier: MIT OR Apache-2.0
// Banned strings in the built page. Group: F0 (see sections.json).
// The checks come from the behaviour tests of the first design. Their logic is unchanged.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import { shared } from './common.mjs';

export default async function (h) {
  const { send, ev, sleep, pj, T, open, openH, key, press, click, mouse, center, pill, q1, FP, CHIPTXT, errs, html } = h;
  const { phone, DET, JV, EJ, DEE, MC, RGB, CMD, ARGV, PYRT, inp, hostCheck, untick, TOP, FRQ } = shared(h);
  let r;
// ---- banned strings in the built file
const ALLOWED = ['saved keys', "'saved'", "'region'", 'role: "region"'];
const BANNED = ['alice', 'bruno', 'carol', 'admin', 'operator', 'read-only user', 'Notify me', 'Save', 'Saved', 'Check froze', 'snapshot', 'lease', 'queue', 'Fixed by policy', 'All variables', 'canary', 'Region', 'v_soft', 'fingerprint', '(4.12)', 'spec D', 'kind guard', 'Unit job', 'Last run', 'latest run'];
// The built file holds the code of the page and the licence of the font. Their technical names are not texts of the screen.
// The check ignores the lines that are only a comment, the identifiers `fingerprint`, `queue` and `region` of the code,
// and the word `released` of the font licence. Each pattern is narrow: a text of the screen with these words still fails.
const ALLOWED_CODE = [/^[ \t]*(\/\/|\/\*|\*).*$/gm, /\bfingerprint(Bytes)?(?=\s*[:(,)=}.;|])/g, /\bqueue\b(?=\s*(=|\.then))/g, /\bregion\b(?=\s*[=.;)|,&!])/g, /\breleased (under|by)\b/g];
const strip = h => ALLOWED_CODE.reduce((s, r) => s.replace(r, ''), ALLOWED.reduce((s, a) => s.split(a).join(''), h));
const hits = BANNED.filter(b => strip(html).includes(b));
T('banned strings in the built file: 0 (' + BANNED.length + ' strings, case-sensitive; the key words store, vault, passphrase, one-shot are allowed now)', hits.length === 0, hits);
const low = strip(html).toLowerCase();
const hitsLow = BANNED.map(b => b.toLowerCase()).filter(b => low.includes(b));
T('banned strings, case-insensitive: 0', hitsLow.length === 0, hitsLow);
T('page size under 1 MB (' + html.length + ' bytes)', html.length < 1000000, html.length);

}

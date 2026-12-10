// SPDX-License-Identifier: MIT OR Apache-2.0
// No error in the console. Group: F0 (see sections.json).
// The checks come from the behaviour tests of the first design. Their logic is unchanged.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import { shared } from './common.mjs';

export default async function (h) {
  const { send, ev, sleep, pj, T, open, openH, key, press, click, mouse, center, pill, q1, FP, CHIPTXT, errs, html } = h;
  const { phone, DET, JV, EJ, DEE, MC, RGB, CMD, ARGV, PYRT, inp, hostCheck, untick, TOP, FRQ } = shared(h);
  let r;
// ---- console
T('no console error or exception during the whole run', errs.length === 0, errs.slice(0, 5));
}

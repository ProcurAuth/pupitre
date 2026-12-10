// SPDX-License-Identifier: MIT OR Apache-2.0
// The lines of the terminal (12.11, 12.24): control characters, banners, results, the recap and the plain-text copy.
import assert from 'node:assert/strict';
import test from 'node:test';
import { commandBlock, outputLines, plainText, visible } from '../../../../web/js/terminal/lines.js';

test('each control character shows as a visible symbol', () => {
  assert.equal(visible('a\u001b[31mb\u0000c\u007fd'), 'a␛[31mb␀c␡d');
  assert.equal(visible('tab\there'), 'tab␉here');
});

test('a result line gets its kind and its host', () => {
  const lines = outputLines('PLAY [update] ***\n\nTASK [Find] ***\nok: [web-01]\nchanged: [db-01] => {"x": 1}\nfatal: [web-01]: FAILED! => {"msg": "no"}\n');
  const kinds = lines.map((l) => l.k);
  assert.ok(kinds.includes('play') && kinds.includes('task') && kinds.includes('ok') && kinds.includes('changed') && kinds.includes('fatal'));
  assert.equal(lines.find((l) => l.k === 'changed').h, 'db-01');
  assert.equal(lines.find((l) => l.k === 'fatal').h, 'web-01');
});

test('the recap pads the host column and keeps the counts', () => {
  const lines = outputLines('PLAY RECAP ***\nweb-01 : ok=3 changed=1 unreachable=0 failed=0 skipped=2 rescued=0 ignored=0\n');
  const recap = lines.find((l) => l.k === 'recap');
  assert.ok(recap);
  assert.match(recap.t, /^web-01\s+: ok=3\s+changed=1\s+unreachable=0\s+failed=0\s+skipped=2/);
});

test('an output with a control character has no raw control character in any line', () => {
  const lines = outputLines('ok: [web-01]\nmsg \u001b[1mbold\u001b[0m\n');
  for (const l of lines) assert.doesNotMatch(l.t, /[\u0000-\u0008\u000b-\u001f\u007f]/);
});

test('the plain text has the command first, with its backslashes, and no colour code', () => {
  const cmd = commandBlock('ansible-playbook \\\n  -i inventories/staging/hosts.yml \\\n  playbooks/a.yml');
  const text = plainText([...cmd, ...outputLines('PLAY [a] ***\nok: [web-01]\n')]);
  assert.match(text, /^ansible-playbook \\\n/);
  assert.doesNotMatch(text, /\u001b/);
});

test('the host filter keeps the lines of the host and the lines with no host', () => {
  const lines = outputLines('PLAY [a] ***\nok: [web-01]\nok: [db-01]\n');
  const text = plainText(lines, 'db-01');
  assert.match(text, /db-01/);
  assert.doesNotMatch(text, /web-01/);
  assert.match(text, /PLAY \[a\]/);
});

test('the plain text keeps the star fill of a banner as the output has it', () => {
  const stars = '*'.repeat(40);
  const text = plainText(outputLines(`PLAY [a] ${stars}\nTASK [t] ${stars}\nPLAY RECAP ${stars}\n`));
  assert.match(text, new RegExp(`^PLAY \\[a\\] \\*{40}\\nTASK \\[t\\] \\*{40}\\nPLAY RECAP \\*{40}\\n$`));
});

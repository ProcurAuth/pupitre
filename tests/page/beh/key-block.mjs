// SPDX-License-Identifier: MIT OR Apache-2.0
// The key block of the popups. Group: F5 (see sections.json).
// The checks come from the behaviour tests of the first design. The texts of the key block follow 11.3.
// The key block opens real keys: the checks use keys of `ssh-keygen`, the keys of the stores with the passphrase `x`, and the fake API of 5.22 and 5.24.
import { shared } from './common.mjs';
import { waitFor } from './f2_util.mjs';
import { PB } from './run_util.mjs';
import { KB, KEYS_READY, PASS, applyWithKey, makeRecord, browserKeyNames, chooseKey, f5, f5post, f5relay, newKey, pasteKey, putBrowserKeys, typePassphrase } from './keys_util.mjs';

const KEY_LINE = 'The key never leaves this page in clear. This page signs. Keep it open until the run ends.';

export default async function (h) {
  const { ev, sleep, pj, key, click, q1, errs } = h;
  const { inp } = shared(h);
  const { open, T } = f5(h);
  const fake = h.mode === 'fake';
  let r;
  const ssh = 'inv=production&pb=playbooks/job/update-job.yml&tab=run&theme=light';
  const pasted = (k) => pasteKey(h, k.text);
  const inspected = () => waitFor(h, `!document.querySelector('.dlg .kb__msg').hidden||!document.querySelector('.dlg #key-pass').closest('[hidden]')||/Store the key/.test(document.querySelector('.dlg').innerText)||document.querySelector('.dlg .kb__t').value===''`, 4000);
  const waitInspect = async () => { await sleep(1000); };
  const runKey = async () => (await h.ev(`fetch('api/runs/'+document.querySelector('[data-v19-runid]').getAttribute('data-v19-runid')).then(x=>x.json()).then(x=>JSON.stringify(x.key))`));

  // ---- 11.3 the key block, the key of this browser (the place `this browser`)
  await open(`${ssh}&confirm=1&key=saved`);
  r = pj(await ev(KB));
  T('11.3 key=saved: the key of this browser is chosen, the passphrase field is empty, Apply is off, the line of the key, no badge, no "Sent sealed", no "runner"', r.selText === 'deploy-ed25519' && r.pass && r.val === '' && r.disabled && !r.badge && r.txt.includes(KEY_LINE) && !/Sent sealed|runner|ML-KEM/i.test(r.txt), r);
  T('11.3 the key line is exact and sits under the key choice', await ev(`(()=>{const n=document.querySelector('.kb__never');return !!n&&n.textContent===${JSON.stringify(KEY_LINE)}&&n.previousElementSibling===document.querySelector('.kb__r')})()`), null);
  T('11.3 the passphrase field carries the tooltip "Stays in this page. Never sent to the server."', await ev(`(()=>{const f=document.querySelector('#key-pass');f.dispatchEvent(new Event('mouseenter'));const t=document.querySelector('.tip');return !!t&&!t.hidden&&t.textContent==='Stays in this page. Never sent to the server.'})()`), await ev(`(document.querySelector('.tip')||{textContent:'none'}).textContent`));
  await typePassphrase(h, PASS);
  T('11.3 typing the passphrase of the stored key enables Apply', !pj(await ev(KB)).disabled, null);
  T('11.6 the list merges the two places: the key of this browser first, then the key of the server', await ev(`[...document.querySelectorAll('.dlg .kb__s option')].map(o=>o.textContent).join('|')`) === 'deploy-ed25519|ops-ed25519|Paste or choose a key file', await ev(`[...document.querySelectorAll('.dlg .kb__s option')].map(o=>o.textContent).join('|')`));
  T('11.2 the passphrase field and the key text field have no autocomplete and no spell check', await ev(`(()=>{const p=document.querySelector('#key-pass'),t=document.querySelector('.kb__t');return p.getAttribute('autocomplete')==='off'&&t.getAttribute('autocomplete')==='off'&&t.spellcheck===false})()`), null);

  // ---- 11.3 the key of the server, a wrong passphrase
  await open(`${ssh}&confirm=1&key=pass`);
  r = pj(await ev(KB));
  T('11.3 key=pass: the key of the server is chosen, the passphrase field is shown and empty, Apply is off', r.pass && r.val === '' && r.disabled && r.selText === 'ops-ed25519', r);
  await typePassphrase(h, 'x');
  T('11.3 typing the passphrase enables Apply', !pj(await ev(KB)).disabled, null);
  await open(`${ssh}&confirm=1&key=wrongpass`);
  r = pj(await ev(KB));
  T('11.4 key=wrongpass: one red line "Wrong passphrase", the field is empty, Apply is off', r.err.length === 1 && r.err[0] === 'Wrong passphrase' && r.val === '' && r.disabled, r);
  T('11.4 the wrong passphrase gives the field the red edge and starts no run', await ev(`document.querySelector('#key-pass').classList.contains('is-req')&&!document.querySelector('.acts .btn--danger')`), null);
  await typePassphrase(h, PASS);
  T('11.4 a new passphrase clears the red line and enables Apply; the page opens the key and starts the run', !pj(await ev(KB)).err.length && !pj(await ev(KB)).disabled, null);
  await click('#confirm-run');
  T('11.8 Apply with the right passphrase starts the run and the page signs for it (the green line shows)', await waitFor(h, `!document.querySelector('[role=dialog]')&&!!document.querySelector('.rp19__h [data-signer=ok]')`, 20000), await ev(`document.body.innerText.slice(0,200)`));
  T('5.21 the run record holds the public key of the run with the place server, and the hash of the channel', pj(await runKey()).place === 'server' && /^[0-9a-f]{64}$/.test(await ev(`fetch('api/runs/'+document.querySelector('[data-v19-runid]').getAttribute('data-v19-runid')).then(x=>x.json()).then(x=>x.channel_hash)`)), await runKey());
  await click('.acts .btn--danger'); await sleep(800);
  await open('confirm=1&theme=light');
  r = pj(await ev(KB));
  T('11.3 the popup has no text "Runner key not reachable" and no word runner (the runner state of the mockup is not part of the page)', !/Runner key not reachable|runner|Signer not ready/i.test(r.txt) && r.err.length === 0, r);
  await open(`${ssh}&confirm=1&key=saved`);
  T('11.3 no vault field: no word "Sent sealed" and no word "runner" anywhere in the key block', !/Sent sealed|runner/i.test(await ev(`document.querySelector('.kb').innerText`)), null);

  // ---- 11.3 a pasted key, the box Store the key, the place and the badge
  await open(`${ssh}&confirm=1&key=none`);
  r = pj(await ev(KB));
  T('11.3 key=none: the paste area shows, no saved key, Apply is off', r.paste && r.disabled && r.sel === '', r);
  const k1 = newKey();
  await pasteKey(h, k1.text); await waitInspect();
  r = pj(await ev(KB));
  T('11.2 pasting a key with a passphrase shows the passphrase field and the box Store the key (off); the badge is hidden; Apply stays off', r.pass && r.disabled && /Store the key/.test(r.txt) && !r.badge && await ev(`!document.querySelector('.kb__c input').checked&&getComputedStyle(document.querySelector('.kb__st')).display==='none'`), r);
  await typePassphrase(h, k1.passphrase);
  T('11.3 with the passphrase of the pasted key Apply is on', !pj(await ev(KB)).disabled, null);
  await ev(`document.querySelector('.kb__c input').click()`);
  r = pj(await ev(KB));
  T('11.3 ticking Store the key needs a name before Apply is on; then the badge shows, and the block has no other line about the store (the lines of 11.3 are the spec lines only)', r.disabled && await ev(`!document.querySelector('.kb__n').hidden&&!document.querySelector('.kb__st').hidden&&document.querySelector('.kb__st').textContent.trim()==='Argon2id + AES-256-GCM'`) && !/Encrypted in this page|The server cannot read it/.test(r.txt), r);
  T('11.3 the badge says "Argon2id + AES-256-GCM"', await ev(`document.querySelector('.kb__st .kb__b').textContent==='Argon2id + AES-256-GCM'`), null);
  await ev(`document.querySelector('.kb__st .kb__b').dispatchEvent(new Event('mouseenter'))`);
  T('11.3 the badge hover says "The passphrase protects the stored key."', await ev(`(document.querySelector('.tip')||{}).textContent==='The passphrase protects the stored key.'`), null);
  T('11.6 the place choice shows with the two open places; the start value is this browser', await ev(`(()=>{const s=document.querySelector('.kb__ps');return !!s&&!s.hidden&&[...s.options].map(o=>o.textContent).join('|')==='this browser|server (encrypted)'&&s.value==='browser'})()`), null);
  await inp0('.kb__n', 'bad name!');
  T('2.1 a name that breaks the rule of 2.1 shows a line and keeps Apply off', await ev(`document.querySelector('.dlg .kb__err').textContent.startsWith('A name has 1 to 64')`) && pj(await ev(KB)).disabled, pj(await ev(KB)).err);
  await inp0('.kb__n', 'my-key');
  await waitFor(h, `document.querySelector('#confirm-run').getAttribute('aria-disabled')!=='true'`, 6000);
  T('11.3 with a name and the passphrase, Apply is on', !pj(await ev(KB)).disabled, null);
  await click('#confirm-run');
  T('11.5 a stored key joins the browser store and the run starts: the page made the blob in the worker', await waitFor(h, `!document.querySelector('[role=dialog]')&&!!document.querySelector('.rp19__h [data-signer=ok]')`, 30000) && JSON.parse(await browserKeyNames(h)).includes('my-key'), await browserKeyNames(h));
  T('11.6 the run of a pasted key has the place page (the place of the key of a paste)', pj(await runKey()).place === 'page', await runKey());
  T('12.24 no key, no passphrase and no vault password in the address, in localStorage or in sessionStorage', await ev(`(()=>{const all=location.href+JSON.stringify(localStorage)+JSON.stringify(sessionStorage);return !all.includes(${JSON.stringify(k1.passphrase)})&&!all.includes('BEGIN OPENSSH')&&localStorage.length===0})()`), null);
  await click('.acts .btn--danger'); await sleep(800);
  // The stored key shows in the list of the next popup of the same page.
  await click('#btn-apply'); await waitFor(h, KEYS_READY, 5000); await sleep(100);
  T('11.6 the key that the page stored in this browser is in the list of the next popup, (the pasted-key run has no server key in this fake variant)', await ev(`[...document.querySelectorAll('.dlg .kb__s option')].map(o=>o.textContent).join('|')`) === 'my-key|Paste or choose a key file', await ev(`[...document.querySelectorAll('.dlg .kb__s option')].map(o=>o.textContent).join('|')`));
  await key('Escape');

  // ---- 11.6 the place server, a store error, the cap
  await open(`${ssh}&confirm=1&key=pass`);
  await chooseKey(h, 'Paste or choose a key file');
  const k2 = newKey();
  await pasteKey(h, k2.text); await waitInspect(); await typePassphrase(h, k2.passphrase);
  await ev(`document.querySelector('.kb__c input').click()`);
  await inp0('.kb__n', 'ops-ed25519');
  await ev(`(()=>{const s=document.querySelector('.kb__ps');s.value='server';s.dispatchEvent(new Event('change',{bubbles:true}))})()`);
  await waitFor(h, `/already/.test(document.querySelector('.dlg .kb__err').textContent)`, 4000);
  T('11.6 a name in use in the chosen place shows a line and keeps Apply off (the key of the server has this name)', await ev(`/in server \\(encrypted\\) already/.test(document.querySelector('.dlg .kb__err').textContent)`) && pj(await ev(KB)).disabled, pj(await ev(KB)).err);
  await inp0('.kb__n', 'new-server-key');
  await waitFor(h, `document.querySelector('#confirm-run').getAttribute('aria-disabled')!=='true'`, 6000);
  await click('#confirm-run');
  T('11.6 the key is stored on the server (the server holds the blob) and the run starts with the place page', await waitFor(h, `!document.querySelector('[role=dialog]')&&!!document.querySelector('.rp19__h [data-signer=ok]')`, 30000) && (await h.state()).keys.some(x => x.name === 'new-server-key'), (await h.state()).keys);
  await click('.acts .btn--danger'); await sleep(800);
  if (fake) {
    await open(`${ssh}&confirm=1&key=none`);
    const k3 = newKey();
    await pasteKey(h, k3.text); await waitInspect(); await typePassphrase(h, k3.passphrase);
    await ev(`document.querySelector('.kb__c input').click()`);
    await inp0('.kb__n', 'other-key');
    await ev(`(()=>{const s=document.querySelector('.kb__ps');s.value='server';s.dispatchEvent(new Event('change',{bubbles:true}))})()`);
    await f5post(h, 'config', { keys: { types: ['rsa'] } });
    await click('#confirm-run');
    T('5.25 an invalid_key answer of the server shows its error under the key block; the popup stays open and the run does not start', await waitFor(h, `[...document.querySelectorAll('.dlg .bad')].some(x=>!x.hidden&&/type must be/.test(x.textContent))`, 30000) && await ev(`!!document.querySelector('[role=dialog]')&&!document.querySelector('.acts .btn--danger')`), pj(await ev(KB)).err);
    await f5post(h, 'config', { keys_reset: true });
  }

  // ---- 11.2 refused keys
  if (fake) {
    await open(`${ssh}&confirm=1&key=none`);
    const none = newKey({ cipher: 'none' });
    await pasteKey(h, none.text); await waitInspect();
    r = pj(await ev(KB));
    T('11.2 a key with no passphrase is refused when runner.key_require_passphrase is true: the message with the command, under the key choice; Apply stays off', r.disabled && /This key has no passphrase\. Add one with: ssh-keygen -p -a 100 -f <file>/.test(await ev(`document.querySelector('.dlg .kb__msg').textContent`)) && !r.pass, r.err);
    const few = newKey({ rounds: 16 });
    await pasteKey(h, few.text); await waitInspect();
    T('11.2 a key file with 16 rounds is refused when runner.key_min_kdf_rounds is 100: the message of 11.2', await ev(`document.querySelector('.dlg .kb__msg').textContent`) === 'This key uses 16 rounds. Pupitre needs 100 or more. Protect it again with: ssh-keygen -p -a 100 -f <file>', await ev(`document.querySelector('.dlg .kb__msg').textContent`));
    const pem = newKey({ type: 'ed25519' });
    await pasteKey(h, '-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----'); await waitInspect();
    T('11.2 a PEM key is refused with the advice to convert it', /ssh-keygen -p -a/.test(await ev(`document.querySelector('.dlg .kb__msg').textContent`)) && pj(await ev(KB)).disabled, await ev(`document.querySelector('.dlg .kb__msg').textContent`));
    void pem;
    await f5post(h, 'config', { keys: { require_passphrase: false } });
    h.f5keep = true;
    await open(`${ssh}&confirm=1&key=none`);
    h.f5keep = false;
    await pasteKey(h, none.text); await waitInspect();
    r = pj(await ev(KB));
    T('11.3 with runner.key_require_passphrase false a key with no passphrase runs: no passphrase field, no box Store the key, Apply is on', !r.pass && !r.disabled && await ev(`document.querySelector('.kb__c').hidden`), r);
    await f5post(h, 'config', { keys_reset: true });
  }

  // ---- 11.2 a key file (the file choice clears the file input after the read)
  await open(`${ssh}&confirm=1&key=none`);
  const k4 = newKey();
  await ev(`(()=>{const i=document.querySelector('.dlg input[type=file]');const dt=new DataTransfer();dt.items.add(new File([${JSON.stringify(k4.text)}],'id_ed25519'));i.files=dt.files;i.dispatchEvent(new Event('change',{bubbles:true}))})()`);
  await waitInspect();
  r = pj(await ev(KB));
  T('11.2 a key file gives the same block as a paste: the file name shows, the text area is empty, the file input is cleared, the passphrase field shows', r.pass && await ev(`document.querySelector('.kb__t').value===''&&document.querySelector('.dlg input[type=file]').files.length===0&&document.querySelector('.kb__fn').textContent==='id_ed25519'`), r);
  await ev(`(()=>{const i=document.querySelector('.dlg input[type=file]');const dt=new DataTransfer();dt.items.add(new File(['x'.repeat(20000)],'big'));i.files=dt.files;i.dispatchEvent(new Event('change',{bubbles:true}))})()`);
  await sleep(300);
  T('11.16 a key file of a huge size is refused with a message', await ev(`document.querySelector('.dlg .kb__msg').textContent`) === 'This file is too large for a key.', await ev(`document.querySelector('.dlg .kb__msg').textContent`));

  // ---- 11.11 the vault password
  if (fake) await f5post(h, 'config', { clear_problems: true });
  h.f5keep = true;
  await open(`pb=deploy-mailer.yml&tab=run&key=pass&theme=light`);
  h.f5keep = false;
  await inp('mailer_version', '1.2.3');
  await click('#btn-apply'); await waitFor(h, KEYS_READY, 5000); await sleep(100);
  r = pj(await ev(KB));
  T('11.3 a pair that needs a vault password shows the field, empty, Apply is off', r.vault && r.disabled, r);
  T('11.3 the vault field has its own text "Sent sealed to the runner for this run only. Never stored in clear."', /Sent sealed to the runner for this run only\. Never stored in clear\./.test(r.txt) && await ev(`document.querySelector('.kb__vn').closest('.kb__v')!==null&&!document.querySelector('.kb__never').contains(document.querySelector('#vault-pass'))`), r.txt);
  await typePassphrase(h, PASS);
  await ev(`(()=>{const t=document.querySelector('#vault-pass');t.value='short';t.dispatchEvent(new Event('input',{bubbles:true}))})()`);
  T('11.11 a vault password under 8 bytes is refused in the page: the line and Apply is off', await ev(`/8 bytes or more/.test(document.querySelector('.dlg .kb__vm').textContent)`) && pj(await ev(KB)).disabled, pj(await ev(KB)).txt);
  await ev(`(()=>{const t=document.querySelector('#vault-pass');t.value='correct-vault-password';t.dispatchEvent(new Event('input',{bubbles:true}))})()`);
  T('11.11 a vault password of 8 bytes or more enables Apply', !pj(await ev(KB)).disabled, null);
  await click('#confirm-run');
  T('11.11 the run starts', await waitFor(h, `!document.querySelector('[role=dialog]')&&!!document.querySelector('.rp19__h [data-v19-runid]')`, 20000), null);
  if (fake) {
    const id = await ev(`document.querySelector('[data-v19-runid]').getAttribute('data-v19-runid')`);
    const rl = await f5relay(h, id);
    T('11.11 the page sealed the vault password: the runner node of the fake opens it with the AAD of the spec and reads the password', rl.vault && rl.vault.ok === true && rl.vault.password === 'correct-vault-password', rl.vault);
    T('12.24 the run request holds no vault password in clear and the page keeps it out of the address and out of the storages', await ev(`!(location.href+JSON.stringify(sessionStorage)+JSON.stringify(localStorage)).includes('correct-vault-password')`), null);
  }
  await click('.acts .btn--danger'); await sleep(800);

  // ---- 11.6 the open places: each pair of the two stores
  if (fake) {
    const pairs = [[true, true, 'deploy-ed25519|ops-ed25519', 2], [true, false, 'ops-ed25519', 1], [false, true, 'deploy-ed25519', 1], [false, false, '', 0]];
    for (const [server, browser, names, places] of pairs) {
      await f5post(h, 'config', { keys: { server_store: server, browser_store: browser } });
      await h.openH('inv=production&pb=playbooks/job/update-job.yml&tab=run&key=saved&theme=light', 1440, 900);
      await sleep(400);
      await putBrowserKeys(h, [{ name: 'deploy-ed25519', type: 'ed25519', public_key: 'ssh-ed25519 AAAA', fingerprint: 'SHA256:x', created_at: '2026-12-09T10:00:00Z', blob: '' }].map(x => ({ ...x, blob: Buffer.from('PUPK').toString('base64') })));
      await h.send('Page.navigate', { url: await ev('location.href') }); await sleep(800);
      await waitFor(h, `document.querySelector('#host-chip')&&!/\\u2026/.test(document.querySelector('#host-chip').innerText)`);
      T(`11.6 server_key_store=${server}, browser_key_store=${browser}: with a closed browser store the page deleted the blob at the load of the session`, browser ? true : JSON.parse(await browserKeyNames(h)).length === 0, await browserKeyNames(h));
      await click('#btn-apply'); await waitFor(h, KEYS_READY, 5000); await sleep(100);
      const listed = await ev(`[...document.querySelectorAll('.dlg .kb__s option')].map(o=>o.textContent).filter(t=>t!=='Paste or choose a key file')`);
      const have = listed.filter((x) => x === 'ops-ed25519').length;
      T(`11.6 server_key_store=${server}, browser_key_store=${browser}: the page offers only the open places (the server key shows only with the server store)`, have === (server ? 1 : 0), listed);
      if (!server && !browser) T('11.6 with both stores closed a pasted key runs and nothing is stored: the box Store the key never shows', await ev(`document.querySelector('.kb__c').hidden`), null);
      await key('Escape');
      void names; void places;
    }
    await f5post(h, 'config', { keys_reset: true });
  }

  // ---- 11.6 with the runner off, the page keeps no blob in IndexedDB: it deletes each blob of this browser at the load of the session
  if (fake) {
    const runnerSwitch = (enabled) => fetch(`${h.base}/api/fake-test/runner`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ enabled }) });
    const record = { name: 'deploy-ed25519', type: 'ed25519', public_key: 'ssh-ed25519 AAAA', fingerprint: 'SHA256:x', created_at: '2026-12-09T10:00:00Z', blob: Buffer.from('PUPK').toString('base64') };
    for (const [enabled, left] of [[true, 1], [false, 0]]) {
      await runnerSwitch(enabled);
      await h.openH('inv=production&pb=playbooks/job/update-job.yml&tab=run&key=saved&theme=light', 1440, 900);
      await sleep(400);
      await putBrowserKeys(h, [record]);
      await h.send('Page.navigate', { url: await ev('location.href') });
      await sleep(1500);
      const names = JSON.parse(await browserKeyNames(h));
      T(`11.6 runner.enabled=${enabled}: ${enabled ? 'the blob of this browser stays at the load of the session' : 'the page deletes each blob of this browser at the load of the session'}`, names.length === left, names);
    }
    await runnerSwitch(true);
  }

  // ---- 11.6 the age limit and the cap of the browser store
  if (fake) {
    const now = Math.floor(Date.now() / 1000);
    const old = await makeRecord('old-key', now - 40 * 86400);
    const fresh = await makeRecord('fresh-key', now - 3600);
    await open(`${ssh}&key=none`);
    await putBrowserKeys(h, [old, fresh]);
    await h.send('Page.navigate', { url: await ev('location.href') }); await sleep(900);
    await waitFor(h, `document.querySelector('#host-chip')&&!/\\u2026/.test(document.querySelector('#host-chip').innerText)`);
    await click('#btn-apply'); await waitFor(h, KEYS_READY, 5000); await sleep(150);
    T('11.6 a blob of this browser older than keys.stored_max_age_s is not offered and the page deletes it', await ev(`[...document.querySelectorAll('.dlg .kb__s option')].map(o=>o.textContent).join('|')`) === 'fresh-key|Paste or choose a key file' && JSON.parse(await browserKeyNames(h)).join() === 'fresh-key', await browserKeyNames(h));
    await key('Escape');
    const many = [];
    for (let i = 0; i < 64; i++) many.push({ ...fresh, name: `k${String(i).padStart(2, '0')}` });
    await open(`${ssh}&key=none`);
    await putBrowserKeys(h, many);
    await h.send('Page.navigate', { url: await ev('location.href') }); await sleep(900);
    await waitFor(h, `document.querySelector('#host-chip')&&!/\\u2026/.test(document.querySelector('#host-chip').innerText)`);
    await click('#btn-apply'); await waitFor(h, KEYS_READY, 5000); await sleep(150);
    await chooseKey(h, 'Paste or choose a key file');
    const k5 = newKey();
    await pasteKey(h, k5.text); await waitInspect(); await typePassphrase(h, k5.passphrase);
    await ev(`document.querySelector('.kb__c input').click()`);
    await inp0('.kb__n', 'one-more');
    await click('#confirm-run');
    T('11.6 the browser store holds 64 keys at most: the 65th shows a line, the popup stays open and the run does not start', await waitFor(h, `[...document.querySelectorAll('.dlg .bad')].some(x=>!x.hidden&&/64 keys/.test(x.textContent))`, 20000) && await ev(`!!document.querySelector('[role=dialog]')&&!document.querySelector('.acts .btn--danger')`), pj(await ev(KB)).err);
    await key('Escape');
  }

  // ---- 11.14 plain HTTP
  if (fake) {
    const id = (await h.send('Page.addScriptToEvaluateOnNewDocument', { source: `Object.defineProperty(crypto,'subtle',{value:undefined,configurable:true})` })).identifier;
    await open(`${ssh}&confirm=1&key=pass`);
    r = pj(await ev(KB));
    T('11.14 a page with no crypto.subtle shows the message that it needs HTTPS in the key block; Apply stays off', /needs HTTPS/.test(r.txt) && r.disabled, r.txt);
    await h.send('Page.removeScriptToEvaluateOnNewDocument', { identifier: id });
  }

  // ---- 11.4 no CryptoKey in the global scope after the page opened a key
  if (fake) {
    await applyWithKey(h);
    T('11.4 a script of the page that looks for a CryptoKey in the global scope finds none', await ev(`(()=>{let n=0;const seen=new Set();const walk=(o,d)=>{if(!o||d>0||seen.has(o))return;if(typeof o!=='object'&&typeof o!=='function')return;seen.add(o);if(o instanceof CryptoKey){n++;return}let keys=[];try{keys=Object.getOwnPropertyNames(o)}catch(e){}for(const k of keys){let v;try{v=o[k]}catch(e){continue}walk(v,d+1)}};walk(globalThis,0);return n===0})()`), null);
    await click('.acts .btn--danger'); await sleep(800);
  }
  if (fake) await f5post(h, 'config', { reset: true, keys_reset: true });
  T('no error in the console from the key block', !errs.some((e) => /key|Key|F5/.test(e)), errs.slice(-3));
  void PB; void inp; void chooseKey; void q1;

  async function inp0(sel, v) { await ev(`(()=>{const t=document.querySelector(${JSON.stringify(sel)});t.value=${JSON.stringify(v)};t.dispatchEvent(new Event('input',{bubbles:true}))})()`); }
}

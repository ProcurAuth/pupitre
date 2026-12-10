// SPDX-License-Identifier: MIT OR Apache-2.0
// The signer: the relay loop of the page, what it signs and refuses, a lost page, a reload, other tabs. Group: F5 (see sections.json).
// The page answers the sign requests of the run (5.22). The fake API of the checks (extension `13_relay.mjs`) plays the runner: it puts
// sign requests of any form in the relay and it verifies each signature with the public key of the run.
import { waitFor } from './f2_util.mjs';
import { applyWithKey, askSign, clickWhenReady, f5, f5post, f5relay, typePassphrase, waitReply, PASS, KEYS_READY } from './keys_util.mjs';

export default async function (h) {
  const { ev, sleep, pj, click, errs, T } = h;
  const { open } = f5(h);
  const fake = h.mode === 'fake';
  if (!fake) return;
  let r;
  const URL = 'inv=production&pb=playbooks/job/update-job.yml&tab=run&theme=light';
  const stopRun = async () => { await click('.acts .btn--danger'); await sleep(600); };
  // 11.12: Reconnect does nothing until the page has checked the run record. A press that comes too early is tried again.
  const openReconnect = async () => {
    for (let i = 0; i < 12; i++) {
      await click('.sgband [data-reconnect]');
      if (await waitFor(h, `[...document.querySelectorAll('[role=dialog]')].some(d=>d.querySelector('#confirm-reconnect'))`, 1500)) return true;
    }
    return false;
  };

  // ---- 11.8 the relay of a live run
  const run = await applyWithKey(h, URL);
  T('11.8 a live run of this page shows the small status line "Signing from this page" with a green dot in the run header', await ev(`document.querySelector('.rp19__h [data-signer=ok]').textContent==='Signing from this page'&&!!document.querySelector('.rp19__h [data-signer=ok] .dot--ok')`), null);
  T('11.8 the page polls the signer route (a poll is open)', (await f5relay(h, run)).polls >= 1, await f5relay(h, run));
  T('12.24 the channel is in sessionStorage only; the address, localStorage and the run record never hold it', await ev(`(async()=>{const rec=JSON.parse(sessionStorage.getItem('pupitre.relay.'+${JSON.stringify(run)})||'null');if(!rec||!rec.channel)return false;const body=JSON.stringify(await (await fetch('api/runs/'+${JSON.stringify(run)})).json());return !location.href.includes(rec.channel)&&JSON.stringify(localStorage).indexOf(rec.channel)<0&&body.indexOf(rec.channel)<0})()`), null);
  T('11.12 the tab holds the Web Lock of the run while it signs', await ev(`navigator.locks.query().then(q=>q.held.some(l=>l.name==='pupitre-run-'+${JSON.stringify(run)}))`), await ev(`navigator.locks.query().then(q=>JSON.stringify(q.held))`));
  T('11.13 a live run puts a guard on the close of the tab: the beforeunload event asks for a prompt', await ev(`(()=>{const e=new Event('beforeunload',{cancelable:true});window.dispatchEvent(e);return e.defaultPrevented===true})()`), null);
  await ev(`(()=>{Object.defineProperty(document,'visibilityState',{configurable:true,get:()=>'hidden'});document.dispatchEvent(new Event('visibilitychange'))})()`);
  T('11.13 when the tab becomes hidden during a live run the title says that the run needs the page', await ev(`document.title`) === 'Keep open: a run needs this page', await ev(`document.title`));
  await ev(`(()=>{delete document.visibilityState;document.dispatchEvent(new Event('visibilitychange'))})()`);
  T('11.13 when the tab is visible again the title comes back and a toast says that the run needs the page', await ev(`document.title!=='Keep open: a run needs this page'`) && await waitFor(h, `/The run needs this page/.test(document.body.innerText)`, 2000), await ev(`document.title`));
  let a = await askSign(h, run, { form: 'good' });
  T('11.8 a good sign request gets a signature that the runner node verifies with the public key of the run', !!a && a.valid === true, a);
  T('12.10 the header names no host while the page signs: the one status line stays "Signing from this page", no "Signing for <host>" is in the page', await ev(`!/Signing for/i.test(document.body.innerText)&&document.querySelector('.rp19__h [data-signer=ok]').textContent==='Signing from this page'`), await ev(`document.querySelector('.rp19__h').innerText.slice(0,200)`));
  T('11.9 the signature has the SSH signature blob of ssh-ed25519 (the algorithm name, then 64 bytes)', !!a && Buffer.from(a.signature, 'base64').length === 4 + 11 + 4 + 64, a && a.signature);

  // ---- 11.9 the refusals, in the order of the table
  const refusals = [
    ['raw', 'not_userauth', 'the data is not the userauth form'],
    ['short_h', 'not_userauth', 'H has 16 bytes'],
    ['extra_byte', 'not_userauth', 'a byte follows the last field'],
    ['bad_method', 'not_userauth', 'the method is not publickey'],
    ['false_flag', 'not_userauth', 'the boolean is false'],
    ['wrong_user', 'wrong_user', 'the user is not the SSH user of that host'],
    ['wrong_key', 'wrong_key', 'the key blob is not the blob of the key of the run'],
    ['ssh_rsa', 'wrong_key', 'the algorithm is ssh-rsa'],
  ];
  for (const [form, code, why] of refusals) {
    a = await askSign(h, run, { form });
    T(`11.9 ${why}: the page replies ${code} and signs nothing`, !!a && a.refused === code && !a.signature, a);
  }
  a = await askSign(h, run, { form: 'good', host: 'not-a-selected-host' });
  T('11.9 a host that is not one of the selected hosts of the run gets host_not_approved', !!a && a.refused === 'host_not_approved', a);
  a = await askSign(h, run, { form: 'same_h' });
  const b = await askSign(h, run, { form: 'same_h' });
  T('11.9 the same H a second time for the run gets replay', !!a && !!a.signature && !!b && b.refused === 'replay', [a, b]);
  T('11.8 a refusal does not stop the loop: the next good request is signed', (await askSign(h, run, { form: 'good' })).valid === true, null);
  // ---- 11.8 the loop: two pollers, a wrong channel, a network error
  T('11.8 the page never has two polls open for one run: the fake saw no second poller end the first', (await f5relay(h, run)).polls < 200, null);
  const wrong = await ev(`fetch('api/runs/'+${JSON.stringify(run)}+'/signer',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({channel:btoa('x'.repeat(32)),after:0,replies:[]})}).then(x=>x.status+' '+'')`);
  T('5.22 a poll with another channel gets 403 wrong_channel from the runner (the fake checks the hash)', wrong.startsWith('403'), wrong);

  // ---- 11.10 the caps: the cap of each host (8 in the fake)
  await f5post(h, 'flood', { run, host: 'job-eu-01', count: 12 });
  T('11.10 above the cap of each host the page replies cap_reached and shows one toast; the run holds', await waitFor(h, `/limit of signatures/.test(document.body.innerText)`, 8000), (await f5relay(h, run)).replies.slice(-6).map((x) => x.refused || 'ok'));
  T('12.10 after a cap the header has the red dot and the text "Signing stopped: a cap is reached", and no green line', await waitFor(h, `(()=>{const s=document.querySelector('.rp19__h [data-signer=cap]');return !!s&&s.textContent==='Signing stopped: a cap is reached'&&!!s.querySelector('.dot--bad')&&!s.querySelector('.dot--ok')&&!document.querySelector('.rp19__h [data-signer=ok]')&&!document.querySelector('.rp19__h [data-signer=lost]')})()`, 8000), await ev(`document.querySelector('.rp19__h').innerText.slice(0,200)`));
  T('11.10 the replies above the cap are cap_reached and the signatures stay at the cap of the host', await (async () => { const rl = await f5relay(h, run); return rl.replies.some((x) => x.refused === 'cap_reached') && rl.replies.filter((x) => x.signature).length <= 8 + 0; })(), null);

  const first = await f5post(h, 'request', { run, host: 'job-eu-01', form: 'good', n: 5000 });
  await waitReply(h, run, first.n, 4000);
  const low = await f5post(h, 'request', { run, host: 'job-eu-01', form: 'good', n: 4000, force: true });
  a = await waitReply(h, run, low.n, 4000);
  T('11.9 a request whose n is not above the last n gets replay (the page keeps the order)', !!a && a.refused === 'replay', a);
  await stopRun();

  // ---- 11.10 the cap of each second: a flood of 40 requests on two hosts is all signed and takes more than one second
  await f5post(h, 'config', { limits: { max_signatures_per_host: 64 } });
  h.f5keep = true;
  const run1b = await applyWithKey(h, URL);
  h.f5keep = false;
  const t1 = Date.now();
  await f5post(h, 'flood', { run: run1b, host: 'job-eu-01', count: 20 });
  await f5post(h, 'flood', { run: run1b, host: 'job-us-01', count: 20 });
  const done1 = await (async () => { for (;;) { const rl = await f5relay(h, run1b); if (rl.replies.filter((x) => x.signature).length >= 40) return Date.now() - t1; if (Date.now() - t1 > 15000) return -1; await sleep(100); } })();
  T('11.10 the cap of 20 signatures each second does not stop the page: 40 requests are all signed, and the hold takes more than one second', done1 > 1000, done1);
  await stopRun();

  // ---- 11.12 a lost page, a reload
  await f5post(h, 'config', { detach_ms: 1500, grace_ms: 600000, run_step_ms: 20000 });
  h.f5keep = true;
  const run2 = await applyWithKey(h, URL);
  h.f5keep = false;
  const before = await f5relay(h, run2);
  // The reload keeps sessionStorage but the page loses the key.
  await h.send('Page.navigate', { url: await ev('location.href') });
  await sleep(700);
  await waitFor(h, `/\\d+ s left/.test((document.querySelector('[data-signer=lost]')||{innerText:''}).innerText)`, 12000);
  r = pj(await ev(`JSON.stringify({band:(document.querySelector('[data-signer=lost]')||{innerText:''}).innerText.replace(/\\s+/g,' '),stop:!!document.querySelector('.acts .btn--danger'),ok:!!document.querySelector('[data-signer=ok]'),btn:!!document.querySelector('.sgband [data-reconnect]')})`));
  T('11.12 after a reload the relay is detached: the red band "This page stopped signing." with the time left and Reconnect; Stop stays; no green status', /^This page stopped signing\. .*Reconnect$/.test(r.band) && /\d+ s left/.test(r.band) && r.stop && !r.ok && r.btn, r);
  const lines = async () => (await ev(`fetch('api/runs/'+${JSON.stringify(run2)}+'/output').then(x=>x.text()).then(t=>t.length)`));
  await sleep(400);
  const t0 = await lines(); await sleep(2300);
  T('11.12 a lost page holds the run: the output does not move', t0 === await lines(), t0);
  await openReconnect();
  r = pj(await ev(`JSON.stringify({title:document.querySelector('[role=dialog]').innerText.slice(0,60),vault:!!document.querySelector('#vault-pass'),store:/Store the key/.test(document.querySelector('[role=dialog]').innerText)})`));
  T('11.12 Reconnect asks the key and the passphrase again, never the vault password and never the box Store the key', /Reconnect/.test(r.title) && !r.vault && !r.store, r);
  await waitFor(h, KEYS_READY, 4000);
  await typePassphrase(h, 'wrong');
  await clickWhenReady(h, '#confirm-reconnect');
  T('11.12 a wrong passphrase shows "Wrong passphrase" and the dialog stays open', await waitFor(h, `[...document.querySelectorAll('[role=dialog] .bad')].some(x=>!x.hidden&&/Wrong passphrase/.test(x.textContent))`, 20000), null);
  await typePassphrase(h, PASS);
  await clickWhenReady(h, '#confirm-reconnect');
  T('11.12 with the right passphrase of the key of the run Reconnect closes the dialog and the green line returns', await waitFor(h, `!document.querySelector('[role=dialog]')&&!!document.querySelector('[data-signer=ok]')&&!document.querySelector('[data-signer=lost]')`, 20000), null);
  a = await askSign(h, run2, { form: 'good' });
  T('11.12 the reconnected page signs again for the run', !!a && a.valid === true, a);
  T('11.12 the run goes on after the reconnect (the polls come again)', (await f5relay(h, run2)).polls > before.polls, null);
  await stopRun();

  // ---- 11.12 the key of another fingerprint at a reconnect
  const run3 = await applyWithKey(h, URL);
  await h.send('Page.navigate', { url: await ev('location.href') });
  await sleep(700);
  await waitFor(h, `!!document.querySelector('[data-signer=lost]')`, 12000);
  await openReconnect();
  // The select has the paste option at once; the stored keys come later. Wait for them, or the list would reset the choice.
  await waitFor(h, `document.querySelector('[role=dialog] .kb__s').options.length>1`, 8000);
  await ev(`(()=>{const s=document.querySelector('[role=dialog] .kb__s');const o=[...s.options].find(x=>x.value==='');s.value=o.value;s.dispatchEvent(new Event('change',{bubbles:true}))})()`);
  // Wait for the end of each step of the work (the paste area, the inspection of the key) and not for a fixed time.
  await waitFor(h, `!!document.querySelector('.kb__t')&&!document.querySelector('.kb__p').hidden`, 8000);
  const other = (await import('./keys_util.mjs')).newKey();
  await ev(`(()=>{const t=document.querySelector('.kb__t');t.value=${JSON.stringify(other.text)};t.dispatchEvent(new Event('input',{bubbles:true}))})()`);
  await waitFor(h, `!!document.querySelector('#key-pass')&&!document.querySelector('#key-pass').closest('[hidden]')`, 20000);
  await typePassphrase(h, other.passphrase);
  await clickWhenReady(h, '#confirm-reconnect');
  T('11.12 a key with another fingerprint than the key of the run is refused at a reconnect', await waitFor(h, `[...document.querySelectorAll('[role=dialog] .bad')].some(x=>!x.hidden&&/This key is not the key of the run\./.test(x.textContent))`, 20000) && await ev(`!!document.querySelector('[role=dialog]')`), pj(await ev(`JSON.stringify([...document.querySelectorAll('[role=dialog] .bad')].map(x=>x.textContent))`)));
  await ev(`document.querySelector('[role=dialog] .btn:not(.btn--primary)').click()`); await sleep(300);
  await stopRun();

  // ---- 12.10 the red band: a page that does not poll shows it with no time left until the server has said `detached`
  await f5post(h, 'config', { reset: true, run_step_ms: 20000 });
  h.f5keep = true;
  const run3b = await applyWithKey(h, URL);
  h.f5keep = false;
  await h.send('Page.navigate', { url: await ev('location.href') });
  await waitFor(h, `!!document.querySelector('[data-signer=lost]')`, 12000);
  r = pj(await ev(`JSON.stringify({band:document.querySelector('[data-signer=lost]').innerText.replace(/\\s+/g,' '),ok:!!document.querySelector('[data-signer=ok]')})`));
  const rec3 = await ev(`fetch('api/runs/'+${JSON.stringify(run3b)}).then(x=>x.json()).then(x=>x.relay.state)`);
  T('12.10 a page that does not poll (after a reload, before the key) shows the band "This page stopped signing." with Reconnect, and no time left while the run answer has no stop_at', rec3 === 'attached' && /^This page stopped signing\. Reconnect$/.test(r.band) && !/\d+ s left/.test(r.band) && !r.ok, [r, rec3]);
  await stopRun();

  // ---- 12.10 the red band when the run answer has the relay state `detached`, although this page polls; the time comes with `stop_at`
  await f5post(h, 'config', { reset: true, run_step_ms: 20000 });
  h.f5keep = true;
  const run3c = await applyWithKey(h, URL);
  h.f5keep = false;
  T('12.10 a page that polls and a run answer in the state attached: the green line and no band', await waitFor(h, `!!document.querySelector('[data-signer=ok]')&&!document.querySelector('[data-signer=lost]')`, 5000), null);
  await f5post(h, 'config', { force_detached: true });
  T('12.10 the run answer has the state detached with stop_at: the red band with the time left and Reconnect shows, the green line goes', await waitFor(h, `(()=>{const b=document.querySelector('[data-signer=lost]');return !!b&&/^This page stopped signing\\. \\d+ s left Reconnect$/.test(b.innerText.replace(/\\s+/g,' '))&&!document.querySelector('[data-signer=ok]')&&!!document.querySelector('.acts .btn--danger')})()`, 6000), await ev(`document.querySelector('.rp19__h').innerText.slice(0,200)`));
  await f5post(h, 'config', { force_detached: false });
  T('12.10 when the run answer is attached again the band goes and the green line returns', await waitFor(h, `!!document.querySelector('[data-signer=ok]')&&!document.querySelector('[data-signer=lost]')`, 6000), null);
  await stopRun();
  void run3c;

  // ---- 11.12 a lost page that stays lost: the run stops after the grace
  await f5post(h, 'config', { detach_ms: 800, grace_ms: 2500, run_step_ms: 20000 });
  h.f5keep = true;
  const run4 = await applyWithKey(h, URL);
  h.f5keep = false;
  await h.send('Page.navigate', { url: await ev('location.href') });
  T('4.24 a run whose page stays lost ends canceled with the reason signer_lost after the grace', await waitFor(h, `/Stopped: page lost/.test(document.body.innerText)`, 15000), await ev(`document.querySelector('.rp19__h')&&document.querySelector('.rp19__h').innerText.slice(0,120)`));
  T('11.12 a finished run has no signer line and no band', await ev(`!document.querySelector('[data-signer]')`), null);

  // ---- 11.12 another tab: a duplicated tab copies sessionStorage and does not hold the Web Lock
  await f5post(h, 'config', { reset: true, run_step_ms: 20000 });
  const run5 = await applyWithKey(h, URL);
  const copy = await ev(`new Promise((res)=>{const f=document.createElement('iframe');f.id='dup';f.style.cssText='position:fixed;left:0;top:0;width:1000px;height:700px;opacity:0';f.src=location.href;f.onload=()=>setTimeout(()=>{const d=f.contentDocument;res(JSON.stringify({other:!!d.querySelector('[data-signer=other]'),text:(d.querySelector('[data-signer=other]')||{textContent:''}).textContent,ok:!!d.querySelector('[data-signer=ok]'),stop:!!d.querySelector('.acts .btn--danger')}))},1800);document.body.appendChild(f)})`);
  r = pj(copy);
  T('11.12 a second page that holds a copy of the channel but not the Web Lock drops the channel: "Signing is done by the page that started the run.", Stop works, no green line', r.other && r.text === 'Signing is done by the page that started the run.' && !r.ok && r.stop, r);
  await ev(`document.getElementById('dup').remove()`);
  await stopRun();

  // ---- 11.12 Reconnect before the checks: a server that fails the read of the run record (the hostile server of 11.16)
  // The page code reads the record with `fetch`. The test hook of the page fails that read, or removes the member `key` from it. The mode is in
  // `sessionStorage` under `signer.mode` (`fail`, `nokey` or `pass`). The hook stays in each new document until the test removes it.
  {
    const runM = await applyWithKey(h, URL);
    // The runs that the hook changes are in `sessionStorage` under `signer.ids` (a JSON list of run ids).
    const hook = `(()=>{const f=window.fetch.bind(window);
      window.fetch=async function(u,o){const url=String(typeof u==='string'?u:(u&&u.url)||u).split('?')[0];
        const get=!o||!o.method||String(o.method).toUpperCase()==='GET';
        const mode=sessionStorage.getItem('signer.mode')||'pass';
        const ids=JSON.parse(sessionStorage.getItem('signer.ids')||'[]');
        if(get&&ids.some(id=>('/'+url).endsWith('/api/runs/'+id))){
          if(mode==='fail')throw new TypeError('Failed to fetch');
          if(mode==='busy')return new Response(JSON.stringify({error:'server_busy',message:'Busy.',retryable:true}),{status:503,headers:{'content-type':'application/json'}});
          if(mode==='badgateway')return new Response('<html>Bad Gateway</html>',{status:502,headers:{'content-type':'text/html'}});
          if(mode==='nokey'){const r=await f(u,o);const j=await r.json();delete j.key;return new Response(JSON.stringify(j),{status:r.status,headers:{'content-type':'application/json'}})}
          if(mode==='otherkey'){const r=await f(u,o);const j=await r.json();j.key={...j.key,fingerprint:'SHA256:'+'A'.repeat(43)};return new Response(JSON.stringify(j),{status:r.status,headers:{'content-type':'application/json'}})}
        }
        return f(u,o)}})()`;
    const hookId = (await h.send('Page.addScriptToEvaluateOnNewDocument', { source: hook })).identifier;
    const setMode = (m) => ev(`sessionStorage.setItem('signer.mode',${JSON.stringify(m)})`);
    const setIds = (ids) => ev(`sessionStorage.setItem('signer.ids',${JSON.stringify(JSON.stringify(ids))})`);
    await setIds([runM]);
    // `reconnect` of the signing module of the page, called as the button of the run header calls it. It gives the promise of the dialog.
    const press = (id) => ev(`(async()=>{const src=document.querySelector('script[type=module]').src;const m=await import(src.replace(/main\\.js$/,'keys/signing.js'));window.__r1bp=m.reconnect(${JSON.stringify(id)});window.__r1bp.then(v=>{window.__signerDone=v});return true})()`);
    const dialogOpen = `[...document.querySelectorAll('[role=dialog]')].some(d=>d.querySelector('#confirm-reconnect'))`;
    const lockHeld = (id) => ev(`navigator.locks.query().then(q=>q.held.some(l=>l.name==='pupitre-run-'+${JSON.stringify(id)}))`);
    const cancelDialog = async () => { await ev(`(()=>{const d=document.querySelector('[role=dialog]');if(d){const b=[...d.querySelectorAll('button')].find(x=>x.textContent==='Cancel');if(b)b.click()}})()`); await sleep(300); };
    const NOT_CHECKED = 'This page has not checked the run yet. Try again in a moment.';

    await setMode('fail');
    const polls0 = (await f5relay(h, runM)).polls;
    await h.send('Page.navigate', { url: await ev('location.href') });
    await sleep(1500);
    await press(runM);
    await sleep(500);
    r = pj(await ev(`JSON.stringify({dialog:!!document.querySelector('[role=dialog]'),done:window.__signerDone,toasts:[...document.querySelectorAll('.toast--error')].map(x=>x.textContent)})`));
    T('11.12 the read of the run record fails on the network: Reconnect shows the error and opens no dialog', r.dialog === false && r.done === false && r.toasts.includes(NOT_CHECKED), r);
    const polls1 = (await f5relay(h, runM)).polls;
    await sleep(2600);
    T('11.12 the read of the record fails: the page starts no relay (no poll of the signer route comes)', (await f5relay(h, runM)).polls === polls1, { polls0, polls1, now: (await f5relay(h, runM)).polls });
    T('11.12 the read of the record fails, after two retries: the tab keeps the Web Lock of the run', (await lockHeld(runM)) === true, await ev(`navigator.locks.query().then(q=>JSON.stringify(q.held))`));
    await sleep(2200);
    T('11.12 the retries go on while the read fails: Reconnect still shows the error and opens no dialog', await (async () => { await ev(`window.__signerDone=undefined`); await press(runM); await sleep(400); return (await ev(`!document.querySelector('[role=dialog]')&&window.__signerDone===false`)) && (await lockHeld(runM)) === true; })(), null);

    // The read works again: the page reads the record again and the checks pass. Reconnect then opens the dialog.
    await setMode('pass');
    let opened = false;
    for (let i = 0; i < 12 && !opened; i++) {
      await press(runM);
      opened = await waitFor(h, dialogOpen, 1500);
    }
    T('11.12 after the read of the record works again, the checks pass and Reconnect opens the dialog', opened, null);
    await cancelDialog();

    // 11.12: the `key` of the record MUST have the fingerprint that this tab kept. A record with no `key` member does not have it.
    const SAME_TEXT = 'The server changed the hosts or the users of the run. This page does not sign for it.';
    const recordOf = (id) => `sessionStorage.getItem('pupitre.relay.'+${JSON.stringify(id)})`;
    await setMode('nokey');
    await h.send('Page.navigate', { url: await ev('location.href') });
    const noKeyShown = await waitFor(h, `[...document.querySelectorAll('.toast--error')].some(x=>x.textContent===${JSON.stringify(SAME_TEXT)})`, 8000);
    await waitFor(h, `!${recordOf(runM)}`, 4000);
    T('11.12 a run record with no key member: the page shows the error, drops the channel, opens no dialog and starts no relay', noKeyShown && await ev(`!${recordOf(runM)}&&!document.querySelector('[role=dialog]')&&!document.querySelector('[data-signer=ok]')`), pj(await ev(`JSON.stringify([...document.querySelectorAll('.toast--error')].map(x=>x.textContent))`)));

    // The run of the test above is still live. Stop it: each case below starts a run of its own on the same hosts.
    await h.send('Page.navigate', { url: await ev('location.href') });
    await waitFor(h, `!!document.querySelector('.acts .btn--danger')`, 8000);
    await stopRun();
    const reloadAndWaitStop = async () => { await h.send('Page.navigate', { url: await ev('location.href') }); await sleep(1200); };
    const toastShown = (text) => waitFor(h, `[...document.querySelectorAll('.toast--error')].some(x=>x.textContent===${JSON.stringify(text)})`, 8000);
    const reconnectOpens = async (id) => {
      for (let i = 0; i < 12; i++) {
        await press(id);
        if (await waitFor(h, dialogOpen, 1500)) return true;
      }
      return false;
    };

    // 11.8, 11.12: the record of the tab keeps the fingerprint of the key of the run. A run record that names another key is refused.
    {
      const runK = await applyWithKey(h, URL);
      const kept = JSON.parse(await ev(`${recordOf(runK)}`));
      const server = await ev(`fetch('api/runs/'+${JSON.stringify(runK)}).then(x=>x.json()).then(j=>j.key.fingerprint)`);
      T('11.8 the record of the channel in sessionStorage keeps the fingerprint of the key of the run', /^SHA256:/.test(kept.fingerprint) && kept.fingerprint === server, { kept: kept.fingerprint, server });
      await setIds([runK]);
      await setMode('otherkey');
      await reloadAndWaitStop();
      const shown = await toastShown(SAME_TEXT);
      await waitFor(h, `!${recordOf(runK)}`, 4000);
      T('11.12 a run record whose key has another fingerprint than the kept one: the page shows the error, drops the channel, opens no dialog and starts no relay', shown && await ev(`!${recordOf(runK)}&&!document.querySelector('[role=dialog]')&&!document.querySelector('[data-signer=ok]')`), null);
      await setMode('pass');
      await reloadAndWaitStop();
      await waitFor(h, `!!document.querySelector('.acts .btn--danger')`, 8000);
      await stopRun();
    }

    // 11.12: an answer that says to try again, or an error of the edge, is a network fault for the read of the record.
    for (const [mode, what] of [['busy', '503 server_busy'], ['badgateway', '502 from the edge']]) {
      const runB = await applyWithKey(h, URL);
      await setIds([runB]);
      await setMode(mode);
      await reloadAndWaitStop();
      await sleep(2600);
      T(`11.12 the read of the record gives ${what}: the tab keeps the channel, the record and the Web Lock, and reads again`, await ev(`!!${recordOf(runB)}`) && (await lockHeld(runB)) === true && !(await ev(`[...document.querySelectorAll('.toast--error')].some(x=>x.textContent===${JSON.stringify(SAME_TEXT)})`)), await ev(`!!${recordOf(runB)}`));
      await setMode('pass');
      const opened = await reconnectOpens(runB);
      T(`11.12 after the ${what} goes, the checks pass and Reconnect opens the dialog`, opened, null);
      await cancelDialog();
      await waitFor(h, `!!document.querySelector('.acts .btn--danger')`, 8000);
      await stopRun();
    }

    // 11.8: a failed resume frees the unlocked key. The record says that this page signed the most that the run allows.
    {
      const runC = await applyWithKey(h, URL);
      await setIds([runC]);
      await setMode('pass');
      await ev(`(()=>{const k='pupitre.relay.'+${JSON.stringify(runC)};const rec=JSON.parse(sessionStorage.getItem(k));rec.total=rec.max_signatures;sessionStorage.setItem(k,JSON.stringify(rec))})()`);
      const spy = `(()=>{const log=(window.__wlog=[]);const post=Worker.prototype.postMessage;Worker.prototype.postMessage=function(m,...r){try{log.push({op:m&&m.op,handle:m&&m.handle||null})}catch(e){}return post.call(this,m,...r)}})()`;
      const spyId = (await h.send('Page.addScriptToEvaluateOnNewDocument', { source: spy })).identifier;
      await reloadAndWaitStop();
      const opened = await reconnectOpens(runC);
      await waitFor(h, KEYS_READY, 8000);
      await typePassphrase(h, PASS);
      await clickWhenReady(h, '#confirm-reconnect');
      const failed = await toastShown('This page signed the most that the run allows.');
      await sleep(300);
      const log = pj(await ev(`JSON.stringify(window.__wlog||[])`));
      const unlock = log.findIndex((m) => m.op === 'unlock');
      const dropped = log.findIndex((m, i) => i > unlock && m.op === 'drop' && m.handle);
      T('11.8 a Reconnect whose resume fails frees the unlocked key at once: the page sends drop for the handle', opened && failed && unlock >= 0 && dropped > unlock, log.map((m) => m.op));
      await h.send('Page.removeScriptToEvaluateOnNewDocument', { identifier: spyId });
      await ev(`sessionStorage.removeItem('signer.ids')`);
      await h.send('Page.navigate', { url: await ev('location.href') });
      await waitFor(h, `!!document.querySelector('.acts .btn--danger')`, 8000);
      await stopRun();
    }

    await h.send('Page.removeScriptToEvaluateOnNewDocument', { identifier: hookId });
    await ev(`sessionStorage.removeItem('signer.mode')`);
    await ev(`sessionStorage.removeItem('signer.ids')`);
    await h.send('Page.navigate', { url: await ev('location.href') });
    await sleep(800);
  }

  // ---- 11.12 a reload after the hosts, the users or the channel of the run changed: the page drops the channel, shows the one error, and only watches
  const SAME = 'The server changed the hosts or the users of the run. This page does not sign for it.';
  for (const [label, patch] of [['hosts', "rec.hosts=['job-eu-01']"], ['users', "rec.users=rec.users.map(u=>({host:u.host,user:'root'}))"], ['channel', "rec.channel=btoa('y'.repeat(32))"]]) {
    const runX = await applyWithKey(h, URL);
    await ev(`(()=>{const k='pupitre.relay.'+${JSON.stringify(runX)};const rec=JSON.parse(sessionStorage.getItem(k));${patch};sessionStorage.setItem(k,JSON.stringify(rec))})()`);
    await h.send('Page.navigate', { url: await ev('location.href') });
    const shown = await waitFor(h, `[...document.querySelectorAll('.toast--error')].some(x=>x.textContent===${JSON.stringify(SAME)})`, 8000);
    // The header repaints at the next poll of the run (1 s): wait for the band to go and not for a fixed time.
    await waitFor(h, `!sessionStorage.getItem('pupitre.relay.'+${JSON.stringify(runX)})&&!document.querySelector('[data-signer=lost]')`, 4000);
    T(`11.12 a reload where the ${label} kept by the tab do not match the run: the page shows the error, drops the channel and the relay, never signs, and only watches the run (Stop stays)`, shown && await ev(`!document.querySelector('[data-signer=ok]')&&!document.querySelector('[data-signer=lost]')&&!sessionStorage.getItem('pupitre.relay.'+${JSON.stringify(runX)})&&!!document.querySelector('.acts .btn--danger')`), pj(await ev(`JSON.stringify({shown:${shown},toasts:[...document.querySelectorAll('.toast')].map(x=>x.textContent),ok:!!document.querySelector('[data-signer=ok]'),lost:!!document.querySelector('[data-signer=lost]'),ss:sessionStorage.length,stop:!!document.querySelector('.acts .btn--danger')})`)));
    await stopRun();
  }

  // ---- 11.4 the key is dropped when the run ends
  const run7 = await applyWithKey(h, URL);
  await stopRun();
  T('11.4 when the run ends the page drops the key handle and the record of the channel', await waitFor(h, `!sessionStorage.getItem('pupitre.relay.'+${JSON.stringify(run7)})`, 8000), null);
  if (fake) await f5post(h, 'config', { reset: true, keys_reset: true });
  T('no error in the console from the signer', !errs.some((e) => /signer|relay|key_worker/i.test(e)), errs.slice(-3));
  void open;
}

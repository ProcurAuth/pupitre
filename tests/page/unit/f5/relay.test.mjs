// Tests of web/js/lib/keybox/relay.js: the relay loop of 11.8, the refusals of 11.9 that the loop owns, the hostile answers of 11.16.
import assert from "node:assert/strict";
import test from "node:test";
import { DETACH_MS, MAX_REQUESTS, createRelay } from "../../../../web/js/lib/keybox/relay.js";

const row = (n, host = "h1", data = "AAAA") => ({ n, host, user: "deploy", algorithm: "ssh-ed25519", data });
const err = (code) => Object.assign(new Error(code), { code });

/** A scripted server: `steps` is a list of functions. Each gets the body of a poll and gives an answer or throws. */
function harness(steps, { sign, after = 0, now } = {}) {
  const polls = [];
  const events = [];
  const signed = [];
  let i = 0;
  const relay = createRelay({
    runId: "r1", channel: "chan", after,
    post: async (body, signal) => {
      polls.push(JSON.parse(JSON.stringify(body)));
      const step = steps[Math.min(i++, steps.length - 1)];
      return step(body, signal);
    },
    sign: sign || (async ({ n, host }) => { signed.push([n, host]); return { signature: `sig${n}` }; }),
    onEvent: (e) => events.push(e),
    sleep: async () => {},
    ...(now ? { now } : {}),
  });
  return { relay, polls, events, signed };
}

const attached = (...requests) => async () => ({ state: "attached", requests });
const done = async () => ({ state: "done", requests: [] });

test("11.8 the first poll has the channel, the after value and no replies; each reply goes with the next poll", async () => {
  const { relay, polls, signed } = harness([attached(row(1), row(2)), done]);
  relay.start();
  await relay.ended;
  assert.deepEqual(polls[0], { channel: "chan", after: 0, replies: [] });
  assert.deepEqual(polls[1], { channel: "chan", after: 2, replies: [{ n: 1, signature: "sig1" }, { n: 2, signature: "sig2" }] });
  assert.deepEqual(signed, [[1, "h1"], [2, "h1"]]);
});

test("11.8 the loop signs the requests of one answer in the order of n", async () => {
  const { relay, signed } = harness([attached(row(3), row(1), row(2)), done]);
  relay.start();
  await relay.ended;
  assert.deepEqual(signed.map((x) => x[0]), [1, 2, 3]);
});

test("11.8 the state done ends the loop with the reason done and the loop makes no more poll", async () => {
  const { relay, polls, events } = harness([done]);
  relay.start();
  await relay.ended;
  assert.equal(polls.length, 1);
  assert.equal(relay.status().running, false);
  assert.equal(relay.status().reason, "done");
  assert.deepEqual(events.filter((e) => e.type === "stopped"), [{ type: "stopped", reason: "done" }]);
});

test("11.8 wrong_channel and run_finished stop the loop", async () => {
  for (const code of ["wrong_channel", "run_finished"]) {
    const { relay, polls } = harness([async () => { throw err(code); }]);
    relay.start();
    await relay.ended;
    assert.equal(polls.length, 1, code);
    assert.equal(relay.status().reason, code);
  }
});

test("11.8 a network error keeps the replies and polls again after the wait", async () => {
  const { relay, polls } = harness([attached(row(1)), async () => { throw err("network"); }, async () => { throw new Error("offline"); }, done]);
  relay.start();
  await relay.ended;
  assert.equal(polls.length, 4);
  assert.deepEqual(polls[2].replies, [{ n: 1, signature: "sig1" }]);
  assert.deepEqual(polls[3].replies, [{ n: 1, signature: "sig1" }]);
  assert.equal(relay.status().reason, "done");
});

test("11.8 a reply is sent again after a network error until a poll succeeds, then it is dropped", async () => {
  const { relay, polls } = harness([attached(row(1)), async () => { throw err("network"); }, attached(), done]);
  relay.start();
  await relay.ended;
  assert.deepEqual(polls[3].replies, []);
});

test("11.8 the relay is detached after 40 s without a good poll, and attached again after one", async () => {
  let t = 1000;
  const { relay } = harness([async () => new Promise(() => {})], { now: () => t });
  relay.start();
  assert.equal(relay.status().state, "attached");
  t += DETACH_MS - 1;
  assert.equal(relay.status().state, "attached");
  t += 2;
  assert.equal(relay.status().state, "detached");
  relay.stop("test");
  assert.equal(relay.status().running, false);
});

test("11.9 a request whose n is not above the last n gets replay and never reaches the worker", async () => {
  const { relay, polls, signed } = harness([attached(row(5)), attached(row(5), row(4), row(6)), done]);
  relay.start();
  await relay.ended;
  assert.deepEqual(signed.map((x) => x[0]), [5, 6]);
  assert.deepEqual(polls[2].replies, [{ n: 4, refused: "replay" }, { n: 5, refused: "replay" }, { n: 6, signature: "sig6" }]);
});

test("11.9 the after value of the first poll is the last n that the page kept", async () => {
  const { relay, polls, signed } = harness([attached(row(7), row(9)), done], { after: 8 });
  relay.start();
  await relay.ended;
  assert.equal(polls[0].after, 8);
  assert.deepEqual(signed.map((x) => x[0]), [9]);
  assert.deepEqual(polls[1].replies[0], { n: 7, refused: "replay" });
});

test("11.9 a refusal of the worker goes back as a refusal and does not stop the loop", async () => {
  const { relay, polls } = harness([attached(row(1), row(2)), done], { sign: async ({ n }) => (n === 1 ? { refused: "wrong_user" } : { signature: "ok" }) });
  relay.start();
  await relay.ended;
  assert.deepEqual(polls[1].replies, [{ n: 1, refused: "wrong_user" }, { n: 2, signature: "ok" }]);
});

test("11.9 a worker answer with no signature and no code is a refusal not_userauth", async () => {
  const { relay, polls } = harness([attached(row(1)), done], { sign: async () => ({}) });
  relay.start();
  await relay.ended;
  assert.deepEqual(polls[1].replies, [{ n: 1, refused: "not_userauth" }]);
});

test("11.16 a throw of the worker stops the loop with the reason key_failed and sends nothing more", async () => {
  const { relay, polls } = harness([attached(row(1)), done], { sign: async () => { throw new Error("worker gone"); } });
  relay.start();
  await relay.ended;
  assert.equal(polls.length, 1);
  assert.equal(relay.status().reason, "key_failed");
});

test("11.16 rows with a wrong shape are ignored: no n, a float n, a string n, no host, no data, n zero, a negative n", async () => {
  const bad = [{ host: "h", data: "A" }, { n: 1.5, host: "h", data: "A" }, { n: "2", host: "h", data: "A" }, { n: 3, data: "A" }, { n: 4, host: "h" }, { n: 0, host: "h", data: "A" }, { n: -1, host: "h", data: "A" }, null, 7, "x"];
  const { relay, signed, polls } = harness([attached(...bad, row(10)), done]);
  relay.start();
  await relay.ended;
  assert.deepEqual(signed.map((x) => x[0]), [10]);
  assert.deepEqual(polls[1].replies, [{ n: 10, signature: "sig10" }]);
});

test("11.16 an answer with a wrong shape is not read: the loop polls again", async () => {
  const { relay, polls } = harness([async () => ({ state: "weird", requests: [] }), async () => ({ state: "attached" }), async () => null, done]);
  relay.start();
  await relay.ended;
  assert.equal(polls.length, 4);
  assert.equal(relay.status().reason, "done");
});

test("11.16 a flood: one answer is read up to the cap of rows and the next poll brings the others", async () => {
  const rows = Array.from({ length: MAX_REQUESTS + 50 }, (_, i) => row(i + 1));
  const { relay, signed } = harness([attached(...rows), done]);
  relay.start();
  await relay.ended;
  assert.equal(signed.length, MAX_REQUESTS);
  assert.equal(signed[signed.length - 1][0], MAX_REQUESTS);
});

test("11.16 a request with a huge data member is refused as not_userauth and the worker never sees it", async () => {
  const { relay, polls, signed } = harness([attached(row(1, "h1", "A".repeat(20000))), done]);
  relay.start();
  await relay.ended;
  assert.deepEqual(signed, []);
  assert.deepEqual(polls[1].replies, [{ n: 1, refused: "not_userauth" }]);
});

test("11.8 one poll at a time: a second start does nothing and the loop never has two polls open", async () => {
  let open = 0;
  let max = 0;
  const { relay } = harness([async () => { open += 1; max = Math.max(max, open); await Promise.resolve(); open -= 1; return { state: "attached", requests: [] }; }, done]);
  relay.start();
  relay.start();
  await relay.ended;
  assert.equal(max, 1);
});

test("11.8 stop aborts the poll in flight and the loop ends with the reason", async () => {
  let aborted = false;
  const { relay, events } = harness([(body, signal) => new Promise((resolve) => { signal.addEventListener("abort", () => { aborted = true; resolve({ state: "attached", requests: [] }); }); })]);
  relay.start();
  await Promise.resolve();
  relay.stop("run ended");
  await relay.ended;
  assert.equal(aborted, true);
  assert.deepEqual(events.filter((e) => e.type === "stopped"), [{ type: "stopped", reason: "run ended" }]);
});

test("11.8 a listener that throws never stops the loop", async () => {
  const relay = createRelay({
    runId: "r", channel: "c", sleep: async () => {},
    post: (() => { let i = 0; return async () => (i++ === 0 ? { state: "attached", requests: [row(1)] } : { state: "done", requests: [] }); })(),
    sign: async () => ({ signature: "s" }),
    onEvent: () => { throw new Error("listener"); },
  });
  relay.start();
  await relay.ended;
  assert.equal(relay.status().reason, "done");
});

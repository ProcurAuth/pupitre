// Tests of the band rule of the run header (12.10): `signerLost` in web/js/run/panel.js.
import assert from "node:assert/strict";
import test from "node:test";
import { signerLost } from "../../../../web/js/run/panel.js";

test("12.10 a page that holds no channel never shows the band", () => {
  assert.equal(signerLost(null, { relay: { state: "detached", stop_at: "2026-12-09T10:00:00Z" } }), false);
});

test("12.10 a page that does not poll shows the band, with or without a relay member in the run answer", () => {
  assert.equal(signerLost({ state: "detached", capped: false }, {}), true);
  assert.equal(signerLost({ state: "detached", capped: false }, { relay: { state: "attached" } }), true);
});

test("12.10 a page that polls shows the band when the run answer has the state detached", () => {
  assert.equal(signerLost({ state: "attached", capped: false }, { relay: { state: "detached", stop_at: "2026-12-09T10:00:00Z" } }), true);
});

test("12.10 a page that polls and a run answer that is attached or has no relay member show no band", () => {
  assert.equal(signerLost({ state: "attached", capped: false }, { relay: { state: "attached" } }), false);
  assert.equal(signerLost({ state: "attached", capped: true }, {}), false);
});

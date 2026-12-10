// SPDX-License-Identifier: MIT OR Apache-2.0
// Extension of the fake API for the checks of the key block and the signer (11.6, 11.12).
//
//   POST /api/fake-test/runner   {enabled: boolean}: switch the runner of the fake on or off. The session answer then says so (5.8).
//                                 The next page load gets the new session.
import { ApiError } from '../errors.mjs';

export default function (fake) {
  fake.route('POST', '/api/fake-test/runner', (ctx) => {
    if (typeof ctx.body.enabled !== 'boolean') throw new ApiError(400, 'bad_request');
    ctx.config.runner.enabled = ctx.body.enabled;
    return { body: { enabled: ctx.config.runner.enabled } };
  });
}

// SPDX-License-Identifier: MIT OR Apache-2.0
// Extension of the fake API: GET /api/options (5.13, 10.17).
// - The card `host connection` holds 6 rows at most (7.10). The built-in route gives a row for each selected SSH host.
//   This extension cuts the list, as the server does.
// - Each option has the member `permitted` of 10.17: true for an option in the permitted table of 4.12 that is not forced.
import * as dom from '../domain.mjs';
import { isPermitted } from '../permitted.mjs';

const MAX_CONNECTION_ROWS = 6;

export default function (fake) {
  fake.route('GET', '/api/options', (ctx) => {
    const body = dom.options(ctx.state, ctx.query);
    body.connection = body.connection.slice(0, MAX_CONNECTION_ROWS);
    body.options = body.options.map((row) => ({ ...row, permitted: isPermitted(row.section, row.key, row.forced) }));
    return { body };
  }, { query: { required: ['inventory', 'playbook'], optional: ['hosts'] } });
}

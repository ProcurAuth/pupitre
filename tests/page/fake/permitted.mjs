// SPDX-License-Identifier: MIT OR Apache-2.0
// The permitted options of the folder ansible.cfg (4.12, 10.17). The fake API serves the member `permitted` from this table.
// The test `permitted.test.mjs` compares it with the table of 4.12 in docs/04-runs.md, so it is the table of the specification.

/** The colour options: each option of the section `[colors]` is permitted. */
const COLORS = [
  'changed', 'console_prompt', 'debug', 'deprecate', 'diff_add', 'diff_lines', 'diff_remove', 'doc_constant', 'doc_deprecated',
  'doc_link', 'doc_module', 'doc_plugin', 'doc_reference', 'error', 'highlight', 'included', 'ok', 'skip', 'unreachable', 'verbose', 'warn',
];

/** The permitted pairs `section:key`, in the order of 4.12. */
export const PERMITTED = [
  'defaults:forks', 'defaults:remote_user', 'defaults:remote_port', 'defaults:timeout', 'ssh_connection:timeout',
  'defaults:pipelining', 'connection:pipelining', 'ssh_connection:pipelining', 'defaults:gathering', 'defaults:any_errors_fatal',
  'defaults:interpreter_python', 'privilege_escalation:become', 'privilege_escalation:become_method',
  'privilege_escalation:become_user', 'privilege_escalation:become_flags', 'diff:always', 'diff:context',
  'defaults:nocolor', 'defaults:nocows', 'defaults:deprecation_warnings', 'defaults:system_warnings',
  ...COLORS.map(key => `colors:${key}`),
];

const SET = new Set(PERMITTED);

/** True when the folder ansible.cfg can set the option. A forced option is never permitted. */
export function isPermitted(section, key, forced) {
  return !forced && SET.has(`${section}:${key}`);
}

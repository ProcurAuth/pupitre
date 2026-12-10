// The display form of a command (4.16, 12.8). The page builds the preview with the same grammar as the server. A shared file of test
// vectors (tests/vectors/command) checks that both give the same text. This module is pure: it has no access to the page.
//
// A variable is {name, value}. A value is a text, a boolean, an integer or a list of these. The caller gives the variables of the
// run request: the order of the list is the order of the keys of the JSON block, and no value is empty (4.4).

export const NO_HOST = "select at least one host";

const SAFE = /^[A-Za-z0-9_@%+=:,./-]+$/;

const encoder = new TextEncoder();

// Compare two names by the bytes of their UTF-8 form.
function byBytes(a, b) {
  const x = encoder.encode(a);
  const y = encoder.encode(b);
  const n = Math.min(x.length, y.length);
  for (let i = 0; i < n; i += 1) if (x[i] !== y[i]) return x[i] - y[i];
  return x.length - y.length;
}

// A value in the form of Python `json.dumps` with `ensure_ascii` off: the separators are ", " and ": ", on one line (4.16).
// The members of an object are in the byte order of their UTF-8 names, as the Json type of the server keeps them (4.16, 12.8).
// JSON.stringify gives the same escapes as Python for a text: \" \\ \n \r \t \b \f and \u00XX for the other control characters.
export function jsonText(value) {
  if (Array.isArray(value)) return `[${value.map(jsonText).join(", ")}]`;
  if (value !== null && typeof value === "object") {
    return `{${Object.keys(value).sort(byBytes).map((k) => `${JSON.stringify(k)}: ${jsonText(value[k])}`).join(", ")}}`;
  }
  return JSON.stringify(value);
}

// One argument for a POSIX shell (4.16, "The bash quotes"): an argument with a character outside the safe set is in single quotes.
export function shellQuote(text) {
  return SAFE.test(text) ? text : `'${text.replace(/'/g, "'\\''")}'`;
}

// The lines of the -e block, without the line end of the last line: `  -e '{`, one line for each key, `  }'`.
function eBlock(vars) {
  const rows = vars.map((v, i) => `    ${`${JSON.stringify(v.name)}: ${jsonText(v.value)}`.replace(/'/g, "'\\''")}${i < vars.length - 1 ? "," : ""}`);
  return ["  -e '{", ...rows, "  }'"];
}

// The display form of one run. `input`: {mode, inventory, hosts, vars, playbook}. `inventory` is the path of the hosts file.
// With no host, the zero-host form of 4.16: no --limit, the line `select at least one host`, and `# ` before each line.
export function displayCommand({ mode, inventory, hosts, vars, playbook }) {
  // Each argument is a group of lines. A group ends with ` \` except the last group.
  const groups = [[`ansible-playbook${mode === "check" ? " --check --diff" : ""}`], [`  -i ${shellQuote(inventory)}`]];
  const zero = hosts.length === 0;
  groups.push([zero ? `  ${NO_HOST}` : `  --limit ${shellQuote(hosts.join(","))}`]);
  if (vars.length) groups.push(eBlock(vars));
  groups.push([`  ${shellQuote(playbook)}`]);
  const lines = [];
  groups.forEach((group, gi) => {
    const last = gi === groups.length - 1;
    group.forEach((line, li) => {
      // The inner lines of the block have no backslash. The line that holds the host warning has none either.
      const ends = li === group.length - 1;
      const noSlash = last || (zero && gi === 2) || !ends;
      lines.push(noSlash ? line : `${line} \\`);
    });
  });
  return (zero ? lines.map((l) => `# ${l}`) : lines).join("\n");
}

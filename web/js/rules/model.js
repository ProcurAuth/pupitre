// The pure parts of the Rules page (12.18). `data` is the answer of GET /api/rules (5.18). Part 9 owns the content of each member (9.14).
// The members of the lists have these forms: a text, or an object with the names below. A missing member is an empty text.

const text = (v) => (typeof v === "string" ? v : "");
const nameOf = (v) => (typeof v === "string" ? v : text(v && v.name));

// The rows of the table `Rules that refuse a file`: the name, the id, the reason, the change, and the files that fail the rule.
export function ruleRows(data) {
  return data.rules.map((r) => ({ id: text(r.id), name: text(r.name), why: text(r.why), change: text(r.change), files: Array.isArray(r.files) ? r.files : [] }));
}

// The chips of `Allowed modules` and the list of lookups: the names.
export const chipNames = (list) => (Array.isArray(list) ? list.map(nameOf) : []);

// The rows of the table `Forbidden keywords` (9.4): the keyword and the reason.
export function keywordRows(data) {
  return data.forbidden_keywords.map((k) => ({ keyword: text(k.keyword), rule: text(k.rule), why: text(k.why) }));
}

// The rows of the table `Refused variables` (9.5): the variable and the reason.
export function variableRows(data) {
  return data.refused_variables.map((v) => ({ name: text(v.name), why: text(v.why) }));
}

// The rows of the table `Reserved names` (9.10): the name, its type, what it holds and where a play reads it.
export function reservedRows(data) {
  return data.pupitre_variables.map((v) => ({ name: text(v.name), type: text(v.type), meaning: text(v.meaning), read: text(v.read) }));
}

// The rows of the expected layout (2.2): the path and its meaning.
export function layoutRows(data) {
  const entries = data.layout && Array.isArray(data.layout.entries) ? data.layout.entries : [];
  return entries.map((e) => ({ path: text(e.path), meaning: text(e.meaning) }));
}

// The file that the count of a rule opens in Details: the first file of the rule, or null.
export const firstFile = (row) => (row.files.length ? row.files[0] : null);

export const NOTE = "They come from the configuration of Pupitre.";

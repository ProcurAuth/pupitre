// The pure parts of the Volume view (12.17). `tree` is the answer of GET /api/tree (5.9).

// The facts of the view, in order: {label, value}. `path` and the rescan interval exist in the profile `volume` only.
// `history_keep` exists only with `readOnly` false (5.9). `readOnly` is the member `read_only` of the session (5.8).
export function volumeFacts(tree, readOnly = false) {
  const v = tree.volume;
  const facts = [
    { label: "Volume", value: v.id },
    { label: "Profile", value: v.profile },
  ];
  if (v.profile === "volume" && v.path !== undefined) facts.push({ label: "Path", value: v.path });
  facts.push(
    { label: "Playbooks", value: String(v.counts.playbooks) },
    { label: "Inventories", value: String(v.counts.inventories) },
    { label: "Roles", value: String(v.counts.roles) },
    { label: "Refused files", value: String(v.counts.refused) },
  );
  if (!readOnly) facts.push({ label: "History kept", value: String(v.history_keep) });
  facts.push({ label: "Read-only", value: readOnly ? "yes" : "no" });
  if (v.profile === "volume" && v.rescan_interval_s !== undefined) facts.push({ label: "Rescan interval", value: `${v.rescan_interval_s} s` });
  return facts;
}

// The text of the tooltip of the folder button of the Details tab (12.17): the same facts, one for each line.
export const volumeTip = (tree, readOnly = false) => volumeFacts(tree, readOnly).map((f) => `${f.label}: ${f.value}`).join("\n");

// The patch of the state that opens Details on a file (12.17, 12.18). The pair is the pair of the state, else the first inventory and the
// first playbook of the tree (12.3). The page views carry no pair in their address.
export function detailsPatch(tree, state, path) {
  const patch = { page: null, tab: "details", file: { path, line: 0 } };
  const inv = state.inv || (tree.inventories.length ? tree.inventories[0].name : null);
  const pb = state.pb || (tree.playbooks.length ? tree.playbooks[0].path : null);
  if (inv) patch.inv = inv;
  if (pb) patch.pb = pb;
  return patch;
}

// The text of a refused file line: the path and the ids of the rules.
export const refusedText = (file) => `${file.path} (${file.rules.join(", ")})`;

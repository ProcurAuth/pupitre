// The Rollout row of the Run tab (12.6). It reads the plays of the pair (5.10, 10.15). The batches come from the selected hosts.

import { el } from "../kit.js";
import { setState } from "../state.js";
import { infoButton } from "../ui.js";

const KEYS = ["serial", "any_errors_fatal", "max_fail_percentage", "strategy", "order"];
const INFO = "Settings of each play, read from the playbook. The batches come from the selected hosts.";

function fileLink(label, path, line, title) {
  const b = el("button", "lnk mono", { type: "button", title }, label);
  b.addEventListener("click", () => setState({ tab: "details", file: { path, line } }));
  return b;
}

const batchText = (batch) => batch.slice(0, 3).join(", ") + (batch.length > 3 ? ` +${batch.length - 3}` : "");

export function rolloutBlock(pair, selected) {
  const box = el("div", "ans");
  const row = el("div", "vr vr--roll");
  const name = el("div", "vr__n");
  name.appendChild(el("span", "vr__t", "Rollout"));
  name.appendChild(infoButton("Rollout", INFO));
  row.appendChild(name);
  const list = el("div", "ro");
  ((pair && pair.plays) || []).forEach((play, i) => {
    const one = el("div", "ro__p");
    const head = el("div", "ro__t");
    head.appendChild(el("span", "ro__i muted", String(i + 1)));
    head.appendChild(el("span", "ro__nm", play.name));
    const keys = KEYS.filter((k) => play.keys && play.keys[k] !== undefined && play.keys[k] !== null).map((k) => `${k}: ${play.keys[k]}`);
    if (keys.length) head.appendChild(el("span", "mono muted", keys.join(" \u00b7 ")));
    head.appendChild(fileLink(`${play.file}:${play.line}`, play.file, play.line, `Open ${play.file} at line ${play.line}`));
    one.appendChild(head);
    const line = el("div", "ro__b muted");
    const batches = play.batches || [];
    const hosts = batches.reduce((n, b) => n + b.length, 0);
    if (!selected.length || !hosts) line.textContent = "No host selected";
    else if (!play.keys || play.keys.serial === undefined || play.keys.serial === null || play.keys.serial === "") {
      line.appendChild(document.createTextNode(`All ${hosts} ${hosts === 1 ? "host" : "hosts"}, ${Math.min(play.forks, hosts)} at a time `));
      const src = play.forks_source || {};
      const where = src.file ? `${src.file}:${src.line}` : src.source || "default";
      if (src.file) line.appendChild(fileLink(`forks ${play.forks} \u00b7 ${where}`, src.file, src.line, `Open ${src.file} at line ${src.line}`));
      else line.appendChild(el("span", "mono", `forks ${play.forks} \u00b7 ${where}`));
    } else {
      line.textContent = batches.slice(0, 4).map((b, k) => `Batch ${k + 1}: ${batchText(b)}`).join(" \u00b7 ") + (batches.length > 4 ? ` \u00b7 +${batches.length - 4} batches` : "");
    }
    one.appendChild(line);
    list.appendChild(one);
  });
  row.appendChild(list);
  box.appendChild(row);
  return box;
}

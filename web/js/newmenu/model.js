// The pure parts of the New menu (12.15): the checks of the typed names, the paths and the texts of the files that the page makes.
// The server checks the names (2.1) and the limits (7.10) again. These checks keep the page from building a path that names
// another file than the user typed.

export const UPLOAD_EXTENSIONS = Object.freeze([".yml", ".yaml", ".cfg", ".toml", ".j2", ".txt"]);

const RE = {
  inventory: /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/,
  host: /^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$/,
  group: /^[A-Za-z0-9_][A-Za-z0-9_-]{0,99}$/,
  segment: /^[A-Za-z0-9_][A-Za-z0-9_.+@=-]{0,127}$/,
};

// Each check gives "" for a good value, or the text of the error.
export function checkHostName(name) {
  if (name === "") return "Give a name.";
  if (!RE.host.test(name) || name === "all" || name === "ungrouped") return "The name is not valid for a host.";
  return "";
}

export function checkGroupName(group) {
  if (group === "") return "Give a group.";
  return RE.group.test(group) ? "" : "The name is not valid for a group.";
}

export function checkInventoryName(name) {
  if (name === "") return "Give a name.";
  return RE.inventory.test(name) ? "" : "The name is not valid for an inventory.";
}

// A path below a folder: each segment follows the rule of a path segment (2.1).
export function checkSegments(path) {
  if (path === "") return "Give a name.";
  return path.split("/").every((s) => RE.segment.test(s)) ? "" : "The name is not valid for a path.";
}

// The inventories folder of the volume: `volume.inventories_dir` of the tree (5.9).
export const inventoriesDir = (tree) => tree.volume.inventories_dir;

// The path of the vars file of a host, and of the hosts file and the folder of a new inventory.
export const hostVarsPath = (hostsFile, host) => `${hostsFile.slice(0, hostsFile.lastIndexOf("/"))}/host_vars/${host}.yml`;
export const inventoryPath = (dir, name) => `${dir}/${name}/hosts.yml`;

// The path of a new playbook. The page adds `.yml` when the name lacks it (12.15). `dir` is the playbooks folder (5.9).
export function playbookPath(dir, name) {
  const file = /\.ya?ml$/.test(name) ? name : `${name}.yml`;
  return `${dir}/${file}`;
}

// The text of each file that the page makes (2.14). Each line ends with U+000A.
export const hostVarsText = () => "---\n";
export const hostsFileText = () => "---\nall:\n  hosts: {}\n";
export function playbookText(path) {
  const file = path.slice(path.lastIndexOf("/") + 1);
  const name = file.replace(/\.[^.]*$/, "");
  return `---\n- name: ${name}\n  hosts: all\n  tasks: []\n`;
}

// The path of an uploaded file. `folder` is the target folder: "" is the root of the volume. A trailing slash is not part of a path.
export function uploadPath(folder, fileName) {
  return folder ? `${folder}/${fileName}` : fileName;
}

// The check of the target folder of an upload: "" is the root, else each segment follows the rule of a path segment.
export function checkFolder(folder) {
  if (folder === "") return "";
  return checkSegments(folder).replace("Give a name.", "");
}

// The check of a chosen file: the extension (12.15) and the size. `limit` is `limits.max_file_bytes` of the session.
export function checkUploadFile(name, size, limit) {
  const lower = name.toLowerCase();
  if (!UPLOAD_EXTENSIONS.some((ext) => lower.endsWith(ext))) return `${name}: the extension is not permitted.`;
  if (size > limit) return `${name}: the file is larger than ${limit} bytes.`;
  return "";
}

// The toast after a good create (12.23): `written to <file>` for one file, `N files added` for several.
export function createdToast(paths) {
  return paths.length === 1 ? `written to ${paths[0]}` : `${paths.length} files added`;
}

// The groups that the dialog of a host offers as suggestions: the groups of the targeted hosts of the pair view, in order.
export function knownGroups(targeted) {
  const seen = [];
  for (const host of targeted || []) for (const g of host.groups || []) if (!seen.includes(g)) seen.push(g);
  return seen;
}

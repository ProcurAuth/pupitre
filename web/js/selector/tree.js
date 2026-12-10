// The tree of the volume (5.9) as the selector, the Volume view and the New menu read it. One copy for the page. The page reads it
// again after a create (12.15) and each time the selector opens.

import { api } from "../api.js";
import { coalesce } from "../poll.js";

let cached = null;
const listeners = new Set();

export const getTree = () => cached;

export function onTree(fn) {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

// Read the tree. It gives the tree, and calls the listeners when the answer differs from the copy.
export const refreshTree = coalesce(async () => {
  const tree = await api.get("api/tree");
  const changed = JSON.stringify(tree) !== JSON.stringify(cached);
  cached = tree;
  if (changed) for (const fn of [...listeners]) fn(tree);
  return tree;
});

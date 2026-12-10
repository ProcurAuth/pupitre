// Tests of web/js/options/block.js (12.7, 5.13): the kind of a value comes from the type name that ansible-core gives.
import test from "node:test";
import assert from "node:assert/strict";
import { installDom } from "../f0/fakedom.mjs";

installDom();
const { kindOf } = await import("../../../../web/js/options/block.js");

test("5.13 the type names of ansible-core: both forms of a type give the same kind", () => {
  for (const type of ["integer", "int", "float"]) assert.equal(kindOf(type), "n", type);
  for (const type of ["boolean", "bool"]) assert.equal(kindOf(type), "b", type);
  for (const type of ["list", "pathlist"]) assert.equal(kindOf(type), "l", type);
  for (const type of ["string", "str", "path", "pathspec", "tmppath", "raw"]) assert.equal(kindOf(type), "t", type);
  assert.equal(kindOf(null), "t");
  assert.equal(kindOf(undefined), "t");
});

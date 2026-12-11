// SPDX-License-Identifier: MIT OR Apache-2.0
// The page shell and the static files, as 5.28 says: one shell with the markers, and the files of `web/`
// below `/static/<build>/`.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

const TYPES = { '.css': 'text/css; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.svg': 'image/svg+xml', '.woff2': 'font/woff2' };
const SHELL = 'shell.html';

/** The files below `web/` except the shell, with their bytes, in the byte order of the paths. */
export function readAssets(webDir) {
  const files = [];
  const walk = (dir, rel) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const r = rel ? `${rel}/${e.name}` : e.name;
      if (e.isDirectory()) walk(path.join(dir, e.name), r);
      else if (r !== SHELL) files.push(r);
    }
  };
  walk(webDir, '');
  files.sort((a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b)));
  return files.map(rel => ({
    path: rel,
    type: TYPES[path.extname(rel)] || 'text/plain; charset=utf-8',
    bytes: fs.readFileSync(path.join(webDir, rel)),
  }));
}

/** The build id of 5.28: the first 12 hexadecimal characters of the SHA-256 over path, 0, bytes, 0 of each file. */
export function buildId(assets) {
  const h = crypto.createHash('sha256');
  for (const a of assets) { h.update(a.path); h.update(Buffer.from([0])); h.update(a.bytes); h.update(Buffer.from([0])); }
  return h.digest('hex').slice(0, 12);
}

/** Load the shell and the assets of `web/`. */
export function loadWeb(webDir) {
  const assets = readAssets(webDir);
  const build = buildId(assets);
  const template = fs.readFileSync(path.join(webDir, SHELL), 'utf8');
  return { assets, build, template, byPath: new Map(assets.map(a => [a.path, a])) };
}

/**
 * The relative path from the path of a request to the root `/` (5.28): `./` for a path with one `/`, and `../` n - 1 times
 * for a path with n `/`. The count includes an empty segment.
 */
export function baseOf(requestPath) {
  const slashes = (requestPath.match(/\//g) || []).length;
  return slashes <= 1 ? './' : '../'.repeat(slashes - 1);
}

/** The shell for the path of a request, with the build id. */
export function renderShell(web, requestPath = '/') {
  return web.template.split('{{base}}').join(baseOf(requestPath)).split('{{build}}').join(web.build);
}

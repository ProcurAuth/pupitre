// SPDX-License-Identifier: MIT OR Apache-2.0
// A small reverse proxy for the tests of the page. It does what an edge proxy does when the console lives under a path
// prefix: it removes the prefix and calls the server with the path below it. A request outside each prefix gets 404 from the
// proxy and goes in `misses`, so a test can prove that the page never asks a path outside its own prefix.
// No dependency: Node only.
import http from 'node:http';

/**
 * Start the proxy.
 *
 * @param {object} o
 * @param {string} o.target      The URL of the server, for example `http://127.0.0.1:8089`.
 * @param {string[]} o.prefixes  The prefixes that the proxy removes. `''` or `'/'` is the root: the proxy removes nothing.
 *                               A prefix has a leading `/` and no `/` at the end, for example `/pupitre`.
 * @param {number} [o.port]      The port of the proxy. Default: a free port.
 */
export async function startProxy(o) {
  const target = new URL(o.target);
  const prefixes = (o.prefixes && o.prefixes.length ? o.prefixes : ['']).map(p => (p === '/' ? '' : p));
  for (const p of prefixes) {
    if (p !== '' && (!p.startsWith('/') || p.endsWith('/'))) throw new Error(`proxy: the prefix ${JSON.stringify(p)} needs a leading / and no / at the end`);
  }
  const seen = [];
  const misses = [];

  /** The path that the proxy sends to the server, or `null` for a path below no prefix. The bare prefix gives `/`. */
  function strip(url) {
    const q = url.indexOf('?');
    const pathname = q === -1 ? url : url.slice(0, q);
    const query = q === -1 ? '' : url.slice(q);
    for (const p of prefixes) {
      if (p === '') return pathname + query;
      if (pathname === p) return '/' + query;
      if (pathname.startsWith(p + '/')) return pathname.slice(p.length) + query;
    }
    return null;
  }

  const server = http.createServer((req, res) => {
    seen.push(`${req.method} ${req.url}`);
    const path = strip(req.url);
    if (path === null) {
      misses.push(`${req.method} ${req.url}`);
      res.writeHead(404, { 'content-type': 'text/plain; charset=utf-8' });
      res.end('not under a prefix of the proxy');
      return;
    }
    const up = http.request({ host: target.hostname, port: target.port, method: req.method, path, headers: req.headers }, ur => {
      res.writeHead(ur.statusCode, ur.headers);
      ur.pipe(res);
    });
    up.on('error', () => { if (!res.headersSent) res.writeHead(502); res.end(); });
    req.pipe(up);
  });
  await new Promise((resolve, reject) => { server.once('error', reject); server.listen(o.port || 0, '127.0.0.1', resolve); });
  const port = server.address().port;
  return {
    url: `http://127.0.0.1:${port}`, port, seen, misses,
    async close() { server.closeAllConnections(); await new Promise(r => server.close(r)); },
  };
}

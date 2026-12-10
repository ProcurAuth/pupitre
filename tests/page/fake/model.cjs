// SPDX-License-Identifier: MIT OR Apache-2.0
// The model of the demo data. It builds, from a seed (tests/page/seed/), the object that the fake API reads and
// that the checks of the page read as `window.__seed`. It is plain ES5 so that the same text runs in Node and in
// the page: the harness puts it into the page through CDP.
//
//   const createModel = require('./model.cjs');   // Node
//   const D = createModel(seed);
//
// `D` keeps the data of the seed (hostsOf, vars, hostVarDefs, playbooks, files, roles, refused, problems, runs,
// keys, opt) and the functions that read the text of the files: pbOf, eligible, closure, playsOf, planOf, hostVar,
// cfgAll, locate, write. The functions are the ones that the first design had.
(function (root) {
  'use strict';
  function createModel(seed) {
    var D = JSON.parse(JSON.stringify(seed));
    var F = D.files, V = D.vars, HV = D.hostVarDefs, PB = D.playbooks, ROLES = D.roles;
    D.rev = 0;
    D.host = {};
    D.inventories.forEach(function (inv) { D.hostsOf[inv].forEach(function (h) { D.host[inv + ':' + h.id] = h; }); });
    D.hostObj = function (inv, id) { return D.host[inv + ':' + id]; };

  D.pbOf = function (file) { for (var i = 0; i < PB.length; i++) if (PB[i].file === file) return PB[i]; return PB[0]; };
  /* the groups that the plays of a playbook target: the literal hosts: values, and the groups named by the input of a computed hosts: */
  D.pbGroups = function (p) {
    var g = p.groups.slice();
    if (p.hostsVar) { var v = D.vars[p.hostsVar], val = v && v.value != null ? String(v.value) : ''; val.split(/[:,]/).forEach(function (x) { x = x.trim(); if (x) g.push(x); }); }
    return g;
  };
  D.eligible = function (p, h) { var g = D.pbGroups(p); return g.indexOf('all') >= 0 || g.indexOf(h.group) >= 0; };
  function yval(t, v) {
    if (t === 'bool') return v ? 'true' : 'false';
    if (t === 'num') return String(v);
    if (t === 'list') return '[' + v.join(', ') + ']';
    var s = String(v);
    return /^[A-Za-z0-9_.\/-]+$/.test(s) && !/^(true|false|null|yes|no|\d.*)$/i.test(s) ? s : JSON.stringify(s);
  }
  D.yval = yval;
  D.parse = function (t, s) {
    s = String(s).trim();
    if (t === 'bool') return s === 'true';
    if (t === 'num') return isNaN(+s) || s === '' ? s : +s;
    if (t === 'list') return s.replace(/^\[|\]$/g, '').split(',').map(function (x) { return x.trim(); }).filter(Boolean);
    if (/^".*"$/.test(s)) { try { return JSON.parse(s); } catch (e) { return s.slice(1, -1); } }
    return s;
  };
  D.show = function (t, v) { return t === 'bool' ? !!v : t === 'list' ? (v || []).join(', ') : String(v == null ? '' : v); };
  /* line of a variable in a file (1-based), or 0 */
  D.locate = function (file, name) {
    var L = (F[file] || '').split('\n'), re = new RegExp('^\\s*(?:-\\s+name:\\s*)?' + name + '\\s*(?::|=|$)');
    for (var i = 0; i < L.length; i++) if (re.test(L[i])) return i + 1;
    return 0;
  };
  /* write a value into the text of a file (a line that exists, or a new line at the end) */
  D.write = function (file, name, t, value, prompt) {
    var L = (F[file] || '---\n').replace(/\n$/, '').split('\n'), i = D.locate(file, name) - 1;
    if (i < 0) { L.push(name + ': ' + yval(t, value)); }
    else if (prompt) { for (var k = i + 1; k < L.length; k++) if (/^\s+default:/.test(L[k])) { L[k] = L[k].replace(/default:.*/, 'default: ' + JSON.stringify(String(value))); break; } }
    else L[i] = L[i].replace(/^(\s*[A-Za-z0-9_]+:\s*).*$/, function (m, a) { return a + yval(t, value); });
    F[file] = L.join('\n') + '\n'; D.rev++;
  };
  D.whereOf = function (p, n) {
    return p.path;
  };
  function norm(path) {
    var out = [];
    path.split('/').forEach(function (x) { if (x === '..') out.pop(); else if (x && x !== '.') out.push(x); });
    return out.join('/');
  }
  function dirOf(path) { return path.split('/').slice(0, -1).join('/'); }
  /* plays, imported playbooks, roles and vars_files of one playbook file */
  D.parsePlaybook = function (path) {
    var L = (F[path] || '').split('\n'), res = { path: path, plays: [], imports: [] }, cur = null, sec = '';
    L.forEach(function (l, i) {
      var m;
      if ((m = /^- import_playbook:\s*(\S+)/.exec(l))) { res.imports.push({ path: norm(dirOf(path) + '/' + m[1]), line: i + 1 }); cur = null; return; }
      if ((m = /^- name:\s*(.*)$/.exec(l))) { cur = { name: m[1], line: i + 1, file: path, keys: {}, roles: [], varsFiles: [] }; res.plays.push(cur); sec = ''; return; }
      if (!cur) return;
      if ((m = /^  ([a-z_]+):\s*(.*)$/.exec(l))) { sec = m[1]; cur.keys[m[1]] = m[2]; return; }
      if ((m = /^    - (\S+)\s*$/.exec(l))) { if (sec === 'roles') cur.roles.push(m[1]); else if (sec === 'vars_files') cur.varsFiles.push(m[1]); }
      if ((m = /^    - name:\s*(.*)$/.exec(l)) && sec === 'tasks') cur.incl = (cur.incl || []).concat([{ name: m[1], line: i + 1 }]);
      if ((m = /^        name:\s*(\S+)/.exec(l)) && cur.incl) cur.incl[cur.incl.length - 1].role = m[1];
      if ((m = /^        tasks_from:\s*(\S+)/.exec(l)) && cur.incl) { cur.incl[cur.incl.length - 1].from = m[1]; }
    });
    return res;
  };
  /* all plays in run order, with the plays of the imported playbooks */
  D.playsOf = function (p) {
    var out = [];
    (function walk(path, depth) {
      if (depth > 4 || !F[path]) return;
      var r = D.parsePlaybook(path), ev = [];
      r.imports.forEach(function (im) { ev.push({ line: im.line, imp: im }); });
      r.plays.forEach(function (pl) { ev.push({ line: pl.line, play: pl }); });
      ev.sort(function (a, b) { return a.line - b.line; }).forEach(function (e) { if (e.imp) walk(e.imp.path, depth + 1); else out.push(e.play); });
    })(p.path, 0);
    return out;
  };
  /* a glob from a name with a variable: restart_{{ x }}.yml -> restart_*.yml */
  function globOf(name) { return new RegExp('^' + name.split(/\{\{[^}]*\}\}/).map(function (x) { return x.replace(/[.+^$()|[\]\\]/g, '\\$&'); }).join('[^/]*') + '$'); }
  /* the files that the playbook uses for the inventory and the hosts: [{path, dynamic}] */
  D.closure = function (p, inv, sel) {
    var out = [], seen = {};
    function add(path, dyn) { if (!F[path] || seen[path]) return; seen[path] = 1; out.push({ path: path, dynamic: !!dyn }); }
    add('ansible.cfg');
    (function walk(path, depth) {
      if (depth > 4 || !F[path]) return;
      add(path);
      var r = D.parsePlaybook(path);
      r.imports.forEach(function (im) { walk(im.path, depth + 1); });
      r.plays.forEach(function (pl) {
        pl.varsFiles.forEach(function (v) { if (v.indexOf('{{') < 0) add(norm(dirOf(path) + '/' + v)); });
        var starts = pl.roles.map(function (r0) { return { role: r0, from: 'main.yml' }; }).concat((pl.incl || []).filter(function (x) { return x.role; }).map(function (x) { return { role: x.role, from: x.from || 'main.yml' }; }));
        starts.forEach(function (st) {
          var r0 = st.role, base = 'roles/' + r0 + '/', todo = ['tasks/' + st.from], done = {};
          Object.keys(F).forEach(function (f) { if (f.indexOf(base) === 0 && /^(meta\/|defaults\/main\.yml$|vars\/main\.yml$|handlers\/main\.yml$)/.test(f.slice(base.length))) add(f); });
          while (todo.length) {
            var tf = todo.shift(); if (done[tf] || !F[base + tf]) continue; done[tf] = 1; add(base + tf);
            F[base + tf].split('\n').forEach(function (l) {
              var m;
              if ((m = /(?:import_tasks|include_tasks):\s*(?:"([^"]+)"|(\S+))/.exec(l))) {
                var nm = m[1] || m[2];
                if (nm.indexOf('{{') < 0) todo.push('tasks/' + nm);
                else { var g = globOf(nm); Object.keys(F).forEach(function (f) { if (f.indexOf(base + 'tasks/') === 0 && g.test(f.slice((base + 'tasks/').length))) { add(f, true); } }); }
              } else if ((m = /^\s+src:\s*"?([^"\s]+)"?/.exec(l))) {
                if (m[1].indexOf('{{') < 0) { add(base + 'templates/' + m[1]); add(base + 'files/' + m[1]); }
              }
            });
          }
        });
      });
    })(p.path, 0);
    (p.extra_files || []).forEach(function (f) { add(f); });
    var base = 'inventories/' + inv.toLowerCase() + '/', hs = sel.map(function (id) { return D.hostObj(inv, id); }).filter(Boolean), groups = {};
    add(base + 'hosts.yml');
    if (hs.length) add(base + 'group_vars/all.yml');
    hs.forEach(function (h) { groups[h.group] = 1; });
    D.groupOrder.forEach(function (g) { if (groups[g]) add(base + 'group_vars/' + g + '.yml'); });
    hs.forEach(function (h) { add(base + 'host_vars/' + h.id + '.yml'); });
    return out;
  };

  var CFG_DEFAULTS = [['timeout', '10'], ['gathering', 'implicit'], ['become_method', 'sudo']];
  var CFG_FIXED = { host_key_checking: 'True', retry_files_enabled: 'False' };
  var CFG_INFO = {
    inventory: ['Inventory of the run. The selector at the top chooses it.', '--inventory'],
    roles_path: ['Folders where Ansible looks for roles.', ''],
    forks: ['Number of hosts that Ansible works on at the same time.', '--forks'],
    host_key_checking: ['A run never trusts an unknown host key.', ''],
    retry_files_enabled: ['Pupitre keeps no .retry file. The run record lists the failed hosts.', ''],
    pipelining: ['Send the module and run it in one SSH session.', ''],
    ssh_args: ['Extra arguments of the ssh command.', '--ssh-common-args'],
    timeout: ['Seconds to wait for the SSH connection.', '--timeout'],
    gathering: ['When Ansible gathers the facts of a host.', ''],
    become_method: ['Method that gives the rights of another user.', '--become-method']
  };
  var CFG_WHY = { inventory: 'The top selector sets it.', host_key_checking: 'Unknown host keys are refused.', retry_files_enabled: 'Pupitre keeps no .retry file.' };
  D.cfgRows = function (inv) {
    var L = (F['ansible.cfg'] || '').split('\n'), sec = '', file = [], seen = {}, rows = [], m;
    L.forEach(function (l, i) { if ((m = /^\[(\w+)\]/.exec(l))) sec = m[1]; else if ((m = /^(\w+)\s*=\s*(.*)$/.exec(l))) file.push({ key: m[1], value: m[2], sec: sec, line: i + 1 }); });
    var WHY = CFG_WHY;
    rows.push({ key: 'inventory', value: 'inventories/' + inv.toLowerCase() + '/hosts.yml', fixed: true, why: WHY.inventory }); seen.inventory = 1;
    file.forEach(function (d) {
      if (seen[d.key]) return; seen[d.key] = 1;
      if (CFG_FIXED[d.key] != null) rows.push({ key: d.key, value: CFG_FIXED[d.key], fixed: true, why: WHY[d.key] });
      else rows.push({ key: d.key, value: d.value, line: d.line });
    });
    Object.keys(CFG_FIXED).forEach(function (k) { if (!seen[k]) { seen[k] = 1; rows.push({ key: k, value: CFG_FIXED[k], fixed: true, why: WHY[k] }); } });
    CFG_DEFAULTS.forEach(function (x) { if (!seen[x[0]]) rows.push({ key: x[0], value: x[1], dflt: true }); });
    return rows;
  };
  D.cfgGet = function (key) { var m = new RegExp('^' + key + '\\s*=\\s*(.*)$', 'm').exec(F['ansible.cfg'] || ''); if (m) return m[1]; for (var i = 0; i < CFG_DEFAULTS.length; i++) if (CFG_DEFAULTS[i][0] === key) return CFG_DEFAULTS[i][1]; return ''; };
  D.cfgSet = function (key, value, sec) {
    var L = F['ansible.cfg'].replace(/\n$/, '').split('\n'), re = new RegExp('^' + key + '\\s*='), i, from = 0, to = L.length, at;
    if (sec) { at = L.indexOf('[' + sec + ']'); if (at >= 0) { from = at + 1; to = from; while (to < L.length && !/^\[/.test(L[to])) to++; } else { from = to = L.length; } }
    for (i = from; i < to; i++) if (re.test(L[i])) { L[i] = key + ' = ' + value; F['ansible.cfg'] = L.join('\n') + '\n'; return; }
    var hd = '[' + (sec || 'defaults') + ']'; at = L.indexOf(hd);
    if (at < 0) { if (L.length && L[L.length - 1] !== '') L.push(''); L.push(hd, key + ' = ' + value); }
    else { var end = at + 1; while (end < L.length && !/^\[/.test(L[end])) end++; while (end > at + 1 && L[end - 1] === '') end--; L.splice(end, 0, key + ' = ' + value); }
    F['ansible.cfg'] = L.join('\n') + '\n';
  };
  /* every option of ansible.cfg: the keys of the file, the keys that Pupitre fixes and the defaults of the others */
  D.cfgAll = function (inv) {
    var L = (F['ansible.cfg'] || '').split('\n'), sec = '', file = {}, m, by = {}, rows = [];
    L.forEach(function (l, i) { if ((m = /^\[(\w+)\]/.exec(l))) sec = m[1]; else if ((m = /^(\w+)\s*=\s*(.*)$/.exec(l))) file[sec + ':' + m[1]] = { sec: sec, k: m[1], value: m[2], line: i + 1 }; });
    (D.opt || []).forEach(function (o) { var r = { s: o.s, k: o.k, m: o.m, t: o.t, c: o.c, v: o.v, fixed: !!o.f && o.k !== 'forks' && o.k !== 'ssh_args' }; by[o.s + ':' + o.k] = r; rows.push(r); });
    Object.keys(file).reverse().forEach(function (id) { if (!by[id]) { var f0 = file[id], inf = CFG_INFO[f0.k], r = { s: f0.sec || 'defaults', k: f0.k, m: inf ? inf[0] : '', t: 's', v: '' }; by[id] = r; rows.unshift(r); } });
    rows.forEach(function (r) {
      var f = file[r.s + ':' + r.k];
      if (r.k === 'inventory') { r.fixed = true; r.value = 'inventories/' + inv.toLowerCase() + '/hosts.yml'; r.set = true; r.line = f && f.line; }
      else if (CFG_FIXED[r.k] != null) { r.fixed = true; r.value = CFG_FIXED[r.k]; r.set = !!f; r.line = f && f.line; }
      else if (f) { r.value = f.value; r.set = true; r.line = f.line; }
      else { r.value = r.v; r.set = false; }
      r.why = r.fixed ? (CFG_WHY[r.k] || 'Pupitre sets it for each run.') : '';
    });
    var order = [], seen = {}; rows.forEach(function (r) { if (!seen[r.s]) { seen[r.s] = 1; order.push(r.s); } });
    rows.sort(function (a, b) { return order.indexOf(a.s) - order.indexOf(b.s); });
    return rows;
  };
  function indentOf(l) { return /^ */.exec(l)[0].length; }
  function blank(l) { return /^\s*(#.*)?$/.test(l); }
  /* the list items of lines [a, b) that start at the indent ind */
  function parseItems(L, a, b, ind, ctx) {
    var out = [], i = a, re = new RegExp('^ {' + ind + '}- name:\\s*(.*)$');
    while (i < b) {
      var m = re.exec(L[i]);
      if (!m) { i++; continue; }
      var j = i + 1;
      while (j < b && (blank(L[j]) || indentOf(L[j]) > ind || (indentOf(L[j]) === ind && !/^ *- /.test(L[j])))) j++;
      var keys = {}, order = [], k;
      for (k = i + 1; k < j; k++) { var km = new RegExp('^ {' + (ind + 2) + '}([A-Za-z_][\\w.]*):\\s*(.*)$').exec(L[k]); if (km) { keys[km[1]] = { line: k, val: km[2] }; order.push(km[1]); } }
      var flags = [];
      if (keys.when) flags.push('when');
      if (keys.loop || keys.with_items || keys.with_dict || keys.until) flags.push('loop');
      if (keys.check_mode && /false/.test(keys.check_mode.val)) flags.push('check_mode:false');
      var name = m[1].replace(/^"(.*)"$/, '$1'), node;
      function endOf(key) { var at = order.indexOf(key), nx = order[at + 1]; return nx ? keys[nx].line : j; }
      if (keys.block) {
        node = { kind: 'group', gtype: 'block', name: name, file: ctx.file, path: ctx.path, line: i + 1, flags: flags, children: parseItems(L, keys.block.line + 1, endOf('block'), ind + 4, ctx) };
        if (keys.rescue) node.children = node.children.concat([{ kind: 'group', gtype: 'rescue', name: 'rescue', file: ctx.file, path: ctx.path, line: keys.rescue.line + 1, flags: [], children: parseItems(L, keys.rescue.line + 1, endOf('rescue'), ind + 4, ctx) }]);
        if (keys.always) node.children = node.children.concat([{ kind: 'group', gtype: 'rescue', name: 'always', file: ctx.file, path: ctx.path, line: keys.always.line + 1, flags: [], children: parseItems(L, keys.always.line + 1, endOf('always'), ind + 4, ctx) }]);
      } else {
        var mk = order.filter(function (x) { return /^(ansible\.builtin\.|[a-z_]+\.[a-z_]+\.)?[a-z_]+$/.test(x) && ['name', 'when', 'loop', 'register', 'notify', 'vars', 'become', 'tags', 'until', 'retries', 'delay', 'changed_when', 'failed_when', 'check_mode', 'no_log', 'run_once', 'loop_control', 'with_items', 'ignore_errors'].indexOf(x) < 0; })[0] || 'debug';
        var mod = mk.split('.').pop(), val = (keys[mk] && keys[mk].val || '').replace(/^"(.*)"$/, '$1');
        if ((mod === 'import_tasks' || mod === 'include_tasks') && val) {
          var path = ctx.base + 'tasks/' + val, kids = val.indexOf('{{') < 0 && F[path] ? parseFile(path, ctx.base, val) : null;
          if (kids) node = { kind: 'group', gtype: mod, name: name, file: val, path: path, line: i + 1, flags: flags, children: kids };
          else node = { kind: 'step', name: name, module: mod, file: ctx.file, path: ctx.path, line: i + 1, flags: flags.concat(['dynamic']) };
        } else node = { kind: 'step', name: name, module: mod, file: ctx.file, path: ctx.path, line: i + 1, flags: flags };
        if (node.kind === 'step') {
          var cl = L.slice(i, j); while (cl.length && blank(cl[cl.length - 1])) cl.pop();
          node.code = cl.map(function (x) { return x.slice(Math.min(ind, indentOf(x))); }).join('\n');
          node.uses = [];
          (node.code.match(/\{\{\s*([A-Za-z_][A-Za-z0-9_]*)/g) || []).forEach(function (x) { var n = x.replace(/\{\{\s*/, ''); if (node.uses.indexOf(n) < 0) node.uses.push(n); });
        }
      }
      out.push(node); i = j;
    }
    return out;
  }
  function parseFile(path, base, file) { return parseItems(F[path].split('\n'), 0, F[path].split('\n').length, 0, { path: path, file: 'tasks/' + file, base: base }); }
  var PLANS = {}; D.rev = 0;
  D.planOf = function (p) {
    if (PLANS[p.file] && PLANS[p.file].k === D.rev) return PLANS[p.file].v;
    var id = 0;
    function number(nodes) { nodes.forEach(function (n) { if (n.kind === 'step') n.id = ++id; else number(n.children); }); }
    function count(nodes) { return nodes.reduce(function (a, n) { return a + (n.kind === 'step' ? 1 : count(n.children)); }, 0); }
    var plays = D.playsOf(p).map(function (pl, pi) {
      var kids = [];
      pl.roles.forEach(function (r0) { var base = 'roles/' + r0 + '/'; if (F[base + 'tasks/main.yml']) kids.push({ kind: 'group', gtype: 'role', name: r0, file: 'tasks/main.yml', path: base + 'tasks/main.yml', line: 0, flags: [], children: parseFile(base + 'tasks/main.yml', base, 'main.yml') }); });
      (pl.incl || []).forEach(function (x) { var base = 'roles/' + x.role + '/', from = x.from || 'main.yml'; if (F[base + 'tasks/' + from]) kids.push({ kind: 'group', gtype: 'role', name: x.name, role: x.role, file: 'tasks/' + from, path: base + 'tasks/' + from, line: x.line, flags: [], children: parseFile(base + 'tasks/' + from, base, from) }); });
      var sr = pl.keys.serial;
      return { name: pl.name, mode: sr ? 'serial: ' + sr : 'all hosts at once', keys: pl.keys, children: kids, steps: 0 };
    });
    plays.forEach(function (pl) { number(pl.children); pl.steps = count(pl.children); });
    var flat = [];
    (function w(ns) { ns.forEach(function (n) { if (n.kind === 'step') flat.push(n); else w(n.children); }); })(plays.reduce(function (a, pl) { return a.concat(pl.children); }, []));
    var v = { plays: plays, steps: flat };
    PLANS[p.file] = { k: D.rev, v: v };
    return v;
  };
  D.tasks = function (p) { return D.planOf(p).steps.map(function (s) { return s.name; }); };
  D.refusedOf = function (p) { var R = ROLES[p.role]; return R ? R.refused.map(function (f) { return 'roles/' + p.role + '/' + f; }) : []; };
  D.lastFailed = function (inv, hid) {
    for (var i = D.runs.length - 1; i >= 0; i--) { var r = D.runs[i]; if (r.inv === inv && r.st[hid]) return r.st[hid] === 'failed' || r.st[hid] === 'unreachable'; }
    return false;
  };

    /* ---- reads that the fake API needs ---- */
    /* The variable `name` on the host `h`: the file that defines it, its line and its value. `defined` is false when the host has no such variable. */
    D.hostVar = function (inv, h, name) {
      var o = HV[name], base = 'inventories/' + inv.toLowerCase() + '/', hv = base + 'host_vars/' + h.id + '.yml';
      var txt = F[hv] || '', m = txt.match(new RegExp('^' + name + ':\\s*(.*)$', 'm'));
      var out = { name: name, t: o.t, d: o.d, secret: !!o.secret, defined: true, layer: 'host_vars', file: hv };
      if (m) { out.value = D.parse(o.t, m[1]); out.line = D.locate(hv, name); return out; }
      if (o.where === 'group') {
        if (o.group !== h.group) { out.defined = false; return out; }
        out.layer = 'group_vars'; out.file = base + 'group_vars/' + o.group + '.yml'; out.value = o.val; out.line = D.locate(out.file, name); return out;
      }
      if (o.where === 'role') { out.layer = 'role_defaults'; out.file = 'roles/' + o.role + '/defaults/main.yml'; out.value = o.def; out.line = D.locate(out.file, name); return out; }
      out.defined = false; return out;
    };
    return D;
  }
  if (typeof module !== 'undefined' && module.exports) module.exports = createModel;
  else root.createPupitreModel = createModel;
})(typeof globalThis !== 'undefined' ? globalThis : this);

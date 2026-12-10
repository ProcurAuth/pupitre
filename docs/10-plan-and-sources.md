# Pupitre specification, part 10: the plan and the sources of a variable

This part uses ASD-STE100 Simplified Technical English. Part 1 gives the rules of the document.

## 10. The plan and the sources of a variable

### 10.1 Purpose

The server computes what the Run, Details and Hosts tabs show for a pair and its selected hosts. The page never parses Ansible. It shows these things:

1. The targeted hosts, the Run variables and the plays with their rollout.
2. The used files, and whether the pair needs a vault password.
3. The steps of the playbook, in the order of Ansible, with the variables that each step reads.
4. For each variable on a host, the layer that gives its value, and the layers that this value overrides.
5. The connection and the SSH user of each host, and the Ansible options.

The plan is information. Ansible stays the authority on what a run does. When the plan cannot know a fact, it says "unknown" and gives the reason (10.7). It never guesses.

The run uses two results of the same computation: the SSH user of each host (4.13) and the used files (4.10). So the page and the run agree.

### 10.2 Terms

| Term | Meaning |
|---|---|
| Helper | The program of 10.3. It reads the files of the folder with ansible-core. |
| Outline | What the helper reads from one playbook: the plays, the steps, the uses, the variables that the code defines, and the files that it read (10.8). |
| Step | One task or one handler of a play, with its place in the code. |
| Use | One read of a variable by a step: the name of the variable and the path inside it (10.6). |
| Layer | One place where Ansible reads a value (10.13). |
| Chain | The layers that give a variable a value for a step on a host, the winner first (10.13). |
| Problem | A fact that can make a step fail, or make a step use another value than a person expects (10.19). |
| Plan | The outline, and the values that the helper computes with it for the selected hosts. |

### 10.3 The helper

The binary holds the helper `pupitre_plan.py`, as it holds the callback plugin (4.25). The server writes the helper into `<plan>` (below). Then it starts its own binary with the command `sandbox-exec` and the rules of the phase `plan` (4.20). That process starts the Python interpreter of ansible-core with these arguments, as separate items, with no shell:

```text
<runner.ansible_python> -I -B <plan>/pupitre_plan.py <plan>/input.json <plan>/out
```

- `runner.ansible_python` is the interpreter that runs `runner.ansible_playbook` (6.12). So the helper loads the same `ansible` package and the same collections as a run.
- `-I` makes Python ignore the variables `PYTHON*` and the folder of the user. `-B` makes Python write no bytecode.
- The arguments hold paths only. They never hold a value, a host name or a variable name.
- The phase `plan` of the sandbox lets the helper read the plan folder and the system paths of 4.20. It gives no network right and no write right outside `out`.
- The helper has a session of its own. Its standard input is `/dev/null`. Its standard output and its standard error go to the file `helper.log` of the plan folder.
- The server stops the process group with `SIGKILL` at `runner.plan.timeout` (6.12). It removes `<plan>` when the helper ends, whatever its result. On demand, it removes the whole plan folder.

**The plan folder.** The helper runs in a plan folder with the shape of a run folder (4.11). So the rules of the phase `plan` apply to it (4.20). For a run, the plan folder is the run folder, and the helper reads the copy of the run (4.10). On demand, the server makes the folder `<runner.work_dir>/plans/<name>` with the mode 0700 and a new name for each plan. It holds `copy/`, `empty/`, `sandbox.json`, `cgroup.json` (4.21) and `plan/`. In this part, `<plan>` is the folder `plan/` of the plan folder.

With `runner.cgroup = "delegated"`, the leaf cgroup of a plan on demand is `<base>/run-plan-<name>`, with the bounds of a run (4.21). The server removes the leaf when the helper ends.

The helper starts with the process variables of 4.19, without the variable `PUPITRE_EVENTS_FILE`. `HOME`, `TMPDIR`, `ANSIBLE_LOCAL_TEMP` and `ANSIBLE_CONFIG` name a folder or a file of the plan folder. The file `ansible.cfg` of the plan folder holds two sets of options. These are the forced options of 4.12 that name a path or a plugin, and the options of the folder file. It has no callback, no key, no vault password file and no SSH setting.

The helper does these steps in this order:

1. It loads the inventory of the pair with the inventory plugins `yaml` and `ini` and the vars plugin `host_group_vars` of ansible-core. It matches no `hosts:` pattern: `pupitre-core` does it (10.10).
2. It loads the playbook with the loader of Ansible: the `DataLoader`, then each play with `Play.load`. This loads the roles with their `defaults`, `vars`, `tasks`, `handlers` and dependencies, and each static import.
3. It loads the file of each `include_tasks` and each `include_role`, with the same functions of Ansible as the strategy of a run. For a nested include outside a role, it looks in the folders of the includes above it, then in the folder of the playbook.
4. It reads the file of each `vars_files` item and of each `include_vars` step.
5. It finds the template file of each step of the module `ansible.builtin.template`, in the search path of the module. It reads the uses of the file. A step with no file gets `load_error`.
6. It walks the plays, the blocks, the tasks and the handlers in the order of Ansible. A block includes its parts `rescue` and `always`.
7. It computes the members of 10.8 and writes `out/plan.json`. Then it exits with the code 0.

The helper parses a template with the parser of Jinja2 only, and it never renders a template for a step. It never runs a task or a module. It never connects to a host.

### 10.4 The input of the helper

The server writes a copy of the files of the volume into the plan folder, under `copy/`. For a run, this is the copy of the run (4.10). The copy holds no refused file (2.7) and no file of `storage.volume.excluded_dirs` (6.10). The copy is at most `limits.max_volume_bytes` bytes (6.14). The helper reads only this copy. The paths of the input are relative to the plan folder.

The input file `input.json` is in the canonical form of 2.9:

```json
{
  "format": 1,
  "hosts": [],
  "inventory": "copy/inventories/production/hosts.yml",
  "limits": {
    "max_bytes": 8388608,
    "max_files": 2000,
    "max_memory": 1073741824,
    "max_steps": 5000,
    "max_uses_per_step": 256
  },
  "playbook": "copy/playbooks/site.yml",
  "values": {}
}
```

- `hosts` is an empty list and `values` is an empty object. So the outline is the same for each selection and each value, and one cache entry serves a pair (2.26). `pupitre-core` computes the targeted hosts and the layers of each host from the outline (10.10, 10.13).
- The input holds no vault password. A vault value stays opaque (9.9, 10.5).

The server reads the files of `out` with `O_NOFOLLOW`. Each one MUST be a regular file. `out` MUST hold the file `plan.json` and no other entry. The server removes the plan folder with no follow of a link.

The server checks the output before it keeps it, in this order:

1. The file is `runner.plan.max_bytes` or less.
2. The file passes the strict JSON reader of 2.10 and the closed forms of 10.8.
3. Each path in the file is a path of the copy, in the form of 10.8.
4. Each file of the member `files` of the outline is a file of the copy, with the same SHA-256.

A failure gives the plan the reason `invalid_output`, or `limit` for a bound of 10.23 (10.20). So the server keeps no path and no hash that the copy does not hold.

The exit codes of the helper are 0 for a success, and 2 for an error of the helper or a refused action. The code 3 is a `MemoryError`, also when Ansible wraps it. The codes 4, 5 and 6 tell that the helper reached `max_bytes`, `max_files` or `max_steps`. The code 7 is a version of ansible-core that is not in the list of the helper. For the codes 4 to 7, the helper writes no output file.

### 10.5 What the helper refuses

The helper has these controls. They make the helper safe to run on any file of the volume.

1. It sets `RLIMIT_AS` to `max_memory` and `RLIMIT_FSIZE` to `max_bytes`, the soft and the hard limit, before it imports Ansible. A process cannot raise a hard limit, so code that it loads later cannot remove them.
2. It adds an audit hook (PEP 578) before it imports Ansible. The hook refuses a write outside the plan folder from the start. When the import of Ansible ends, it also refuses a socket connection, a name resolution, a process start and the module `ctypes`. A refusal that Ansible catches still gives the exit code 2 at the end. The hook is a defence in depth: the sandbox is the control (10.24).
3. It puts a guard on the entry points of the templates before it imports the code. The loader of Ansible evaluates some templates while it loads. Examples are the name of a role, the target of a static import and the fields of `import_role`. The guard covers the functions `template` of the templar and of the engine, and `get` of the loaders of the lookups and of the filters.
4. A text with no marker passes the guard as it is. A text with a marker gives the reason `load_error` with the class `template_at_load`, and the load of the play continues.
5. It reads no refused file, because the copy of 10.4 holds none. A play that needs a refused file gets `load_error` with the class of the error of Ansible.
6. It never decrypts a vault value or a vault file. A vault file that a play loads gives the reason `encrypted` (10.7).

The rules `A8` and `A9` of 9.3 refuse a template in the name of an import, an include, a role or a variable file. The rule `A10` refuses `import_playbook`. So the code that the helper reads has no such name. The YAML of the code can still hide a template from these rules (7.15). The guard above then stops it.

The helper uses internal interfaces of ansible-core, for example to read the file and the line of each task. It holds the list of the minor versions of ansible-core that its tests cover (10.25). Another version gives each plan the reason `unsupported_ansible` (10.20).

### 10.6 Uses

A use is one read of a variable by a step. The helper reads the uses of these fields of a task:

- each text of the arguments of the module, at each depth;
- `name`, `loop`, each `with_<lookup>`, `when`, `changed_when`, `failed_when`, `until`, `notify`, `vars`, `args`, `become_user` and `loop_control`;
- each other task keyword that can hold a template;
- the template file of a step of the module `ansible.builtin.template` (10.3).

The rules:

- A text that holds `{{` or `{%` is a template. The fields `when`, `changed_when`, `failed_when` and `until` are bare expressions, as Ansible reads them.
- The helper keeps each name that the template reads and does not set. A template sets a name with `{% set %}`, `{% for %}` and `{% macro %}`. This is the rule of `jinja2.meta.find_undeclared_variables`.
- For each name, the helper keeps the access path: each `.<attribute>`, each `[<constant text>]` and each `[<constant integer>]` after the name. Example: `app_config.limits["max_clients"]` gives the name `app_config` and the path `limits`, `max_clients`. A segment of the path is a text or an integer.
- A subscript that is not a constant ends the path. The use then has the member `open`: the step reads a part of the variable that the plan cannot name.
- `hostvars[inventory_hostname].<name>` and `vars["<name>"]` are uses of `<name>`. `hostvars["<host>"].<name>` is a use of `<name>` on that host. A use of `hostvars[inventory_hostname].x` has no member `host`, and a use of `hostvars["web-01"].x` has `"host": "web-01"`. Each other subscript of `hostvars` or `vars` gives the reason `indirect` (10.7).
- `{% include %}` or `{% import %}` of a template with a name that is not a constant gives the reason `indirect`.
- `lookup("vars", "<name>")` and `query("vars", "<name>")` are uses of `<name>`. Each other lookup gives the reason `lookup` with the name of its plugin. Its arguments can hold uses.
- A use is guarded when the template gives it a default with the filter `default` or `d`. A use is also guarded when a condition of the step tests it with `is defined`, `is undefined` or `is none`. A guarded use never gives the problem `undefined` (10.19).
- The helper keeps one use for each name and path of a step, with the list of the fields that read it.

A step with more than `max_uses_per_step` uses has no uses and the reason `too_many_uses`. The helper never cuts a list.

### 10.7 Unknowns

The code of a playbook decides some facts at run time. The plan marks these facts unknown with a reason from this closed list:

| Reason | Cause | What the plan shows |
|---|---|---|
| `indirect` | `hostvars`, `vars` or `lookup("vars")` with a name that is not a constant | A use of an unknown variable |
| `lookup` | A lookup other than `vars`. The rule `A6` permits only the lookups of `playbooks.lookups` (9.3). | The name of the plugin. The value comes from outside the variables. |
| `hosts_pattern` | The `hosts` of a play is a pattern that the helper cannot read (10.10) | The targets of the play are unknown. |
| `templated_fact` | A `set_fact` whose names come from a template | The names that the step defines are unknown. |
| `encrypted` | A value or a file of Ansible Vault. The helper never decrypts it (10.5). | The variable shows as `hidden`. The step shows no value. |
| `too_many_uses` | A step above `runner.plan.max_uses_per_step` | The step has no uses. |
| `load_error` | The loader of Ansible refused a part of the code | The play has no step. The reason holds the class of the error, and the file and the line when Ansible gives them. |

The plan never evaluates a condition or a loop. So it never tells if a step runs on a host, or how many times. It shows these facts as flags of the step (10.8). A step with the tag `never` has the flag `never`, because a run gives no `--tags` (4.16).

### 10.8 The outline

The outline is one canonical object (2.9). Example, cut to one play and one step:

```json
{
  "ansible": "2.19.4",
  "files": {
    "playbooks/site.yml": "<64 hex>",
    "roles/app/defaults/main.yml": "<64 hex>",
    "roles/app/tasks/main.yml": "<64 hex>",
    "roles/app/templates/app.conf.j2": "<64 hex>"
  },
  "format": 1,
  "playbook": "playbooks/site.yml",
  "plays": [
    {
      "check_mode_off": false,
      "controller": false,
      "facts": "yes",
      "handlers": [],
      "hosts": "web",
      "name": "Deploy the application",
      "play": 1,
      "sets": [1],
      "steps": [
        {
          "action": "ansible.builtin.template",
          "defines": [{"how": "register", "name": "conf_file"}],
          "file": "roles/app/tasks/main.yml",
          "flags": ["notify"],
          "key": "<64 hex>",
          "line": 14,
          "name": "Write the configuration file",
          "role": "app",
          "sets": [1],
          "unknown": [],
          "uses": [
            {"fields": ["template"], "name": "app_config", "path": ["limits", "max_clients"]}
          ]
        }
      ],
      "unknown": []
    }
  ],
  "reserved": ["group_names", "groups", "hostvars", "inventory_hostname", "omit"],
  "sets": [
    {
      "file": "roles/app/defaults/main.yml",
      "id": 1,
      "role": "app",
      "source": "role_default",
      "variables": [
        {"line": 3, "name": "app_port", "value": {"kind": "integer", "text": "7443"}}
      ]
    }
  ],
  "status": "complete"
}
```

The members:

| Member | Rule |
|---|---|
| `ansible` | The version of ansible-core, as `ansible-playbook --version` gives it. |
| `files` | Each file that the helper read, with its SHA-256. At most `runner.plan.max_files` files. The path is relative to the root of the volume. |
| `playbook` | The path of the playbook. |
| `plays` | The plays in the order of the run. |
| `reserved` | The names that ansible-core reserves for its own variables, as the helper reads them from ansible-core. |
| `sets` | Each set of variables that the code defines (below). |
| `status` | `complete`, or `partial` when a member `unknown` is not empty. The stored plan of a run can also be `failed` (10.20). |

The outline never holds an absolute path. A play has the members `play`, `name`, `hosts`, `facts`, `sets`, `steps`, `handlers`, `unknown`, `controller` and `check_mode_off`:

- `play` is the number of the play from 1. `hosts` is the pattern as text.
- `facts` is `yes`, `no` or `unknown`.
- `controller` is true when the play has `connection: local` (9.7).
- `check_mode_off` is true when a step of the play has `check_mode` false or a template. The setting can be on the task, or on a block, a role or a play above it. The runner uses it for the host locks (4.5).
- `handlers` holds the steps with the flag `handler`, in the order of the play.

A step has these members:

| Member | Rule |
|---|---|
| `key` | The step key of 10.9. |
| `name` | The name of the task as the code writes it. A task with no name has the name of its action. |
| `action` | The full name of the module or the action, for example `ansible.builtin.template`. |
| `file`, `line` | The place of the task in the code. |
| `role` | The role of the task, when it is in a role. |
| `flags` | A list in byte order of: `check_mode_off`, `check_mode_on`, `dynamic`, `facts`, `handler`, `ignore_errors`, `loop`, `never`, `no_log`, `notify`, `run_once` and `when`. |
| `sets` | The ids of the sets of variables that the step sees, from the play to the step. |
| `uses` | The uses of 10.6: `name`, optional `path`, `fields`, optional `open`, optional `guarded`, optional `host`. |
| `defines` | The names that the step defines: `register`, `set_fact` or `loop_var` in `how`. |
| `include` | For an import or an include: `kind` and the constant `target`. |
| `unknown` | The reasons of 10.7 that apply to the step. |

Each entry of a member `unknown` is an object with the member `reason`. It can also have the members `class`, `file`, `line` and `plugin`, and no other member. An entry `load_error` has `class`: `template_at_load`, `template_src`, `include_recursion`, `include_depth`, `same_place`, or the name of the Python class of the error. An entry `lookup` has `plugin`.

A set of variables has `id`, `source`, `file`, optional `role` and `variables`. `source` is one of `play_vars`, `vars_file`, `include_vars`, `role_default`, `role_vars`, `block_vars`, `task_vars`, `role_param` or `include_param`. A variable has `name`, `line` and `value`. A value has `kind` and optional `text`, `uses` and `paths`:

| `kind` | Meaning | Other members |
|---|---|---|
| `text`, `integer`, `float`, `boolean`, `null` | A scalar | `text`: the scalar as YAML writes it, when it has 256 bytes or less |
| `template` | A text with a template marker | `text` when it has 256 bytes or less, and `uses`. A use in a value has no `fields`. |
| `object`, `list` | A mapping or a sequence | `paths`: each path inside it, names only, to a depth of 8 |
| `encrypted` | A value of Ansible Vault | None. The helper never decrypts it. |

### 10.9 The step key

The step key is the SHA-256, in 64 lower-case hexadecimal characters, of a text that the helper and the callback plugin make with one function. The function reads the task object of Ansible: the number of the play, and the file and the line of the task. It also reads the place of each import and each include that leads to the task. So the key tells nothing of the code to a reader of the events.

- The binary holds this function in the helper and in the plugin. A test checks that the two copies are the same bytes.
- One task of the same files gives the same key in the outline and in the events. The steps of an include in a loop give the same key at each item.
- Two tasks of one line of one file have one key. Two tasks with one key give one step, with the reason `load_error` of the class `same_place`, and the outline is `partial`. A role that a play names two times with different parameters gives two places, so two keys.
- At the start of each play, the plugin calls the function that notes the number of the play. So the key of a step in the events holds the number of its play.

The plugin adds the member `step`, the key, to the events of a task start and of a host result (4.25, 4.27). The page matches the key of an event with the `key` of a step of the plan. An event with a key that no step has is a step that is not in the plan. An example is a task of a play with the reason `load_error`.

The argument check that ansible-core adds before a role (4.25) is not a step. No file of the code holds it, so the outline has no step for it.

### 10.10 The targeted hosts

The targeted hosts are the hosts of the inventory that the `hosts:` patterns of the plays match. Pupitre uses the pattern rules of ansible-core. These are host and group names, `all`, `*` wildcards, and `,` or `:` for a union. They are also `:&` for an intersection, `:!` for an exclusion, subscripts such as `web[0:2]`, and `~` regular expressions. The result keeps the order of the inventory. A test compares the targeted hosts with the hosts that ansible-core gives for the same inventory and the same values (10.25).

A pattern can hold a template, for example `hosts: "{{ target_group }}"`. Pupitre puts the typed value of the Run variable `name` in place of each `{{ name }}`. The values come from the pair request (5.10), not from the outline. A pattern with another template form gives the reason `hosts_pattern` in the outline, because no value can make it readable.

While a value is absent, the pattern is unreadable. The pair answer then has `hosts_unreadable` equal to `true`, and the page shows the amber mark. The member `hosts_vars` names the Run variables that feed a pattern. The page asks again when one of these values changes.

The plays of the outline (10.8) give the patterns. `pupitre-core` matches them and gives the targeted hosts of the pair. A host that no play matches is not a targeted host. The selected hosts are a subset of the targeted hosts. A run refuses a selected host that is not a targeted host (4.4).

### 10.11 The used files

The used files are the files that a pair reads for the selected hosts. They are:

- the playbook, its roles and task files, its templates and its vars files;
- the hosts file of the inventory;
- the `group_vars` files of each group of the selected hosts, with `all` and each parent group, and the `host_vars` files of the selected hosts;
- `ansible.cfg`;
- the vault files that these files name.

A path with a template, for example in `include_tasks`, is `dynamic`. The analysis refuses such a path (rules `A8` and `A9`), so only a refused pair has a `dynamic` file. Pupitre changes each template of the path to a wildcard. Every file that a glob matches is in the list, and the list marks each one `dynamic`. The list is deterministic: the same files and the same selected hosts give the same list, in byte order. It has at most `runner.plan.max_files` paths (10.23, 7.10).

**The folders of a glob.** For an include of tasks, Pupitre tries the glob in four folders. These are the folder of the file of the step, the folders `tasks` and `vars` of its role, and the folder of the playbook. In each of these folders, it tries `<glob>` and `tasks/<glob>`. For `include_role` with a template in the name, the glob is `roles/<glob>/`, with each file below it.

The page shows these files in the Details tab (12.14). A run copies them (4.10). A refused file in the list blocks Check and Apply (4.4, 9.1).

### 10.12 The variables of the Run tab

The Run variables come from the first play of the playbook. They are:

- the variables of `vars:` of the play, kind `play`;
- the entries of `vars_prompt`, kind `prompt` (9.8);
- the required arguments of `argument_specs` of the roles of the play that have no value, kind `spec`.

`pupitre-core` reads `vars:`, `vars_prompt` and the `roles` entries of the first play from the playbook file (10.15). It reads the `argument_specs` of a role from `roles/<role>/meta/argument_specs.yml`, else from the key `argument_specs` of `roles/<role>/meta/main.yml`.

Section 5.10 gives the members of a Run variable. This section gives their rules.

| Member | Rule |
|---|---|
| `type` | `text`, `integer`, `float`, `boolean`, `list` or `object`. |
| `value` | The value in the file, or null. |
| `default` | The default of the `vars_prompt` entry or of the argument. |
| `required` | True for a `spec` variable that has no default. |
| `description` | The comment above the line, the prompt text, or the description of the argument. |
| `file`, `line` | The place of the variable. A `spec` variable with no line in the play has no `line`. |
| `read_only` | True when the page cannot edit the value (below). |
| `hidden` | True when the value is a vault value. |
| `host_mark` | The first selected host whose layer also defines the name (10.13). |

The type comes from the YAML value. For a `spec` variable it comes from `argument_specs.type`: `str` and `path` give `text`, `int` gives `integer`, `float` gives `float`, `bool` gives `boolean`, `list` gives `list`, and `dict` gives `object`. Another type of an argument gives `text` and `read_only`.

A variable is `read_only` in these cases:

- its value has the type `object`, the type `float` or the form of a nested list;
- its value has a template marker, or it is a vault value;
- its name starts with `ansible_`, because with `-e` it would change the connection that 4.5 and 4.13 resolved;
- it is a `vars_prompt` entry with `encrypt` or `confirm`, because with `-e` Ansible skips the prompt and gives the clear value.

A `read_only` variable is not in the variables of the run request. Its value in the file applies. The page shows `hidden` for a vault value, and the template text for a template.

The pair has at most `limits.max_run_vars` Run variables. A pair with more variables gives the code `limit_exceeded` (5.4).

### 10.13 The sources of a value

Ansible reads a variable from several layers. For a variable on a host, the layer that Ansible reads last wins. The server shows the layers in this order, weakest first. The page names only the layers that exist for the variable. Each layer has a name. A member `layer` of the API holds this name.

| Name | Layer | Example file | Note |
|---|---|---|---|
| `role_defaults` | Role defaults | `roles/app/defaults/main.yml` | The weakest layer. |
| `inventory_group_vars` | Inventory file group variables | `vars:` of a group in the hosts file | |
| `group_vars_all` | `group_vars/all` | `inventories/production/group_vars/all.yml` | |
| `group_vars` | `group_vars/<group>` | `inventories/production/group_vars/web.yml` | A child group wins over its parent group. At one depth, `ansible_group_priority` and then the group name decide. |
| `inventory_host_vars` | Inventory file host variables | A host entry in the hosts file | |
| `host_vars` | `host_vars/<host>` | `inventories/production/host_vars/web-01.yml` | Also a file of the folder `host_vars/<host>/`. |
| `play_vars` | Play `vars` and `vars_prompt` | `playbooks/site.yml` | |
| `play_vars_files` | Play `vars_files` | A file that `vars_files` names | |
| `role_vars` | Role variables | `roles/app/vars/main.yml` | Also `vars:` of a `roles` entry. |
| `block_task_vars` | Block and task variables | `vars:` of a block or a task | The inner block wins over the outer block. |
| `include_vars` | `include_vars` | A file that a step `include_vars` loads | |
| `role_params` | Role parameters | The keys of a `roles` entry that are not keywords, for example `- {role: app, app_port: 8080}` | |
| `include_params` | Include parameters | `vars:` of `include_role` and `include_tasks` | |
| `extra_vars` | Extra variables (`-e`) | The Run variables of the run (4.14) | The strongest layer. |

Pupitre reads the `group_vars` and the `host_vars` of the folder of the inventory only (2.2). A fact, a registered value, a loop variable and a name that Ansible reserves have no value in the plan. Their source is `fact`, `registered`, `loop` or `ansible`. A name with no layer has the source `undefined`. A name with a reason of 10.7 has the source `unknown`.

The chain of a use on a host lists each layer that defines the variable. The winner is first. An item of the chain has `layer`, `file`, `line` and `value`. The value is `hidden` for a vault value.

With `hash_behaviour = replace` (4.12), Ansible never merges two values: the winner is the value. For a use with a path, the path MUST exist in the value of the winner. A lower layer that has the path does not apply, and the plan gives the problem `replaced` (10.19).

The Hosts tab shows, for each cell, the winner of the host layers, with its file and line. The host layers are the layers of the table from role defaults to `host_vars/<host>`. Three layers of a play are stronger: play `vars`, play `vars_files` and role variables. When one of them also defines the name, the cell has the mark `play_wins`. A task of the play then sees the value of the play. The cell marks `overrides` when a host layer wins over a role default.

A Run variable that a host layer of a selected host also defines gets the `-e` mark. With `-e`, the Run value wins for the run. The matrix cell shows the host layer value, so the mark tells a person that the run uses another value.

### 10.14 The write target of a value

The page writes a value to a file when the user leaves a field (2.13). The server decides the file with this table.

| Where the user edits | Target file | Rule |
|---|---|---|
| Run tab, a `play` variable | Its line in the playbook | Change the value on the line `file:line` of the variable. |
| Run tab, a `prompt` variable | The `default:` of its `vars_prompt` entry | Add `default:` when the entry has none. |
| Run tab, a `spec` variable | The `vars:` of the first play | Add a line `name: value`. |
| Hosts tab, a cell | The host layer that defines the value | Inline in the hosts file, `host_vars/<host>.yml`, or a file of `host_vars/<host>/`. When no host layer defines it, add a line to `host_vars/<host>.yml`. A cell of a `group` or a `role` section also writes to a host layer. |
| Details tab, Variables view | The file where the variable wins, or the file that shadows it | The file of the layer that wins for the host of the view. |
| Ansible options block | `ansible.cfg` | Change the line, add a line to its section, or add the section. |

A `spec` variable has no line in the play, so a write adds the line to the `vars:` of the first play. If the play has no `vars:`, the write adds it. The forms of a write are the closed forms of 2.13. A value that holds a template marker is refused (2.13). The pair answer gives the key path of each Run variable (5.10). The page sends this path and makes no path itself.

### 10.15 The rollout

For each play, `pupitre-core` computes the rollout. It reads the keys of the play from the playbook file with the strict reader of 2.5. The rule `A10` refuses `import_playbook`, so the file holds each play. The rollout has these members:

- `serial`: a number, a percent, or a list;
- `strategy`, `throttle`, `order`, `max_fail_percentage` and `any_errors_fatal`;
- `batches`: the batches of the selected hosts, in the order of the run;
- `forks`, with its source (10.17).

`pupitre-core` makes the batches with the rule of `_get_serialized_batches` of ansible-core. A test compares them with the batches of ansible-core 2.19, 2.20 and 2.21 (10.25). With `order: shuffle`, or with a `serial` that holds a template, the plan gives no batches. The `--limit` of the run applies before `serial`: the batches hold the selected hosts only.

### 10.16 The connection and the SSH user of a host

`pupitre-core` gives, for each selected host, its connection: `ssh` or `local`. It reads `connection:` and `remote_user` of each play from the playbook file (10.15). A value that holds a template has no value, because the plan never renders a template.

The connection comes from the inventory, the vars files and the `connection:` of the plays, as ansible-core reads them. In Ansible, a variable `ansible_connection` wins over the `connection:` of a play. A host is `local` when its connection is `local` in each play that targets it. Else it is `ssh`.

For a host with the connection `ssh`, `pupitre-core` also gives the SSH user and its source: the file and the line. 4.13 defines the rule of the user. A host with no user has no SSH user, and the run is refused (4.4). The connection card of the Ansible options block shows the host, the user and the source. It has the fixed cap of rows of 7.10.

`pupitre-core` also gives the SSH port of each host with the connection `ssh`. The port is the value of `ansible_port`, else `remote_port` of the effective `ansible.cfg`, else 22.

### 10.17 The Ansible options of a pair

The helper asks ansible-core for the list of the options that it knows. For each option the server gives these members:

| Member | Meaning |
|---|---|
| `section`, `key` | The place in `ansible.cfg`. |
| `type`, `choices`, `default`, `meaning` | From ansible-core. |
| `value` | The value in effect. |
| `source` | `file`, `pupitre` or `default`. |
| `file`, `line` | The place in the folder `ansible.cfg`, when the source is `file`. |
| `set` | True when the option has a value in the folder `ansible.cfg` or in the forced options. |
| `forced`, `why` | True and the reason, when the option is a forced option (4.12). |
| `permitted` | True when the folder `ansible.cfg` can set the option (4.12). |
| `in_effect` | True when the source is `file` or `pupitre`. |

A row of the folder file whose option is neither forced nor permitted has no effect. Its value is the default, and the analysis gives `A17` at its line.

The value of a forced option has the source `pupitre`. The page shows it with a lock. `forks` is not a forced option. When the folder gives no `forks`, the value is `runner.forks` with the source `pupitre`, and `set` is true (4.12). The folder `ansible.cfg` can set `forks` up to `runner.forks` (4.12, 9.3).

### 10.18 The need for a vault password

The pair needs a vault password when a used file is a vault file, or a used file holds a `!vault` value. The page then asks for the vault password (12.9). A run of this pair with no sealed inputs is refused (4.4, 4.9).

### 10.19 Problems

A problem of the plan is a fact that a person should read before an Apply. It has the shape of 9.12, with a code of this table as `rule`. The list is closed:

| Code | Level | Rule |
|---|---|---|
| `undefined` | error | A use that is not guarded has the source `undefined` on a host that the play targets. |
| `replaced` | error | The winner of a use has no entry at the path, and a lower layer has the path (10.13). |
| `unknown` | info | A reason of 10.7 applies to a step. |

A value in two layers is not a problem: the chain shows it. A problem names the step, the use, and the hosts where it applies. A problem never stops a run, because a plan can be wrong where it is unknown.

A problem of the analysis (9.12) is a different result. It has a rule of 9.3, and it can block a run (4.4). `GET /api/plan` gives the problems of the plan (5.11).

### 10.20 When the helper runs, and its failures

The helper runs in two cases:

- On demand. The routes `POST /api/pair`, `GET /api/plan`, `GET /api/matrix` and `GET /api/options` (5.10 to 5.13) need its result. The server reads the cache first, with the key of 2.26. The route `POST /api/runs` needs it too (4.5).
- At the start of each run. The runner starts the helper for the pair, and keeps the result as the run plan (4.8, 2.26).

With `runner.enabled = false`, the server has no helper. A route that needs it gives `runner_unavailable` (5.4).

A plan has the status `complete`, `partial` or `failed`. A failed plan has one reason:

| Reason | Cause |
|---|---|
| `spawn_failed` | The interpreter cannot start. Also a failure before the start: the server cannot write the plan folder. |
| `sandbox_failed` | A step of the sandbox of the phase `plan` fails (4.20). |
| `timeout` | The helper reaches `runner.plan.timeout` (10.23). |
| `memory` | The helper reaches `runner.plan.max_memory`. Python raises `MemoryError`, and the helper ends with the exit code 3. |
| `limit` | The outline or the plan is above a limit of 10.23. The exit codes 4, 5 and 6 give `runner.plan.max_bytes`, `runner.plan.max_files` and `runner.plan.max_steps`. |
| `helper_error` | The helper ends with an exit code other than 0 and 3 to 7, or a signal ends it. |
| `invalid_output` | The strict reader of 2.10 or the forms of 10.8 refuse the output. |
| `unsupported_ansible` | The version of ansible-core is not in the list of the helper (10.5). The helper ends with the exit code 7. |

A plan fails as a whole. A failed plan has no step, no targeted host and no value. For the reason `limit`, the routes of 5.10 to 5.13 give `422 limit_exceeded`, with the key of the limit as `limit`. For another reason, they give `422 plan_failed`, with the reason as `reason` (5.4). The page shows the reason (12.14).

The event `plan.failed` holds the reason, and the run id for the plan of a run (6.30). For the reason `limit`, the event also holds the key of the limit. The file `helper.log` stays in the plan folder only. The server never sends a line of it to the page, because such a line can hold a line of the code.

A failed plan at the start of a run does not stop the run (4.8, 4.20). The run keeps the failed plan (2.26). Its stored form is `{"format": 1, "reason": "<reason>", "status": "failed"}`, with the member `limit` for the reason `limit`.

### 10.21 Storage

2.26 gives the storage of the plans. The table `outlines` is a cache by the hash of the input. The table `run_plans` keeps the plan of each run, so that the Details tab can show the steps of a past run. A plan of a run never changes after the runner stores it. The prune of the runs removes the plan of each run that it removes (2.22).

### 10.22 Events

The events of a run hold the member `step` of 10.9 (4.27). The route of the events (5.20) gives them as stored. The page builds the status of each step on each host from the events of the host results that have a `step`. A step that runs two times, for example in a loop of an include, keeps each result.

### 10.23 Limits

The keys of the block `runner.plan` (6.12) bound the helper: `runner.plan.timeout`, `runner.plan.max_memory`, `runner.plan.max_bytes`, `runner.plan.max_files`, `runner.plan.max_steps` and `runner.plan.max_uses_per_step`. They are keys of each instance (6.12).

A limit never cuts a list. A step above `max_uses_per_step` has the reason `too_many_uses` (10.7). The limits `max_bytes`, `max_files` and `max_steps` give the plan the status `failed` with the reason `limit`. `timeout` and `max_memory` give the reasons `timeout` and `memory`.

The depth of a path in a value of the code is 8. It is a bound of the format, not a key. The helper runs inside the time of its run. So `runner.run_timeout` also bounds the time of a run with its plan (4.30). A stop of the run stops the helper.

### 10.24 Security

The helper reads files that an author writes, and that an author can make refused. These controls apply:

| Threat | Control | Limit |
|---|---|---|
| The code of a playbook runs code on the runner node at the plan | The helper never renders a template for a step and never runs a task. A guard stops each template that the loader of ansible-core evaluates (10.5). It runs in the sandbox of the phase `plan`. It gets no secret, no vault password and no host connection. | Ansible can load a plugin of a collection of `runner.collections_paths` when it loads the code. Such a plugin runs as the user of Pupitre in the sandbox. With `runner.sandbox = "none"`, only the audit hook and the limits apply. |
| A refused file reaches the helper | The copy of the plan folder holds no refused file (10.4). | A file that the rules do not find is not refused (7.15). |
| The helper uses the network or starts a program | The sandbox gives no TCP right. The audit hook refuses a socket, a name resolution, a process start, `ctypes` and a write outside the plan folder (10.5). | Landlock does not control UDP. The audit hook is a defence in depth: native code can go around it. |
| The helper uses all the memory, the disk or the time of the instance | `RLIMIT_AS`, `RLIMIT_FSIZE`, the timeout and the kill of the process group (10.23) | The helper shares the processor with the runs. |
| The output of the helper is forged | The server reads the output with the strict reader of 2.10, closed forms and the limits. It keeps no path outside the copy (10.4). | The output only shows information. A failed plan never stops a run (10.20). |
| A person reads a secret through a plan | A vault value shows as `hidden`. The helper never decrypts a vault value (10.5). | A role that prints a secret prints it in the output of the run, which the scrubber covers (4.26). |
| An event links to the wrong step | The key comes from the task object of Ansible (10.9). | A role can write to the file of the events. A link is display only. |

### 10.25 Tests

| Area | What the tests prove |
|---|---|
| Helper | The helper on the fixture folders of `crates/pupitre-runner/tests/plan/`. Each field of 10.6, each reason of 10.7, two runs that give the same bytes, and the limits of 10.23. In the sandbox of the phase `plan`, a read outside the plan folder and a TCP connection fail. |
| Layers | The order of the layers of 10.13 with a fixture for each layer, the group depth and `ansible_group_priority`, the marks `overrides`, `play_wins` and `-e`, and the problems of 10.19. |
| Targeted hosts | Each pattern form of 10.10, a value in place of `{{ name }}`, an absent value, and a template that gives `hosts_pattern`. The targeted hosts equal the hosts that ansible-core 2.19, 2.20 and 2.21 give for the same inventory and values. |
| Rollout | The batches of 10.15 equal the batches of ansible-core 2.19, 2.20 and 2.21 for each form of `serial` and `order`. |
| Step key | The function of 10.9 has the same bytes in the helper and in the plugin. |
| Write targets | Each row of 10.14 with a fixture file, and the result of the edit. |
| Server | The routes that use the plan (5.10 to 5.13), the cache by the hash of the input, a refused file that is not in the plan folder, a failed plan with each reason of 10.20, and a selected host that is not a targeted host. |
| Acceptance | A real ansible-core in Docker, in the sandbox. A fixture folder with each layer of 10.13. A run of the same code that prints each use: the winner of the plan is the value that Ansible prints. The events link to the steps of the plan, also in a loop of an include. |

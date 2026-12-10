# Pupitre specification, part 9: the safe subset of Ansible

This part uses ASD-STE100 Simplified Technical English. Part 1 gives the rules of the document.

## 9. The safe subset of Ansible

### 9.1 Purpose

The analysis finds the files of the Ansible folder (2.2) that are outside a closed, safe subset of Ansible. It gives a list of problems (9.12). A refused file blocks Check and Apply for each pair that uses the file or its inventory files (4.4, 10.11). A refused file does not block the other pairs.

The analysis is incomplete by design. A Jinja expression has many forms, and the rules A6 and A7 know only some of them. A filter can decode a text into another text. An installed module can run code on the runner node. So the analysis finds mistakes and slows an attacker. It does not stop an author who wants to run code.

The real barriers are the sandbox (4.20), the broker (4.22) and the signer (4.23). Section 7.15 lists the layers of the defence. Section 7.13 lists what Pupitre does not protect.

### 9.2 What the analysis reads

The analysis reads these files of the Ansible folder:

- each playbook, and each file that a playbook can read: roles, task files, vars files and templates;
- the inventory files, the `group_vars` files and the `host_vars` files;
- `ansible.cfg`.

The analysis needs only the files of the folder. It reads a file with the YAML reader (2.5). It reads the INI files of the inventory and `ansible.cfg` as text. A vault file and a `!vault` value are opaque (9.9). The analysis reads a file one time for each change of the file.

### 9.3 The rules

Each rule has an id and a short name. The ids are stable names. The ids `A4`, `A11`, `A12` and `A13` are not used. The Rules page shows this table (12.18).

| Rule | What it refuses | Why | Change |
|---|---|---|---|
| `A1` Allowed modules | The module of a task is not in `playbooks.modules` (6.13). | Pupitre cannot know what an unknown module changes, so it cannot show a plan or a difference. | Use a module of the list. Ask the operator to add a module that you need. |
| `A2` No local_action | A task uses `local_action` or `action`. A task has an `args` that is not a mapping. The text form `k=v` of the arguments of a module holds a backslash, a key two times, `{%`, `%}`, `{#` or `#}`. A quote between `{{` and `}}` in such a text also gives A2. So does a white space other than the space and the line end. | `local_action` runs a module on the runner node. The form `action` hides the module name or its arguments. For a `k=v` text, ansible-core decodes the escapes, so `\x3d` is a `=` for it. ansible-core also keeps the last value of a key, and it cuts the words with its own rules. | Write the module as the key of the task, and its arguments as a mapping. |
| `A3` No delegate_to or connection | `delegate_to`, `delegate_facts` or `connection` on a task, a block or a role. A play `connection` other than `local` or `ssh`. | A task that leaves the hosts of the play is outside the run. | Remove the keyword. Put the work in its own play. |
| `A5` No local hosts | `hosts` of a play names `localhost`, `127.0.0.1` or `::1`. A `hosts` text with `{#`. | The implicit local host is not an inventory host. A run cannot lock it or limit it. | Name a host or a group of the inventory. Add `connection: local` to the play. |
| `A6` Allowed lookups | An expression calls `lookup`, `query` or `q` with a name that is not in `playbooks.lookups` (6.13). | A lookup runs code on the runner node. | Use a lookup of the list, or remove it. |
| `A7` Safe expressions | An expression with `__`, the filter `attr`, or one of the names `self`, `cycler`, `joiner`, `namespace` and `lipsum`. A template statement `include`, `import`, `from` or `extends`. A text that the reader cannot cut into tokens. | These forms reach objects or files that the analysis cannot follow. | Write the expression with plain names, attributes and filters. |
| `A8` Literal file sources | A file that a task reads on the runner node is not a literal relative path to a file of the folder. | Pupitre cannot read the file in advance, so it cannot copy it or show the plan. | Write the path as plain text, such as `templates/app.conf.j2`. Choose between two files with `when:` on two tasks. |
| `A9` Literal role names | A role name in `roles`, `include_role`, `import_role` or `meta/main.yml` is not a literal text. A role name with no `.` that names no folder of `roles` with a file that is not refused (2.2). A role name with a `.` when a folder of that name holds a file. The places are next to a playbook, in the role that names it, and the root of the folder. A `tasks_from`, `vars_from`, `defaults_from` or `handlers_from` that is not a literal file name. | Pupitre cannot find the files of the role in advance. When the roles folder has no such role, ansible-core looks in other folders. | Write the role name and the file name as plain text. Put the role in the roles folder. |
| `A10` Refused play keywords | `import_playbook`, `collections` or `module_defaults`, at each level, also in `meta/main.yml`. `validate_argspec` on a play. | These keywords load or change code that the analysis cannot follow. | Remove the keyword. Use `import_tasks` or a role. |
| `A14` Protected variables | A task sets a name that starts with `ansible_` at run time. A task uses `add_host`. A file sets a variable of 9.5 or a name that starts with `pupitre_` (9.10). | These variables change the connection of the run or the variables of Pupitre. | Set an `ansible_` variable in the inventory. Remove a variable of 9.5 or a `pupitre_` name. |
| `A15` No Jinja header | `#jinja2:` in a template or a string. A task `template` that changes a delimiter. | A header or a delimiter changes how Ansible reads a template. | Remove the header or the argument. |
| `A16` No remote_user below the play | `remote_user` on a task, a block or a role entry. | A run has one SSH user for each host (4.13). | Set `remote_user` on the play, or set `ansible_user` on the host. |
| `A17` Permitted ansible.cfg options | `ansible.cfg` sets an option that is neither forced nor permitted (4.12). `ansible.cfg` sets `forks` above `runner.forks` (6.12). | Another option can load code, run a program, read a file or change how Ansible reads the folder. Pupitre does not change a value to make it fit. | Remove the row. Use the keyword or the variable that 4.12 names. Set `forks` at or below the limit. |
| `F1` No links or devices | A symbolic link, a device or a hard link. | A link can point outside the folder. | Replace the link by a copy of the file. |
| `F2` Files stay in the folder | A path that leaves the folder with `..`, an absolute path or a link. | Pupitre cannot read the file in advance. | Put the file in the folder. |
| `F3` File size | A file above `limits.max_file_bytes` (6.14). | A large file is not text that a person edits. | Split the file. |
| `F4` File names | A name that 2.1 does not permit. | A closed name rule keeps paths and displays safe. | Rename the file. |
| `F5` Readable text | A file that fails the text rules (2.4) or the YAML reader (2.5). A vault file of code (9.9). A file that starts with `$ANSIBLE_VAULT` and holds a byte above 0x7F (2.6). | Pupitre cannot read the file as Ansible reads it. | Fix the text, or fix the YAML. Keep a vault file only for values and data. |
| `F6` No code folders | A folder or a file of 9.11. | A code folder loads code on the runner node. A variables folder next to a playbook loads values that 10.13 does not show. | Remove the folder or the file. Use a role and the permitted modules. |

Each rule applies to each place of the code. These are a play, a block with its parts `rescue` and `always`, a task and a handler. They are also the files of a role, and each file that `include_tasks` or `import_tasks` names, in each folder.

The details of the rules:

- **A1 short names.** A1 resolves a short module name as ansible-core does, through `ansible.legacy` and the keyword `collections`. A short name of a module of `ansible.builtin` gets its full name. Another short name is a problem: write the full name.
- **A2 args.** A task with `args` that is null is valid. An `args` that is not a mapping and not null gives `A2`.
- **A3 apply.** A3 also covers `apply` of `include_tasks` and `include_role`. A play-level `connection: local` is permitted (9.7).
- **A5 templates.** A `hosts:` with a template is permitted. The server resolves it (10.10).
- **A6 forms.** A6 treats `with_<name>` as a call of the lookup `<name>`. The name `lookup`, `query` or `q` with no call is a problem too, because `(q)('pipe', ...)` calls the lookup. So a variable cannot have the name `q`. Two strings next to each other are one string for Jinja, so they are not a literal name. A6 decodes the escapes of a literal before it compares the name with `playbooks.lookups`. ansible-core does not decode them, so A6 is equal or stricter.
- **A7 fail closed.** Brackets deeper than 32 give a problem A7. A text that the reader cannot cut into tokens, for example a tag with no end, gives a problem A7. So the analysis fails closed. Each expression reader stops at the depth 32.
- **A7 arguments.** The analysis reads the arguments of a module in the form `k=v` as ansible-core reads them. For example, `that` of `assert` and `var` of `debug` are bare expressions.
- **A8 files.** The files of A8 are `src` of `copy`, `template` and `unarchive`, and the files of `include_tasks`, `import_tasks`, `include_vars` and `vars_files`. A task `copy` or `unarchive` with `remote_src: true` reads a file of the host, so A8 does not apply to its `src`. The action `template` has no such argument, so A8 applies to its `src` in each case. An `include_tasks` with no file gives A8. The arguments `extensions` and `ignore_unknown_extensions` of `include_vars` give A8.
- **A8 and controller plays.** In a controller play (9.7), `dest` can be `{{ pupitre_render_dir }}` or a path below it. This is the only template form that A8 permits. In the form `k=v`, this form gives A8.
- **A8 literal paths.** A literal path has no template marker, no `/` or `~` at the start, no `..`, no `$` and no `\`. It names a file in a search folder of ansible-core. These folders are `files/`, `templates/` and the folder of the task file. For a role, they are also `tasks/` and `vars/`.
- **A8 search paths.** The search path of a task starts with the folder of its file, as in ansible-core. The name of `template`, `copy`, `unarchive` and `include_vars` has each place of this search path in ansible-core 2.19, 2.20 and 2.21. Two files of the folder in these places give A8. A file of the same name in another role, at `roles/<role>/<name>` or `roles/<role>/<kind>/<name>`, also gives A8. In ansible-core, the search path also holds the folders of the roles of the dependency chain. For a task file in a sub-folder of `tasks` of a role, the search path also holds `roles/<role>/tasks/<name>`.
- **A8 and a name that starts with its folder.** ansible-core 2.19 and 2.20 also try `<folder>/<name>` when the name starts with `<folder>/`. For example, `src: templates/t.j2` in `files/a.yml` reads `files/templates/templates/t.j2` first. ansible-core 2.21 does not try these places. So a name that two versions read from two files gives A8.
- **A8 and a nested include.** A nested `include_tasks` or `import_tasks` gives A8 when another file of the folder ends with `/<name>`. So the analysis, the helper and ansible-core read the same file. An `include_tasks` or an `import_tasks` with both `file` and `_raw_params` gives A8.
- **A8 and other modules.** A8 knows only the modules above. Another module of `playbooks.modules`, for example `script`, or a lookup such as `file`, can read a file of the runner node. The sandbox of 4.20 limits these reads.
- **A8 and named files.** The analysis reads each file that `include_tasks`, `import_tasks`, `include_vars` or `vars_files` names as code, one time, with no loop. Such a file that the YAML reader refuses gives A8, because it is not readable code.
- **A14 names.** A14 also covers a name with a template marker in `set_fact`, `add_host`, `register`, `loop_var`, `name` of `include_vars` and `vars` of a task. In the form `k=v` of `set_fact` and `add_host`, each text before `=` is a name, as ansible-core reads it.
- **A15 headers.** ansible-core reads the header `#jinja2:` on the first line of a template file only. It also reads it at the start of each string that it evaluates as a template. The analysis refuses the text `#jinja2:` at each place of a template file and of each string, so it is stricter than ansible-core. The arguments that change a delimiter are `variable_start_string`, `variable_end_string`, `block_start_string`, `block_end_string`, `comment_start_string` and `comment_end_string`, also in the form `k=v`.
- **A17 and the other forced options.** The other forced options of 4.12 are not a refusal when the file sets them. Pupitre sets its value over the file, and the page shows the lock.

### 9.4 Forbidden keywords

The Rules page shows these keywords. A task that uses one of them has a problem of the rule in the second column.

| Keyword | Rule | Why |
|---|---|---|
| `delegate_to` | `A3` | The task runs on another host. The play does not cover it. |
| `local_action` | `A2` | The task runs a module on the runner node. It is the same as `delegate_to: localhost`. |
| `connection` | `A3` | The task changes how Pupitre reaches the host. A play can set `connection: local` on the play header. |
| `add_host` | `A14` | The task changes the inventory during the run. Pupitre resolves the hosts before the run. |
| `ansible_connection` | `A14` | A task that sets this variable changes the connection. Set it in the inventory. |
| `remote_user` | `A16` | A run has one SSH user for each host. Set the user on the play or on the host. |
| `validate_argspec` | `A10` | The play reads a file next to the playbook that the analysis does not read. |

### 9.5 Refused connection variables

A file of the folder that sets one of these variables is refused (rule `A14`). This applies at each place, but a vault file is the exception (9.9). The places are inventory files and vars files. They are also `vars` of a play, a block, a task or a role entry, role defaults and vars, `set_fact` and `add_host`. Each variable changes the SSH path of the broker or of the sandbox (4.12, 4.22). A host variable wins over `ansible.cfg` in Ansible, so Pupitre cannot force its own value over it.

| Variable | Why |
|---|---|
| `ansible_ssh_common_args` | It changes the SSH arguments of the broker. |
| `ansible_ssh_args` | It changes the SSH arguments of the broker. |
| `ansible_ssh_extra_args` | It adds SSH arguments that the broker does not control. |
| `ansible_scp_extra_args` | It adds SCP arguments. |
| `ansible_sftp_extra_args` | It adds SFTP arguments. |
| `ansible_ssh_executable` | It names another program for the SSH connection. |
| `ansible_private_key_file` | A run uses the key of the page only (4.22). |
| `ansible_ssh_private_key_file` | A run uses the key of the page only (4.22). |
| `ansible_host_key_checking` | The pinned host keys are the only trust anchor (4.22). |
| `ansible_ssh_host_key_checking` | The pinned host keys are the only trust anchor (4.22). |
| `ansible_control_path` | It changes the control socket of the SSH connection. |
| `ansible_control_path_dir` | It changes the folder of the control socket. |
| `ansible_password` | A run has no password login. |
| `ansible_ssh_pass` | A run has no password login. |
| `ansible_ssh_password` | A run has no password login. |
| `ansible_scp_executable` | It names another program for the file transfer. |
| `ansible_sftp_executable` | It names another program for the file transfer. |
| `ansible_private_key` | A run uses the key of the page only (4.22). |
| `ansible_ssh_private_key` | A run uses the key of the page only (4.22). |
| `ansible_private_key_passphrase` | A run uses the key of the page only (4.22). |
| `ansible_ssh_private_key_passphrase` | A run uses the key of the page only (4.22). |
| `ansible_ssh_pkcs11_provider` | It names a library that the SSH program loads. |
| `ansible_ssh_user` | An alias that wins over `ansible_user`. It would change the lock keys and the user check (4.5, 4.13). |
| `ansible_ssh_host` | An alias that wins over `ansible_host`. It would change the lock keys and the user check (4.5, 4.13). |
| `ansible_ssh_port` | An alias that wins over `ansible_port`. It would change the lock keys and the user check (4.5, 4.13). |
| `ansible_connection` with a value other than `ssh` or `local` | Another connection plugin does not pass through the broker. |
| `ansible_facts_modules` | It names the modules that `gather_facts` runs. |

The variables `ansible_user`, `ansible_host` and `ansible_port` are permitted. The port MUST be in `runner.ssh_ports` (6.12).

### 9.6 Allowed modules and lookups

The configuration gives the permitted modules and the permitted lookups: the keys `playbooks.modules` and `playbooks.lookups` (6.13). The folder never gives them. The rules `A1` and `A6` use these lists.

The Rules page shows the two lists. It says that they come from the configuration of Pupitre (12.18). The callback plugin checks the modules again at run time (4.25).

### 9.7 Controller plays

A controller play is a play with `connection: local` on the play. Its tasks run on the runner node, in the sandbox (4.20). They open no TCP connection. The sandbox limits their writes, and the analysis checks `dest` against `pupitre_render_dir` (9.10, rule `A8`). The analysis does not know each path argument of each module.

A host gets no lock key only when its connection is `local` in each play that targets it (4.5, 10.16). The `hosts:` of a controller play names inventory hosts, as for each other play (rule `A5`). The run passes these hosts in `--limit`, as for each other play.

### 9.8 `vars_prompt`

The rule `A10` permits `vars_prompt`. Its fields show in the Run tab (10.12). The run request gives each value, so Ansible never prompts. The runner passes the values in the variables file (4.14).

A `vars_prompt` entry with `private: true` is a typed value like the other values. It is not a secret store. A secret belongs in a vault file (9.9).

A `vars_prompt` entry with `encrypt` or `confirm` is read-only in the Run tab (10.12).

### 9.9 Vault values

A `!vault` value is permitted. A vault file of values is permitted. They are opaque (2.6). The analysis does not read inside them. A variable whose value is a vault value is `hidden` in the page. A vault file that ansible-core reads as code gives `F5`: a task file, a handler file, `meta/main.yml` and `meta/argument_specs.yml` of a role, and a template.

A run of a pair with a used vault file needs the vault password (10.18). The run request gives it in the sealed inputs (4.9). A vault vars file can set a variable of 9.5 and can hold a template. The analysis cannot read it (7.13 item 42).

### 9.10 Reserved names

A name that starts with `pupitre_` is reserved. A file of the folder that sets such a name is refused (rule `A14`). The runner sets these three variables in a private file (4.14).

| Name | Type | Meaning | Where a play reads it |
|---|---|---|---|
| `pupitre_check` | boolean | True in a Check, false in an Apply. | In a condition, for example `when: not pupitre_check`. |
| `pupitre_run_id` | text | The id of the run. | In a template or a value, for example `{{ pupitre_run_id }}`. |
| `pupitre_render_dir` | path | The folder of the run where a controller play can write. | In `dest` of a task of a controller play (9.7). |

### 9.11 Refused folders and files

These folders and files of the volume are refused:

- the folders `library`, `module_utils` and `doc_fragments`, at any depth, also in a role;
- each folder with a name that ends in `_plugins`;
- the folder `collections`, at any depth, also in a role;
- a folder `group_vars` or `host_vars` in the playbooks folder (2.2);
- a folder `roles` at any depth in the playbooks folder;
- a file below the folder `tasks`, `handlers`, `vars`, `defaults` or `meta` of a role, with no extension `.yml`, `.yaml` or `.json`;
- a file with a name that ends in `.py`, at any depth below the playbooks folder;
- an executable inventory file.

A code folder loads code on the runner node. A folder `group_vars` or `host_vars` in the playbooks folder loads values that 10.13 does not show. The rule `F6` covers these folders and files. `requirements.yml` is read and never installed. A file in a refused folder is a refused file (2.7).

ansible-core adds the plugin folders of a playbook folder and of each role folder to its search paths. It does this whatever the forced plugin paths of 4.12 say. Each plugin loader of ansible-core has one such folder. So the rule `F6` on the folder names is the barrier. A test binds the list of names to the loaders of ansible-core 2.19, 2.20 and 2.21. The test fails when a loader has a folder that the list does not hold.

ansible-core sets the current folder of a local task to the folder of the playbook. So Python imports a file `*.py` of that folder when a Python program starts with no file name. The rule `F6` refuses each such file at any depth. A role keeps its `.py` data files, because the folder of a role is not a current folder. A `.pyc` file or a `.so` file fails the text rules (2.4).

ansible-core reads a role in a folder `roles` next to the playbook before the roles folder (2.2). It also reads a role file that has no extension, for example `tasks/main`. The analysis does not read these files, so `F6` refuses them.

### 9.12 A problem

One result of the analysis is a problem. A problem has these members:

| Member | Meaning |
|---|---|
| `file` | The path of the file, as 2.1 defines it. |
| `line` | The line of the text, from 1. |
| `rule` | The id of the rule: `A1` to `A17`, or `F1` to `F6`. |
| `title` | A short statement of the problem, in plain text. |
| `change` | What the author does to fix it, in plain text. |

The page shows the title and the change. The Rules page shows the rule id (12.18). A problem of a file rule has the same shape. A problem of the plan has the same shape, with a code of 10.19 as `rule`.

### 9.13 When the analysis runs

The analysis runs in these cases:

- at each rescan of a changed file (2.17);
- at each write and each create. The answer gives the problems (2.12, 2.13, 2.14);
- at the creation of a run, for the files of the run (4.4);
- on the runner node at the start of a run, on the run copy (4.8).

The configuration of the instance that runs the analysis decides the lists of modules and lookups at the start.

### 9.14 The data of the Rules page

The route `GET /api/rules` (5.18) gives the data of the Rules page. It gives:

- each rule of 9.3 with its id, short name, why, change and the files that fail it at the time of the request;
- the permitted modules and the permitted lookups, with the note that they come from the configuration;
- the forbidden keywords of 9.4;
- the refused variables of 9.5;
- the reserved names of 9.10;
- the expected layout of the Ansible folder (2.2).

The page has no other source for these lists.

### 9.15 Limits of the analysis

The analysis is bounded. These bounds apply:

- A YAML file has at most `limits.max_yaml_depth` levels (2.5). A deeper file gives `F5`.
- A file has at most `limits.max_file_bytes` bytes. A larger file gives `F3`.
- An expression reader stops at the depth 32. A deeper bracket gives `A7`.
- The chain of the roles of a pair has at most `limits.max_role_depth` levels. A deeper chain gives `A9`.
- The volume has at most `limits.max_volume_files` files. A volume above this count has no model (2.30).

The analysis never cuts a list and never reads a part of a file. A file that breaks another bound is a refused file.

### 9.16 Tests

These tests prove the analysis:

- A test for each rule of 9.3 and each mutation of its forms. This includes `A16`, `A17` and each variable of 9.5.
- A test for each folder of 9.11 and each file rule.
- A parity test that compares the reader and the rules with ansible-core 2.19, 2.20 and 2.21. A text that the two parsers read as two trees MUST give a problem.
- A test that a refused file blocks only the pairs that use it (4.4).
- A test that the rules read only the configuration for the modules and the lookups.

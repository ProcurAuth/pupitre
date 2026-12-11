# Pupitre specification, part 12: the page

This part uses ASD-STE100 Simplified Technical English. Part 1 gives the rules of the document.

## 12. The page

### 12.1 One page

The page is the one web page of Pupitre. The server gives its shell at `/` (5.28). The page has no other path.

- The page keeps its state in the query string (12.19). A link gives the same view.
- The page calls only the routes of 5.7. It never calls another route.
- Each URL of the page is relative to the document, and the `<base href>` of the shell gives the base (5.28). The page works at the root, and under a path prefix that the proxy removes (5.2).
- Every Ansible value comes from the server (10.1). The page never parses an Ansible file and never resolves a variable.
- The page never decides if a run is permitted (1.7). The server decides.
- The page is plain HTML, CSS and JavaScript in the binary. It has no framework, no build step and no request to another origin.
- The shell holds no data. The page shows nothing until the answer of `GET /api/session` (5.8) comes.
- Without this answer, the page shows the error line of 12.20 and sends no write.

The page computes only these items:

- The age of a run, from the server time (12.12).
- The filters, the compare table and the timeline of the History tab (12.12).
- The flag `Differs between hosts` and the counts of the Hosts tab (12.13).
- The colours, the find marks and the wrap of the terminal (12.11).
- The colours of the text editors (12.25) and the line anchors of a file.
- The preview of the command, with the grammar of 4.16 (12.8).
- The checks of typed values that 12.24 names.
- The folder rows of the selector (12.3).

### 12.2 The header

The header has the full width of the window. It has a left part and a right part.

- **Left part.** The brand, then the selector (12.3). The brand is the logo, the name `Pupitre` and the version and build that `GET /api/session` gives (5.8).
- **State dot.** A dot stands at the start of the selector. It shows the state of the pair.
- **Right part.** The menu `New` (12.15), the theme button (12.26) and the kebab menu (12.16).

The state dot has these forms:

| Dot | When |
|---|---|
| Blue, pulses | The pair has the state `starting` or `running` (5.10). |
| Red | The pair has the state `failed` or `lost`. |
| Green | The pair has the state `passed`. |
| Grey | The pair has the state `idle` or `canceled`. |

The header has no user chip and no name. Pupitre shows no user name. On the Rules page and on the Volume view, the header stays. The selector then shows the page name and is disabled.

### 12.3 The selector

The selector is one button. Its text is `<inventory> / <playbook file>`. A press opens one menu under the button. The menu is a tree.

- The first row is the volume. It has the tag `writable`, or the tag `read-only` when `GET /api/session` gives `read_only = true` (5.8). Its children are the inventories.
- An inventory has the playbooks at its root, then the folders of the playbooks folder.
- A folder with two playbooks or more is a row with a chevron. A press opens or closes it.
- A folder with one playbook is not a row. The playbook shows as one row `folder/file.yml`, with no chevron. This holds at each depth.
- Each inventory lists every playbook of the volume. The menu hides no playbook, and the page has no control to hide one.
- A playbook row has the file name as its text and the full path as its title. The row of the selected pair has a check mark and `aria-current`.
- The menu has no search field, no status mark and no count.
- A press on a playbook row closes the menu and selects the pair.

The page gets the tree from `GET /api/tree` (5.9). The tree holds only the items that the display filter permits (3.15). The page shows the volume, the inventories and the playbooks that the tree gives.

**The read-only store.** When `GET /api/session` gives `read_only = true` (5.8), the page never writes a file. It shows no button `New` (12.15), no switch `Edit` in the Details tab (12.14) and none in the block `Ansible options` (12.7).

- A cell of the Hosts tab is read-only (12.13).
- A field of the Run tab keeps its page value for the run, and it sends no write (12.6).
- The runs, the keys and the options of a run work as before.
- The server gives `403 read_only_store` to a write that comes in spite of this (12.20).

A change of the pair resets the state of the page:

- The selection of hosts is the default selection (12.4).
- The terminal shows the live run of the pair, or the command.
- The sub-tab of the Hosts tab is `All`.
- The page reads the pair view again (5.10).

With no `inv` and no `pb` in the address, the page selects the first inventory and the first playbook in tree order.

Keyboard rules for the menu:

- The first row takes the focus when the menu opens.
- ArrowDown and ArrowUp move the focus. Enter and Space do the action of the row.
- Escape closes the menu and gives the focus back to the button. Tab also closes the menu.
- The menu has its own scroll. Its height fits the window.

### 12.4 The host chip and the host menu

The host chip is a button with the text `n / N hosts`. `N` is the count of targeted hosts of the pair, never the count of hosts of the inventory. `n` is the count of selected hosts.

The chip stands at the right end of the tab row, before `Check` and `Apply`. It is the same button on each tab. On a phone (12.22), it is the left button of the bottom bar. Its text is then `n / N`.

The hover title of the chip is `Hosts matched by the hosts of the plays of this playbook`.

The chip menu is a popover under the chip, or above it in the bottom bar (12.22). It works on each tab.

- The menu lists only the targeted hosts. Each row has a check box, the full host name and the state dots.
- A row has the dot `running` when a live run holds the host (4.5). It has the dot `failed` when the newest run that touched the host failed on it.
- The menu has no search field and no filter.
- With one group, the menu has no group row.
- With two groups or more, each group has a row: a chevron, a tri-state check box, the name and `n / m`. A press on the check box selects or clears the hosts of the group.
- A group is open at first when it holds a selected host.
- The groups are the groups of the inventory. The menu has no other folder.
- A host in two groups shows once, under the first group in inventory order.
- The menu has its own scroll. Its height fits the window.

The data of the menu come from the pair view (5.10). A tick or a clear updates these items at once: the chip, the command (12.8), `Check` and `Apply`, and the Rollout row (12.6). It also updates the Hosts tab (12.13) and the History list (12.12). The focus stays on the row that changed. Escape closes the menu and gives the focus back to the chip.

The default selection is the first three targeted hosts in inventory order. The page uses it when the pair changes and the address has no `hosts` and no `sel`.

Special states of the chip:

| State | Chip | Check and Apply |
|---|---|---|
| No targeted host | Text `0 hosts`. Disabled. | Off. Title `No host matches the hosts of this playbook`. |
| No selected host | Text `0 / N hosts`. Amber dot. | Off. Title `Select at least one host`. |
| A `hosts:` pattern that the page cannot read (10.10) | Amber dot. Title `A play has a hosts pattern that Pupitre cannot read`. | As usual. |
| A live run | Disabled and grey. Title `The hosts cannot change while a run is live`. | `Stop` stands in their place (12.5). |

When a play has a `hosts:` pattern that holds a Run variable, the targeted hosts depend on the value of that variable. The page sends the typed values of those variables in the request of 5.10 after each change. The menu and the chip follow the answer. The page keeps one request in flight and sends the newest state when the answer comes.

### 12.5 The tabs

The tab row has four tabs: `Run`, `Details`, `History` and `Hosts`. The runner can be off (below). It uses `role="tablist"`. Each tab has `role="tab"` and `aria-selected`.

- `History` has a badge. It is the count of runs that the History list shows for the selection (12.12).
- `Hosts` has a badge. It is the count of targeted hosts.
- The active tab has a bar at its left edge.
- The host chip, `Check` and `Apply` stand at the right end of the row. They stay on each tab.

`Check` and `Apply` follow these rules:

- With no live run, both buttons show. With a live run, they leave and one button `Stop` takes the place of `Apply`.
- A press on `Stop` stops the run at once, with no question (4.29, 5.23). `Stop` is the same on each page that shows the live run.
- When a run ends or stops, `Check` and `Apply` show again and the chip is enabled.
- A press on `Check` or `Apply` with a Run variable that is required and empty gives the focus to the first such field. No popup opens.
- Otherwise a press opens the popup of 12.9, or starts the run (12.9).
- While `Check` has the pointer or the focus, the command shows the Check form (12.8).

On a phone, the bottom bar holds the same controls: the chip, `Check` and `Apply`, or the chip and `Stop`. The bar is fixed at the bottom of the window.

**The runner is off.** When `GET /api/session` gives `runner.enabled = false` (5.8), the page shows no tab `Run` and no tab `History`. It shows no `Check`, no `Apply` and no `Stop`. The default tab is `details`. The kebab menu has no item `Manage saved keys`. A `tab` that names a hidden tab gives the Not found view (12.19). So does a parameter that belongs to a hidden tab.

**Apply is off.** When `GET /api/session` gives `runner.allow_apply = false` (5.8), `Apply` is off. `Check` is off too for a pair whose view gives `holds_hosts = true` (5.10). The tooltip of such a button is `The server does not permit this run.`

### 12.6 The Run tab

The Run tab has two columns above two full-width rows.

- The left column has the card of the Run variables, then the SSH note.
- The right column has the run panel. The run panel is the terminal (12.11).
- Under the columns come the Rollout row and the block `Ansible options` (12.7).

**The variables card.** One row for each Run variable (10.12). A row has the name, an info button and the field. The info button shows the description in a tooltip. With no variable, the card shows `No variables`.

- The name is a link. It opens Details on the file and the line of the variable (10.12).
- The field type follows the type of the variable (10.12). Text, number and list use a text field. A list is written as text. A boolean uses a switch. A dict, a float or a nested value is read-only.
- A field with no value shows the placeholder `not set`. A required variable shows `required` and a red edge while it is empty.
- A typed value with a template marker is refused (2.13). The field shows a red edge and the error. The page sends no write.
- A variable that holds a template marker or a vault tag in its file is read-only (10.12). A vault value shows the text `hidden` and a link to the vault file. A template value shows the template text.
- A Run variable that a host layer of a selected host also defines has a small mark. The tooltip of the mark names the host file (10.13).
- A `vars_prompt` field shows in the card, like any Run variable.
- A key press updates the page value and the command preview (12.8). It writes nothing.

**The field write.** A text, number or list field writes when the user leaves it, on the `change` event. Enter leaves the field. A switch writes at once. The write goes to the target of 10.14, with the route of 5.16. With `read_only = true`, the field sets the page value only, and the page shows no toast `written to <file>` (12.3).

- After a good write, a toast shows `written to <file>`. `<file>` is the file that 10.14 names.
- After a refused write, the field keeps the typed text. It shows a red edge and the error of 12.20. The page does not undo the text.

**The files line.** A used file can be refused (2.7). Then the card ends with the line `N files refused`, the link `Details` and the link `Rules`. The link `Details` opens the first refused file. `Check` and `Apply` are off, with the title `A file that this pair uses is refused`.

**The Rollout row.** The row has the label `Rollout` and an info button. The info text is `Settings of each play, read from the playbook. The batches come from the selected hosts.`

- Each play gives a line: its number, its name, its keys among `serial`, `any_errors_fatal`, `max_fail_percentage`, `strategy` and `order`, and a link `file:line` to the play.
- Under the line, the row shows the batches of the selected hosts (10.15). With no `serial` key, it shows `All N hosts, M at a time` and a link `forks N · ansible.cfg:L`.
- With no selected host, a play shows `No host selected`.

**The SSH note.** Under the last row, a note says: `An SSH key is needed for the hosts that connect over SSH. You choose it when you click Check or Apply. It never leaves this page in clear.` It has a key icon, `role="note"` and no border. It shows when at least one selected host uses SSH (10.16). It is hidden when all selected hosts use `local`, and when no host is selected.

**The ended run.** A run that ends in this page stays in the run panel.

- The panel keeps its output until the user reloads the page, starts another run, or changes the pair.
- Then the panel shows the idle command again.
- The run is also in the History list at once (12.12).
- The Run tab shows no past run. Past runs live in History.

### 12.7 The Ansible options block

The block `Ansible options` is one section of the Run tab. It is closed at first. Its address parameter is `opts` (12.19). It shows the options in effect for the inventory (10.17). The page gets them from `GET /api/options` (5.13).

**The header.** A chevron, the title, a count, the field `Filter options`, the menu `All sections`, the switch `Unset`, the switch `Edit` and the link `Open ansible.cfg`.

- The count is the count of options that show with `Unset` off.
- With `Unset` off, the block shows the options in effect (10.17).
- With `Unset` on, the block shows every option, and the unset options show their default in grey.
- The menu `All sections` has a check box and a count for each section. The user can pick more than one section.

**The cards.** One card for each section of `ansible.cfg`, with the section name and the count. The cards flow in columns. A card of more than 24 rows takes the full width. A row has the key, an info button with the help text, a lock when Pupitre forces the key, the value and the source.

| Source | Look | Meaning |
|---|---|---|
| `ansible.cfg:N` | A link | The value is in the file at line `N`. The link opens Details at the line. |
| `Pupitre` | A grey lock | Pupitre forces the value (4.12). The reason is in the tooltip of the lock: `Fixed by Pupitre. <reason>`. |
| `default` | Grey | The file does not set the option. |

These sources are the values `file`, `pupitre` and `default` of 10.17.

- A value shows as the file writes it. A boolean is blue, a number is green and a text is dark red. A list shows as chips. An empty list is `[]` in grey italic.
- A blue rail marks the options that the file sets.

**The `Edit` switch.** With `read_only = true`, the switch is absent (12.3). With `Edit` on, the value of each row whose option is permitted and not forced becomes a field (10.17). It is a select for a boolean or a list of choices, and a text field for the others.

- A field writes `ansible.cfg` when the user leaves it (5.16, 10.14). A toast shows `written to ansible.cfg`.
- An option that the file does not set gets a line in its section. The server creates a section that is absent (2.13).
- A locked row and the card `host connection` have no field.
- The option `forks` is editable up to `runner.forks` (6.12). The page reads the limit from the session. A larger value shows a red edge and the error. The page sends no write.
- The options block follows the changed value at once. So does the Rollout row.

**The card `host connection`.** This card comes first. It shows also with `Unset` on. It is read-only.

- One row for each selected host, up to the number that 7.10 gives. A row has the host, the SSH user with its source and the text `key of the run`.
- The source of the user is a link `file:line`. It opens Details at the line (10.16).
- With more hosts, a line `+ N more hosts` follows.
- The card is a section of the menu `All sections`. The filter matches its rows only by the host name.

A finished run in History shows the options of its record as a read-only block (12.12).

### 12.8 The command preview

While the run panel is idle, the terminal shows the command of the next press. The page builds it with the display grammar of 4.16. The page does not repeat the grammar.

- The preview follows each `input` event: a key in a field, a switch, a host tick, and a change of the pair. A change of a file in Details or in Hosts does not change it, because the preview reads the form.
- A token that changes flashes for 600 ms. The tokens are the `--limit` value, the playbook path, the inventory path, and the whole `-e` block. The block flashes once, even when only one value changes. With the system setting for reduced motion, nothing flashes.
- The preview shows the Apply form. While `Check` has the pointer or the focus, it shows the Check form. It goes back when the pointer or the focus leaves.
- The first line starts with the marker `$> `. CSS draws it. It is not in the text, not in a selection and not in a copy.
- The command shows no Pupitre variable (9.10), no key, no passphrase and no vault password.
- The inventory path and the playbook path are links. They open the file in Details. The link keeps the pair and the selection. The title is `Open in Details`. The text stays selectable.

**No selected host.** The page shows the zero-host form of 4.16. The line `select at least one host` is amber. `Check` and `Apply` are off.

**Frozen command.** When a run starts, the panel shows the command of that run (4.16). It does not follow the form until the panel is idle again. A past run in History shows the `command` member of its record (4.35).

The terminal toolbar of a run has `Copy`. With a selection, it copies the selection. With no selection, it copies the text that the terminal shows. The command comes first, with its backslashes. The copy holds no colour code. The button `Download .log` writes the same text to a `.log` file.

The page and the server build the display form from the same grammar. A shared file of test vectors checks that both give the same text (12.27).

### 12.9 The Check and Apply popups

A press on `Apply` always opens the popup. A press on `Check` opens the popup only when a selected host uses SSH (10.16) or the pair needs a vault password (10.18). Else the run starts at once.

A Check with no popup shows a refusal of the next table in the error toast (12.20).

The popup is a modal dialog. Its title is `Check` or `Apply`. Its footer has `Cancel` and the confirm button.

**The Apply popup rows:**

- `Playbook`: the playbook file.
- `Inventory`: the inventory name.
- `Hosts (N)`: one chip for each selected host.
- `Parameters`: one line `name = value` for each Run variable that has a value. A boolean always shows. With none, the row shows `none`.

The Check popup has the key block only.

**The key block.** The key block and its texts are in 11.3. The block holds the key choice, the passphrase and, when a place is open, the box `Store the key` and the place (11.6). The page never sends the private key or the passphrase.

**The vault password field.** The popup shows the vault password field of 11.3 when the pair needs a vault password (10.18). The page refuses a password that is shorter than the length of 11.11.

**The confirm button.** It is disabled while a refusal line shows, or while the key block is not ready (11.3). It starts the run with `POST /api/runs` (5.21).

**The refusal lines.** A refusal line is red and has `role="alert"`.

| Source | Line | Effect |
|---|---|---|
| The pair view (5.10) shows that a live run holds a selected host, for an Apply or for a Check when `holds_hosts` is `true` | `A run is already running on <host>.` for each held host. | The confirm button is off. |
| The code `host_busy` (5.4), for an Apply or for a Check that holds hosts | The same line for each host of the member `hosts`. | The popup stays open. |
| The code `runner_busy` | `<limit> runs are running.` | The popup stays open. |
| The code `file_refused` | `A file that this run reads is refused.` with the link `Rules`. | The popup stays open. |
| The code `invalid_run_request` | One line for each entry of `errors`. | The popup stays open. |
| The page refuses the key (11.2) | The message of 11.2, under the key choice. | The confirm button is off until the user chooses a key that 11.2 accepts. |
| The code `invalid_key` | The error under the key block (11.3). | The popup stays open. |

A plain Check holds no host (4.5). The page never shows a busy line for it before the answer. The line `A run is already running on <host>.` applies to every inventory.

The code `seal_key_changed` shows no line. The page reads the seal key again and sends the request one more time (11.11).

When the run starts (5.21), the popup closes. The Run tab shows the live run (12.10). The page starts the relay loop (11.8).

### 12.10 The live run

A live run is a run with the status `starting` or `running` (1.6). The Run tab shows the live run of the pair, also when another page started it.

**The run header.** It stands above the terminal.

- The type: `Check` or `Apply`. The status word of the table below.
- The host chips with their state dots (12.11).
- The time of the run in UTC, the duration, the run id, `Copy link` and `Copy run id`.
- The line `Time limit <limit> · <used> used`. The limit is `runner.run_timeout` (6.12). The page gets it from the session.
- For the page that holds the channel (4.24): the dot and the text `Signing from this page`. After a cap of 11.10, the dot is red and the text is `Signing stopped: a cap is reached`.

| Status | Word |
|---|---|
| `starting` | `Starting` |
| `running` | `Running` |
| `passed` | `Passed` |
| `failed` | `Failed on <hosts>` or `Failed` |
| `canceled` | `Stopped`. With the reason `signer_lost`: `Stopped: page lost`. |
| `lost` | `Lost` |

`<hosts>` are the hosts in the state `failed` or `unreachable`. The word `Failed on <hosts>` is a link. It goes to the first line `fatal` of the terminal and turns `Follow` off.

`Copy link` writes the address of the run (12.19). The toast is `link copied`. `Copy run id` writes the run id. The toast is `run id copied`.

**A lost page.** The page that holds the channel shows a red band in the run header: `This page stopped signing.` It shows the band while it does not poll, for example after a reload and before the user gives the key again (11.12). It also shows the band when the member `relay` of the run (5.19) has the state `detached`. The band shows the time that is left until `stop_at` when the run answer has `stop_at`. The server gives `stop_at` only in the state `detached`, so 40 s or more after the last poll (4.24).

- The band has the button `Reconnect`. After a reload, it asks the key and the passphrase again (11.12).
- `Stop` stays in the tab row.
- When the time ends, the run stops (4.29). The run has the status `canceled` and the reason `signer_lost`.

**Another page.** A page that does not hold the channel shows the text `Signing is done by the page that started the run.` It can watch the run and stop it. It never signs (4.24).

**The end.**

- `Check`, `Apply` and the chip show again.
- The run is in the History list at once.
- The page reads the run record again (5.19).
- A failed run shows `Failed on <hosts>`.

**The polls.** While a run is live, the page reads its events and its output each second (5.20). The page reads the pair view again (5.10) after each end of a run, after each write and after each `409`.

### 12.11 The terminal

The terminal shows the output of `ansible-playbook`. The page polls it (5.20). The page colours each line by its form. The terminal has a dark background in both themes.

**Lines.**

- The first block is the command (12.8). Then come the lines of the output.
- The page colours a line by its kind: `PLAY`, `TASK`, `ok:`, `changed:`, `skipping:`, `fatal:`, `UNREACHABLE!`, `PLAY RECAP`, a JSON part, and an error line.
- The star fill of a `PLAY` or `TASK` banner ends at the right edge. The page computes it again on a resize and when the user toggles `Wrap`.
- A line that holds a control character shows it as a visible symbol (U+2400 to U+241F, and U+2421). A log cannot hide text or move the cursor.
- The page shows the censored text of a `no_log` task as the server gives it. The server makes sure that no secret is in the output (4.26).

**Colours.** Each colour has a contrast of 4.5:1 or more on the background.

| Text | Colour |
|---|---|
| Base text | Light grey |
| `PLAY [name]` banner | Blue, bold |
| `TASK [` and `]` | White, bold |
| The task name | Pale cyan, bold |
| `PLAY RECAP` banner | Violet, bold |
| Star fill, `=>`, JSON punctuation, a zero counter, `No output yet` | Dim grey |
| `ok:` | Green |
| `changed:` | Yellow |
| `skipping:` | Cyan |
| `fatal:`, `FAILED!`, an error line | Red, bold |
| `UNREACHABLE!` | Pink, bold |
| `rescued=` and `ignored=` when not zero | Blue |
| A JSON key, a command flag | Cyan |
| A JSON string | Light green |
| A JSON number | Orange |
| A JSON boolean or null | Violet |
| The `--limit` value | Yellow |
| The program name, the inventory path and the playbook path | White |
| The line `select at least one host` | Amber |

- The host in brackets has the colour of its status word.
- In `PLAY RECAP`, a host name has the colour of its worst state. The order is red for `failed`, pink for `unreachable`, yellow for `changed`, else green.
- The counters use these colours: `ok=` green, `changed=` yellow, `unreachable=` pink, `failed=` red, `skipped=` cyan, and `rescued=` and `ignored=` blue. A zero counter is dim grey.
- The host column has the width of the longest host name.
- The find mark has a yellow background with dark text. The current match also has an outline.
- The colour is a CSS class. A copy and a download hold plain text.

**The toolbar** of a run:

| Control | Action |
|---|---|
| `Follow` | On at first. A scroll up turns it off and shows `Jump to end`. |
| `Pause` | Stops the display, not the run. The label becomes `Resume`. |
| Host chips | One chip `All` and one chip for each host of the run. Each chip has a state dot and filters the terminal by host (`thost`). |
| `Find` | A field, a counter `n / m` or `No match`, and the buttons for the previous and the next match. Enter goes to the next match. |
| `Wrap` | On at first. With `Wrap` off, a long line scrolls inside the terminal. |
| `Copy` | The toast is `output copied`. |
| `Download .log` | The toast is `log downloaded`. |

The hover text of a host chip is the host and the state word of the table below. A line that names no host shows with each host filter.

| Host state | Word |
|---|---|
| `ok` | `Passed` |
| `changed` | `Changed` |
| `failed` | `Failed` |
| `unreachable` | `Unreachable` |
| `running` | `Running`. The dot pulses. |
| `pending` | `Waits` |
| `skipped` | `Not started` |

On a phone, the toolbar scrolls inside itself. The terminal frame fills the height that the window leaves (12.22). A run with many lines scrolls inside the frame. The page shows the output that the server keeps. When the server cut it, the page shows a line that says so (`output_truncated`, `events_truncated` of 4.35).

The terminal is a `role="log"` region with the label `Output of ansible-playbook`. It takes the focus with Tab.

### 12.12 The History tab

The History tab lists the runs of the pair that touched at least one selected host. A run shows when its hosts and the selected hosts share a host. A past run that the selection hides leaves the compare choice.

The page gets the runs from `GET /api/runs` (5.19). The answer gives the server time `now`. The page computes each age from `now`: `now`, `Nm ago`, `Nh ago` or `Nd ago`. The page never reads its own clock for an age.

**Empty states.** One line in place of the list.

| Case | Line |
|---|---|
| The pair has no run | `No run yet.` |
| No host is selected | `No host selected` |
| No run touched the selected hosts | `No run on these hosts` |
| The filters hide every run | `No run matches the filters.` |

**The timeline.** Two lanes. The lane `Check` uses circles. The lane `Apply` uses squares. Each column is one day, and the newest day is at the right.

- A mark is one bar. Its colour is the status. Its shape is the type.
- A status has a colour: `passed`, `failed`, `running` (also `starting`), Stopped (`canceled`) and `lost`. The status is never only a colour: the tooltip and `aria-label` give the word.
- A bar shows one small square for each host in rollout order. With more than 6 hosts, it shows 5 squares and a chip `+N`.
- More than 3 runs in one lane and one day form one group. A group is one bar with a count. Its card says `Open the newest.`
- The box scrolls sideways inside itself. It starts at the newest day. The first column is `today`. The other columns show `MM-DD`.
- A tooltip card gives the type, the age, the status and the duration. A host square gives the host and its state.
- The count line shows `N runs`, then the count of each status. The button `Legend` shows or hides the legend.
- A press on a mark opens the newest run of the mark in its row and scrolls to the row.
- The arrow keys, Home and End move the focus between marks.

**The filters.**

- The buttons `Check` and `Apply` toggle the type. With none on, both types show.
- The select `Status` has `All statuses`, `Passed`, `Failed`, `Stopped` and `Running`. `Failed` also matches `lost`. `Running` also matches `starting`.
- The select `Date` has `Any date`, `Last 24 hours` and `Last 7 days`.
- `Clear` resets the filters.
- The timeline, the list, the badge and the compare choice use the same runs.

**The list.** The list shows 20 rows in a page, with the buttons `Previous` and `Next` and the range `a–b of c`. A row has:

- A check box to compare, and a chevron that opens the row.
- The type pastille, with the status word of 12.10 in its tooltip.
- The time in UTC and the age. The duration. The host chips: the first three, then `+N`. The tooltip of a chip gives the host and its state.

**Compare.** The user ticks two runs. `Compare` is off until two runs are ticked. Its tooltip is `Tick two runs to compare them`. The compare card shows one row for each host: the host, its state in run A and its state in run B. A host that is not in a run shows `not in this run`. The card shows the first 12 hosts and the count of hosts that differ.

**The open row.** One row is open at a time. A second chevron closes the first row. The focus returns to the chevron. The open row has no header. It has two columns and the options block.

- The left column shows the values that the run had (4.35, `vars`). Each field is disabled and grey. A variable with no value shows `not set`.
- A variable that the playbook does not have stays in the list, last, with the same look. It has no link.
- The name of a variable that the playbook has is a link to Details.
- Under the list, the button `Copy params` stands in the centre.
- The right column is the terminal of the run, 420 px high on a desktop and 340 px on a phone. It shows the recorded command with the `$>` marker, the whole output and the colours of 12.11.
- Two icon buttons stand inside the frame, at the top right: `Copy output` and `Download output`. They do what `Copy` and `Download .log` of 12.11 do, with the same toasts.
- Under the columns, one line gives the SSH key exchange of the run (4.35, `kex`): `SSH key exchange: <method> on <hosts>`. With more than one method, the parts are joined by ` · `. A method other than `mlkem768x25519-sha256` has the word `(classical)` after it and the amber colour. `<hosts>` are the first three hosts of the method, then `+N`. The line is absent when the record has no member `kex`.
- Under the columns, a closed block `Ansible options` shows the options of the record (4.35, `options`). It is read-only. It has no filter, no `Unset` and no `Edit`.
- The Rollout row is not in the view.

**`Copy params`.** It puts the values of the run into the inputs of the Run tab and opens the Run tab. It writes nothing.

- It copies only the variables that the playbook has.
- It copies no secret. It copies no host and no option.
- The toast is `N values copied to the inputs`, with `, M skipped` when some were skipped. For one value it is `1 value`.
- The command follows at once and the changed values flash. The History row stays open.

An address with `run=<id>` opens the row of that run (12.19). The page reads the run record, selects its inventory and its playbook, and opens the History tab. When the selection shares no host with the run, the page selects the hosts of the run. A live run is listed and its row stays closed.

### 12.13 The Hosts tab

The Hosts tab shows the host variables that the playbook uses, for the selected hosts. The data come from `GET /api/matrix` (5.12).

The sub-tabs are `All` and one tab for each selected host, in inventory order. Each host tab has a state dot. A host that the user ticks adds its tab. A host that the user clears removes its tab. When that tab is open, the page goes back to `All`. With no selected host, the tab shows `No host selected`.

**The `All` view.** One toolbar row, from the left:

- The field `Filter variables`.
- The switch `Differs between hosts`, with a count. It is off at first. It has `role="switch"` and `aria-checked`. Space and Enter toggle it. On shows only the variables that differ.
- The precedence line: `Weakest to strongest: <layer> < <layer> ... Last one wins.` It names, in Ansible order (10.13), only the layers that at least one cell of the matrix has. Each layer is a chip, and the `<` signs are muted.
- The summary `N hosts · M variables · K differ`, at the right end.

Under 1180 px, the summary takes its own line. The precedence line wraps under the field and the switch when it does not fit.

**The matrix.** One column for each selected host. A row is one variable.

- The matrix has sections: host, group and role. A section head has the name, the counts `N differ` and `M equal`, and a link to the file or the folder.
- A row has the variable name (a link to Details), an info button and one field for each host.
- A cell has a field and an origin chip. The chip names the layer that gives the value (10.13). For the layers `group_vars` and `host_vars`, the chip shows `group_vars/<group>` or `host_vars/<host>`, from the `file` of the cell. The chip `overrides` marks a host layer value that wins over a role default. Its title is `host_vars value over a role default`.
- A cell with `play_wins` has the mark `play`. Its title is `A play sets this variable. A task sees the value of the play.`
- A secret cell shows `hidden` and is read-only.
- A cell write goes to the target of 10.14. The target is not always the host file. The toast is `written to <file>`. A cell of the type `float` is read-only. With `read_only = true`, each cell is read-only (12.3).
- A cell that differs from the other cells of its row has a mark. The mark follows the typed value.
- The page computes `differs` from the shown values.

**A host tab.** The tab shows the same rows with one column. It has no precedence line and no `Differs between hosts` switch.

### 12.14 The Details tab

The Details tab shows a file tree and one file.

**The tree.** It shows the used files of the pair (10.11). Folders have a chevron. The tree has its natural height.

- A file whose path depends on a variable has the mark `dynamic`.
- A refused file has the red mark `refused`. A folder shows the count of refused files in it.
- A `file` parameter can name a file that the pair does not use. The tree then adds that file as one extra row at its root.
- The row of the open file has `aria-current`.

**The toolbar.**

- For a playbook, the run selector (`Plan only`, the live run, or a past run) and the count `N steps · M plays`.
- A switch between `Plan` and `Code` for a playbook. A switch between `Variables` and `Code` for a vars file.
- The switch `Edit`. It is absent with `read_only = true` (12.3).
- A folder button. Its tooltip gives the volume facts of 12.17.

**The Plan view.** The page gets the plan from `GET /api/plan` (5.11).

- Each play is a block. The consecutive steps of one role form a group that can open and close (`role`, 10.8). An import or an include is a step row. The outline has no block and no rescue, so the page shows no group for them.
- A step row has its number, a state dot, the module, the name and its tags among `loop`, `when`, `check` and `dynamic`.
- A press on a step opens its detail. One detail is open at a time. The tabs are `Variables` and `Code`. With a run, they are `Hosts`, `Log`, `Variables` and `Code`. A failed step opens on `Log`.
- With a run selected, a square for each host stands on each step. The squares come from the events of the run (5.20). For a past run, the page uses the plan that the run kept (2.26). The header shows the result, the chips `Failed`, `Changed` and `Skipped` with their counts, and the legend of hosts.
- A failed plan shows the line `The plan failed: <reason>.` in place of the plays. A past run with no stored plan shows the line `This run has no plan.`
- The address parameter `overlay` selects the run (12.19).

**The Code view.** It shows line numbers and colours (12.25). A link `file:line` opens the file with that line marked and in view.

**The `Edit` mode.** The file is a text area with colours below it.

- The page writes the whole file when the user leaves the text. It sends `PUT /api/files` with `If-Match` (5.15). The toast is `written to <path>`. The editor has no Save button.
- A refused write keeps the typed text. The page shows the errors of the code `invalid_file` (5.4) as a list under the text, and marks their lines in the gutter.
- The code `conflict` keeps the typed text. A red line says `The file changed on the server.` The line has one button, `Reload`. It replaces the text by the server text.
- A write that makes the file refused is permitted (2.12). The refused box shows the problems at once.

**The Variables view.** It lists the variables of a vars file that the playbook uses. The page gets the rows from `GET /api/files` (5.14).

- A row has the name, the value (`hidden` for a secret), the status and the layer. The status is `wins`, or `shadowed` with the text `by <file:line> (<layer>)`. The link opens Details at that line. A value of the type `float` is read-only.
- With `Edit` on, each row has the button `Edit`. The value becomes a field. The write goes to the file that 10.14 names. The toast is `written to <file>`.
- With `Edit` on, the button `New variable` opens two fields: a name and a value. The name follows the rule of 2.13 for a new key. The value is not empty. A wrong name or value shows a red edge. Enter writes. The write adds `name: value` to the file (2.13).

**The refused box.** A refused file shows a red box above its text.

- The box has the pastille `Refused`, the text `The analysis refuses this file. A run that reads it is refused.` and the link `Rules`.
- The list of problems follows. A problem has `file:line`, its title and the line `Change: <text>` (9.12).
- Details shows no rule id. The Rules page shows it (12.18).

### 12.15 The New menu

The button `New` in the header opens a menu with four items. The menu has no secret item and no key item. With `read_only = true`, the page shows no button `New` (12.3).

| Item | Dialog | Result |
|---|---|---|
| `Host` | A name and a group | The host in a group of the hosts file of the inventory, and the file `host_vars/<name>.yml` |
| `Playbook` | A name | A file under the playbooks folder. The page adds `.yml` when the name lacks it. |
| `Inventory` | A name | The folder of the inventory with its hosts file |
| `Upload text files` | A file chooser and a target folder | One file for each chosen file |

- The dialog has `Cancel` and `Create`. Enter in a field presses `Create`. The first field takes the focus.
- The upload accepts the extensions `.yml`, `.yaml`, `.cfg`, `.toml`, `.j2` and `.txt`.
- `Host` makes two requests: `PATCH /api/files` with the target `host` on the hosts file (5.16), then `POST /api/files` for `host_vars/<name>.yml` (5.17). Each other item is one request (5.17).
- The text of a created file is the text that 2.14 gives. The server checks the names (2.1) and the limits (7.10).
- A name that exists is refused with the code `already_exists` (5.4). The dialog shows the error and stays open.
- After a good request, a toast shows `written to <file>` for one file, or `N files added` for several. The page reads the tree and the pair view again.

### 12.16 The kebab menu

The kebab button has the label `More actions`. It opens a menu with three items. It has two items when no key place is open (11.6) or when the runner is off (12.5).

| Item | Action |
|---|---|
| `Rules` | Opens the Rules page (12.18). |
| `Volume` | Opens the Volume view (12.17). |
| `Manage saved keys` | Opens the dialog of 11.7. Absent when no key place is open (11.6). |

The configuration file is the only source of the volume (6.10).

### 12.17 The Volume view

The Volume view is read-only. The address is `page=volume` (12.19). The page gets the data from `GET /api/tree` (5.9).

The view shows:

- The name of the volume and the profile (1.3).
- The path of the volume, in the profile `volume` only.
- The counts of playbooks, inventories and roles.
- The count of refused files, and the list of refused files. Each file is a link that opens Details on it.
- The value of `storage.volume.history_keep` (6.10), when `read_only` is `false`.
- The line `Read-only: yes` or `Read-only: no`, from `read_only` of the session (5.8).
- The rescan interval, in the profile `volume` only (`storage.volume.rescan_interval`, 6.10).

The view has no path field and no button. A tooltip with the same facts stands on the folder button of the Details tab.

### 12.18 The Rules page

The address is `page=rules` (12.19). The page shows what `GET /api/rules` gives (5.18). The tab bar does not show. The browser Back button returns to the previous view.

The sections, in this order:

1. **Rules that refuse a file.** A table with the rule name and id, the reason, the change to make, and the count of files that fail the rule. The count is a link that opens the first such file in Details. The rules are the rules of 9.3.
2. **Permitted modules.** The section `Allowed modules` has a list of chips with the count. A list of lookups follows it. Under them, the sentence `They come from the configuration of Pupitre.` (`playbooks.modules`, `playbooks.lookups`, 6.13).
3. **Forbidden keywords.** A table with the keyword and the reason (9.4).
4. **Refused variables.** A table with the variable and the reason (9.5).
5. **Reserved names.** The Pupitre variables, what each one holds and where a play reads it (9.10).
6. **Expected layout.** The layout of the Ansible folder (2.2).

The link `Rules` of the refused box, of the files line and of the popup opens this page.

### 12.19 The state in the address

The page keeps its state in the query string, so that a link, a reload and Back give the same view.

| Parameter | Values | Meaning |
|---|---|---|
| `inv` | An inventory name | The inventory of the pair. |
| `pb` | A playbook path | The playbook of the pair. It is the path of 2.1, as the tree gives it (5.9). |
| `tab` | `run`, `details`, `history`, `hosts` | The tab. The default is `run`. |
| `hosts` | A comma list of host names | The selected hosts. |
| `sel` | `none` | No host is selected. |
| `host` | A host name | The Hosts tab, on the tab of this selected host. |
| `file` | `path` or `path:line` | The Details tab, on this file and line. |
| `view` | `plan`, `code`, `vars` | The view of the Details tab. |
| `edit` | `1` | The Details tab with `Edit` on. With `read_only = true`, the page ignores it (12.3). |
| `opts` | `open`, `unset` | The Run tab with the block `Ansible options` open. `unset` also turns `Unset` on. |
| `page` | `rules`, `volume` | The Rules page or the Volume view. |
| `theme` | `light`, `dark`, `system` | The theme for this load only. The page stores nothing. |
| `thost` | A host name | The Run tab, with the terminal filtered on this host. |
| `overlay` | `plan`, `last`, `live`, or a run id | The Details tab, with this run on the plan. |
| `run` | A run id | The History tab, with the row of this run open. |

Rules of the address:

- The page writes `inv`, `pb` and the selection (`hosts` or `sel=none`) in each address. It writes `tab` when the tab is not `run`.
- The page replaces the address at each change of state. A press on `Rules` or `Volume` adds one entry, so Back returns.
- A parameter that belongs to a tab selects that tab when `tab` is absent: `file`, `view`, `edit` and `overlay` select `details`, `host` selects `hosts`, `run` selects `history`. With another `tab`, the address gives the Not found view.
- `opts` and `thost` belong to the Run tab.
- With `runner.enabled = false`, the default tab is `details`. The page writes `tab` when the tab is not `details`. The tabs `run` and `history` give the Not found view (12.5).
- `hosts` and `sel` together give the Not found view.
- The pages `rules` and `volume` accept no other parameter than `theme`.
- `Copy link` writes the address of the run with `run=<id>` (12.10).
- An unknown parameter, a parameter that is repeated and a value of another form give the Not found view. So do an `inv`, a `pb`, a `file` or a host in `hosts` that names no item.
- A `host` that is not selected opens `All`. A `thost` that names no host of the run clears the filter. A `run` that names no run opens the History tab with no row open.

The Not found view shows the header and the line `Not found.` with a link to `/`.

### 12.20 Errors in the page

Every failed call shows one error toast. The toast has the message of the error (5.4) and its code. The toast has `role="alert"`. A field whose write failed keeps its typed text. It shows a red edge and the error under it. The error stays until the user changes the field.

| Code | What the page does |
|---|---|
| `bad_request`, `invalid_options_request`, `uri_too_long`, `headers_too_large`, `unsupported_media_type`, `method_not_allowed`, `request_timeout`, `payload_too_large`, `precondition_required`, `internal_error`, `misdirected_request`, `cross_site_request` | The toast only. |
| `unauthenticated` | The toast. The page keeps its state and sends no write. |
| `forbidden` | The toast names the action that the answer gives (`action`). |
| `approval_cannot_wait` | The toast. |
| `ceiling_exceeded` | The toast names `ceiling` and `limit`. The popup stays open. |
| `apply_disabled` | The toast. |
| `wrong_channel` | The page stops its relay loop and shows the text of another page (12.10). |
| `not_found` | For a load, the Not found view. For a write, the toast. |
| `conflict` | For a field, the field shows the current value (`value`). For a file, the line of 12.14. |
| `already_exists` | The error under the field of the dialog (12.15). |
| `host_busy`, `runner_busy`, `file_refused`, `invalid_run_request`, `invalid_key` | The lines of 12.9. |
| `seal_key_changed` | The page seals again one time (11.11). A second refusal shows the toast. |
| `run_finished` | The page reads the run again. The toast is not shown. |
| `invalid_file` | The list of errors under the editor, or under the field. |
| `read_only_store` | The toast. The page keeps its state, and it keeps the text that the user typed. It never shows this error in a normal use, because the page shows no write control (12.3). |
| `edit_unsupported` | The field is read-only. The toast gives `reason` and a link that opens the file in Details. |
| `limit_exceeded`, `store_over_limit` | The toast names `limit`. |
| `plan_failed` | The toast names `reason`. |
| `server_busy`, `pdp_unavailable`, `store_unavailable`, `runner_unavailable` | The toast with the text `Try again.` |

When the network is lost, the page shows one line at the top: `The server is not reachable.` The page polls again. The line goes when an answer comes. A run that is live goes on. The page polls its events again.

### 12.21 Focus and screen readers

- A popup is a modal `dialog` with `aria-modal` and `aria-labelledby` on its title. The page under it is inert. Tab and Shift+Tab stay in the popup.
- When a popup opens, the focus goes to its first field, or to its confirm button. When it closes, the focus goes back to the control that opened it.
- A menu and a popover open with the focus on the first item. ArrowDown and ArrowUp move the focus. Escape closes the menu and gives the focus back to its button.
- A tab list uses `role="tablist"`. Only the active tab is in the tab order.
- A switch uses `role="switch"` and `aria-checked`. A toggle button uses `aria-pressed`.
- A tooltip has `role="tooltip"`. A button that has one uses `aria-describedby` while the tooltip shows. The tooltip shows on hover and on focus.
- A toast uses `role="status"`, or `role="alert"` for an error.
- A band, a refusal line and the status of a run use a live region. The page tells each change of the status of a live run.
- The terminal is a `role="log"` region with a label. The timeline marks and the host squares have an `aria-label` with the word of their state.
- A state is never only a colour. A dot has a title or an `aria-label` with the state word.
- With the system setting for reduced motion, the flash, the pulse and the blink of the cursor stop.

### 12.22 Narrow windows

The page is an app shell. The document never scrolls on a wide window.

- `html` and `body` fill the window. The header has the full width and stays on top.
- One element holds the tab row, the tab content and the Ansible sections. It is the only full-width vertical scroll container.
- Inner scrollers are the terminal, the code and editor views of Details, menus and popovers. The inputs card, the History timeline and the Hosts matrix have no vertical scroller. The matrix scrolls sideways.
- The Run tab gives the free height to the terminal. The frame is never under 240 px high. When the window is too low, the page scrolls as one.
- An open options block does not change the height of the terminal. The page scrolls as one when the block does not fit.
- A menu of a button in the bottom bar opens above the button. Its width is the width of the window less 8 px on each side.

| Width and below | Change |
|---|---|
| 1300 px | The left column of the Run tab keeps 420 px at least. The terminal takes the rest. |
| 1180 px | The summary of the Hosts toolbar goes on its own line. |
| 999 px | The Run tab has one column. The terminal takes the rest of the height, 240 px at least. |
| 760 px | The phone layout of the next list. |

The phone layout:

- The document scrolls. The header is sticky at the top.
- The host chip, `Check` and `Apply`, or `Stop`, stand in a bottom bar that is fixed. A button of the bar is 40 px high at least. The page keeps room under its last row.
- The terminal is `max(240px, 40vh)` high. The toolbar of the terminal scrolls inside itself.
- The terminal of an open History row is 340 px high.
- The History row wraps: the type and the time first, then the host chips.
- The options cards use one column.

At 390 px, no view has a horizontal overflow. This holds in both themes. It also holds for each menu, each popup and the Rules page.

### 12.23 The text of the page

- The page shows labels, values and the messages of the server. It has no paragraph that explains a concept, no legend that the user did not ask for, and no hint under a field.
- The texts of the page are English ASD-STE100.
- A label that needs an explanation has an info button. A hover, a focus or a press shows its text as a tooltip. Escape or a press elsewhere hides it. A help text has two sentences at most.
- An empty list shows one line in its place. A search with no result shows one line and no button.
- The page asks no question to confirm. `Stop` acts at once. A deleted stored key asks nothing.
- A button keeps its size and its place when its state changes. A list never pushes the content when it loads.
- A toast stays for 4 s. It never hides a field that the user edits.

Fixed texts:

| Place | Text |
|---|---|
| Toast after a write | `written to <file>` |
| Toast after a create | `N files added` |
| Toast of a copy | `output copied`, `link copied`, `run id copied` |
| Toast of a download | `log downloaded` |
| Idle terminal | `No output yet` |
| Disabled `Compare` | `Tick two runs to compare them` |
| Title of an unreadable pattern | `A play has a hosts pattern that Pupitre cannot read` |
| Hosts tab with no host | `No host selected` |
| Hosts tab with no variable | `No host variables` |
| Run tab with no variable | `No variables` |
| Key list with no key | `No keys` |
| Terminal with no match | `No match` |
| Error toast on a lost network | `The server is not reachable.` |
| Not found view | `Not found.` |

### 12.24 Rules of the page

- The page builds each element with `createElement`, `textContent` and `setAttribute`. It never uses `innerHTML`, `outerHTML`, `insertAdjacentHTML` or `document.write` with data.
- The page has no inline script and no inline event handler. It never calls `eval` or `new Function`. The CSP of 7.5 forbids them.
- The page holds no secret in `localStorage`. The theme is the only item that it keeps there (12.26). The tab keeps the channel of a run in `sessionStorage` (11.8). Part 11 names every other store of the page (11.6, 11.12).
- The code that handles the private key and the passphrase runs in the worker of 11.15.
- The output and the events of a run show as plain text. The page shows each control character as a visible symbol.
- The page sends each write with `Content-Type: application/json`. It keeps the etag of each file that it shows and sends it in `If-Match` or `If-None-Match` (5.5).
- The page checks a typed value before it sends it. The checks are the template markers (2.13), the limit of `runner.forks` and the length of the vault password. The server checks again. The page never changes a value to make it fit.
- An error that the server gives for a field stays under the field until the user changes the field. A check of another field does not clear it.
- The page shows the action of a refusal. It never shows a detail of the PDP (3.21).
- The page reads the limits from `GET /api/session` (5.8).
- The page keeps at most one request in flight for each kind of poll. A poll never stacks.
- The page never puts a private key, a passphrase or a vault password in an address, a log line or a toast.

### 12.25 The colour of the text editors

The Code view and the `Edit` mode show a file in colour. One module does it. It has one tokenizer for each language. A text area holds the text and the cursor. A colour view below it shows the same text with one colour for each kind of token.

| Language | Files | Tokens with a colour |
|---|---|---|
| `yml` | `.yml`, `.yaml` | Comments, keys, strings, numbers, booleans and null, anchors, tags, block scalars. The booleans are the YAML 1.1 booleans, as Ansible reads them. |
| `cfg` | `.cfg`, `.ini` and `ansible.cfg` | Section names, keys, `=`, values, numbers, booleans, and comments with `#` or `;`. |
| `conf` | `.conf` | Block names, braces, directives, numbers and comments. |
| `toml` | `.toml` | Comments, keys, table headers, strings, numbers, dates and booleans. |
| `json` | `.json` | Keys, strings, numbers, booleans, null and punctuation. |
| `md` | `.md` | Headings, fences, comments and links. |
| `sh` | `.sh` | Comments, assignments and `$VAR`. |
| `j2` | A name that ends in `.j2` | The language of the name before `.j2`, plus the template parts `{{ }}`, `{% %}` and `{# #}`. |

A file with another name is plain text with comments and template parts.

- The text area has the text, the selection, the undo list and the clipboard. Its own text is transparent.
- The colour view has the same font and metrics. Each character of the view lies under its character in the text area.
- In the `Edit` mode, the colour view holds its text in one text node. The Code view has no text area. It holds one text node for each line, so that a line can have a mark and a link. In both views, each token with a colour is a range of a highlight of the CSS Custom Highlight API. A browser with no such API shows the text with no colour.
- A tokenizer reads one line at a time, with the state at the start of the line. It never fails. A text that it cannot read is plain text.
- The colour view draws the visible lines and 100 lines above and below them. A line has 400 coloured tokens at most. The drawn part has 12,000 at most. The rest is plain text.
- Each colour has a contrast of 4.5:1 or more on the background, in the light and the dark theme. This holds also on a marked line.
- A text editor never catches the key Tab. The focus of the keyboard can always leave it.
- The colour is not a check. The page has no parser (12.1). An error keeps the mark of its line in the gutter and its message.
- The editor has the attribute `data-lang` with the language name, for the tests.
- The colour view has no animation and no transition.

### 12.26 The theme

The theme button stands in the header. It is one icon button. It has no menu.

- The choices are `System`, `Dark` and `Light`. A press goes to the next choice in this order, then back to `System`.
- The icon shows the current choice: a monitor, a moon or a sun.
- The tooltip and the `aria-label` are `Theme: System`, `Theme: Dark` and `Theme: Light`.
- The choice is in `localStorage` under the key `pupitre.theme`.
- A boot script sets `data-theme-choice` and `data-theme` before the first paint. `System` follows `prefers-color-scheme`, also when the system theme changes.
- A `storage` event from another tab updates the button and the theme.
- The address parameter `theme` forces the choice for one load. It stores nothing. A press after the load cycles from that choice.
- The terminal and the code views keep their own dark or light colours (12.11, 12.25).
- Enter and Space press the button.

### 12.27 Tests of the page

The tests of the page cover these areas. The release gate of 8.12 runs them.

| Area | What the tests prove |
|---|---|
| Behaviour of the screens | Each screen of this part, in a real browser engine, with a stub server. |
| Command vectors | The page and the server build the same display form for the same input (4.16). |
| Real page and server | The page works against the real server: the routes of 5.7, the errors of 5.4, the polls and the relay (11.8). |
| Layout | The layout rules of 12.22 at 1440, 1280, 1024, 760 and 390 px, in both themes, with no overflow. |
| Colour | The contrast of each terminal colour and of each editor colour, in both themes. |
| Keyboard and focus | The rules of 12.21: menus, popups, tabs, switches and the tab order. |
| Address | Each parameter of 12.19, the closed rule, and Back and reload. |
| Secrets | The page keeps no private key, passphrase or vault password in a log, an address or a store in clear (12.24). |
| Editors | The tokenizers of 12.25 on a sample of each language, and the bounds of the colour view. |
| Reduced motion | No flash, no pulse and no blink with the system setting. |
| Read-only store | With `read_only = true` in the session: the tag `read-only` on the volume row, no button `New`, no switch `Edit` in Details and in the block `Ansible options`, read-only cells in the Hosts tab, no write from a Run field, the line of 12.17, and the toast of `read_only_store`. With `false`: each control is present. |

A check on the built page also proves that it knows no parameter outside 12.19.

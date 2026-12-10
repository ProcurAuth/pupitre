// The mount points of the page. main.js calls one of them for each view. Each one gets the node to fill and
// builds the view inside it. A mount reads the state with getState() and follows it with onState(); main.js mounts the view again
// when the page, the tab, the inventory or the playbook changes, so a view needs no code for these four.
//
// Each body below calls the module of its view.
// The nodes (main.js):
//   mountHeader(node)       node = header#app-header. It stays for each view.
//   mountTabs(node)         node = div#tab-row: the tab list, the host chip, Check and Apply.
//   mountRunTab(node)       node = div#tab-panel (role="tabpanel").
//   mountHistoryTab(node)   node = div#tab-panel.
//   mountHostsTab(node)     node = div#tab-panel.
//   mountDetailsTab(node)   node = div#tab-panel.
//   mountVolume(node)       node = main#app-main: the Volume view (12.17).
//   mountRules(node)        node = main#app-main: the Rules page (12.18).

import { buildHeader } from "./header/header.js";
import { mountRulesPage } from "./rules/view.js";
import { buildTabs } from "./tabs.js";
import { mountVolumeView } from "./volume/view.js";
import { mountDetails } from "./details/tab.js";
import { mountHistory } from "./history/tab.js";
import { mountHosts } from "./hosts/tab.js";
import { mountRun } from "./run/tab.js";

export function mountHeader(node) {
  buildHeader(node);
}

export function mountTabs(node) {
  buildTabs(node);
}

export function mountRunTab(node) {
  mountRun(node);
}

export function mountHistoryTab(node) {
  mountHistory(node);
}

export function mountHostsTab(node) {
  mountHosts(node);
}

export function mountDetailsTab(node) {
  mountDetails(node);
}

export function mountVolume(node) {
  mountVolumeView(node);
}

export function mountRules(node) {
  mountRulesPage(node);
}

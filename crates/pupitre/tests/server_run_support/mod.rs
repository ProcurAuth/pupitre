// SPDX-License-Identifier: MIT OR Apache-2.0
//! The support code of the tests of the run routes (5.19 to 5.25): a fixture with the keys of the
//! runner, an outline in the cache of the outlines, a runner node with a fake process control, and the
//! bodies of the requests.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../../../pupitre-runner/tests/executor_support/mod.rs"]
pub mod executor_support;

use std::path::Path;

use pupitre::server::handlers::plan::outline_cache_key;
use pupitre::server::state::RunEnv;
use pupitre_core::etag::parse_hex32;
use pupitre_core::folder::model::{InventoryName, RelPath};
use pupitre_core::json::Json;
use pupitre_core::plan::outline::outline_bytes;
use pupitre_core::plan::testkit::{outline, play, step};
use pupitre_core::plan::types::Outline;
use pupitre_runner::broker::known_hosts::base64_encode;
use pupitre_store::RunStore;

use crate::server_common::{Fixture, Opts, start_fixture};
#[allow(unused_imports)]
pub use executor_support::{Node, Script};

/// The channel hash of the tests: 64 lower-case hexadecimal characters.
pub const CHANNEL_HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// The keys of the runner of a test instance: the settings of the support of the runner tests.
pub fn run_env(root: &Path) -> RunEnv {
    RunEnv { runner: executor_support::settings(root, None) }
}

/// The keys of the runner with a change.
pub fn run_env_with(root: &Path, change: impl FnOnce(&mut pupitre_runner::Settings)) -> RunEnv {
    let mut env = run_env(root);
    change(&mut env.runner);
    env
}

/// The outline of the pair `production` and `playbooks/site.yml` of the seed: one play for the group `web`.
pub fn site_outline() -> Outline {
    outline(vec![play(1, "web", vec![step("Install", "ansible.builtin.debug", "playbooks/site.yml", 4)])], Vec::new())
}

/// Put an outline in the cache of the outlines for the pair, with the files of the volume as they are now.
pub async fn seed_pair(f: &Fixture, playbook: &str, outline: &Outline) {
    let snapshot = f.state.volume.current();
    let key = outline_cache_key(
        &pupitre_runner::settings::PlanLimits::default(),
        &snapshot,
        &InventoryName::parse("production").unwrap(),
        &RelPath::parse(playbook, 8).unwrap(),
    )
    .expect("the pair has a hosts file");
    f.state.runs.put_outline(&parse_hex32(&key).unwrap(), &outline_bytes(outline)).await.unwrap();
}

/// Put the outline of the pair `production` and `playbooks/site.yml` in the cache.
pub async fn seed(f: &Fixture, outline: &Outline) {
    seed_pair(f, "playbooks/site.yml", outline).await;
}

/// Reload the model of the volume, then seed the cache again.
pub async fn rescan_and_seed(f: &Fixture, outline: &Outline) {
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    seed(f, outline).await;
}

/// Write a file in the volume and reload the model.
pub async fn change(f: &Fixture, rel: &str, text: &str) {
    f.write_file(rel, text);
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
}

/// A fixture with the keys of the runner and the outline of `site_outline` in the cache.
pub async fn fixture(opts: Opts) -> Fixture {
    fixture_with(opts, |_| {}).await
}

/// A fixture as `fixture`, with a change of the keys of the runner.
pub async fn fixture_with(opts: Opts, change: impl FnOnce(&mut pupitre_runner::Settings)) -> Fixture {
    let f = bare_fixture(opts, change).await;
    seed(&f, &site_outline()).await;
    f
}

/// A fixture as `fixture_with`, with an empty cache of the outlines. The cache keeps the first outline of a
/// key, so a test that needs another outline for the same files starts here.
pub async fn bare_fixture(opts: Opts, change: impl FnOnce(&mut pupitre_runner::Settings)) -> Fixture {
    let f = start_fixture(opts.runner()).await;
    f.state.set_run_env(run_env_with(f.dir.path(), change));
    f
}

/// Start a runner node on the stores of the fixture. The node has a fake process control and fake parts of a
/// run, and it shares the signal of the server.
pub async fn start_node(f: &Fixture) -> Node {
    let mut node = Node::new(&f.dir.path().join("node"), f.state.runs.clone(), f.state.files.clone(), None);
    node.wake = f.state.wake.clone();
    node.start().await;
    node
}

/// The wire blob of a public key of the type Ed25519, with a fill byte that makes keys differ.
pub fn ed25519_blob(fill: u8) -> Vec<u8> {
    let mut blob = Vec::new();
    blob.extend_from_slice(&11u32.to_be_bytes());
    blob.extend_from_slice(b"ssh-ed25519");
    blob.extend_from_slice(&32u32.to_be_bytes());
    blob.extend_from_slice(&[fill; 32]);
    blob
}

/// A valid public key of OpenSSH of the type Ed25519.
pub fn ed25519_key(fill: u8) -> String {
    format!("ssh-ed25519 {}", base64_encode(&ed25519_blob(fill)))
}

/// The JSON of the member `key` of a request.
pub fn key_json(fill: u8) -> String {
    format!(r#"{{"type":"ed25519","public_key":"{}","place":"page"}}"#, ed25519_key(fill))
}

/// The body of a request for the pair of the seed. `hosts` is the list of host names, and `extra` holds more
/// members, for example the key.
pub fn run_body(mode: &str, hosts: &[&str], vars: &str, extra: &str) -> String {
    let hosts: Vec<String> = hosts.iter().map(|h| format!("\"{h}\"")).collect();
    let mut text = format!(
        r#"{{"inventory":"production","playbook":"playbooks/site.yml","mode":"{mode}","hosts":[{}],"vars":{vars}"#,
        hosts.join(",")
    );
    if !extra.is_empty() {
        text.push(',');
        text.push_str(extra);
    }
    text.push('}');
    text
}

/// A body for the SSH hosts of the seed: the key and the channel hash.
pub fn ssh_body(mode: &str, hosts: &[&str]) -> String {
    run_body(mode, hosts, "[]", &format!(r#""key":{},"channel_hash":"{CHANNEL_HASH}""#, key_json(1)))
}

/// Make the hosts of the group `web` local: no key, no channel, and no lock key.
pub fn make_local(root: &Path) {
    std::fs::write(
        root.join("inventories/production/group_vars/web.yml"),
        "---\nrelease: v1\nansible_user: web\nansible_connection: local\n",
    )
    .unwrap();
}

/// The members of a JSON object, for a test.
pub fn obj(j: &Json) -> &std::collections::BTreeMap<String, Json> {
    j.as_object().unwrap()
}

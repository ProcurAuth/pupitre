// SPDX-License-Identifier: MIT OR Apache-2.0
//! The static files of the page (5.28), embedded in the binary.
//!
//! The folder `web/` of the repository holds the files. [`ASSETS`] lists each file below
//! `/static/<build>/`, in the byte order of the paths. [`SHELL`] is the HTML of each page, with the
//! markers `{{base}}` and `{{build}}`. The server answers the shell with `pages::render`,
//! which sets the build id of the server, and a static path with [`find`]. [`render_shell`] is the
//! function that the tests use.
//!
//! The list [`ASSETS`] is written by `tests/page/gen_assets.py`. The test `web_assets` and the script
//! `tests/page/check_page.py` fail when a file of `web/` is not in the list.

use std::sync::OnceLock;

use pupitre_core::etag::sha256_hex;

/// One static file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    /// The path below `/static/<build>/`, for example `css/base.css`.
    pub path: &'static str,
    /// The `Content-Type` of the answer.
    pub content_type: &'static str,
    /// The bytes.
    pub bytes: &'static [u8],
}

/// The static files, in the byte order of their paths.
#[rustfmt::skip]
pub const ASSETS: &[Asset] = &[
    // ASSETS BEGIN (written by tests/page/gen_assets.py)
    Asset { path: "css/base.css", content_type: "text/css; charset=utf-8", bytes: include_bytes!("../../../web/css/base.css") },
    Asset { path: "css/design.css", content_type: "text/css; charset=utf-8", bytes: include_bytes!("../../../web/css/design.css") },
    Asset { path: "css/details19s.css", content_type: "text/css; charset=utf-8", bytes: include_bytes!("../../../web/css/details19s.css") },
    Asset { path: "css/keys.css", content_type: "text/css; charset=utf-8", bytes: include_bytes!("../../../web/css/keys.css") },
    Asset { path: "css/menus.css", content_type: "text/css; charset=utf-8", bytes: include_bytes!("../../../web/css/menus.css") },
    Asset { path: "css/old.css", content_type: "text/css; charset=utf-8", bytes: include_bytes!("../../../web/css/old.css") },
    Asset { path: "css/opts19s.css", content_type: "text/css; charset=utf-8", bytes: include_bytes!("../../../web/css/opts19s.css") },
    Asset { path: "css/run.css", content_type: "text/css; charset=utf-8", bytes: include_bytes!("../../../web/css/run.css") },
    Asset { path: "css/run19s.css", content_type: "text/css; charset=utf-8", bytes: include_bytes!("../../../web/css/run19s.css") },
    Asset { path: "css/term19s.css", content_type: "text/css; charset=utf-8", bytes: include_bytes!("../../../web/css/term19s.css") },
    Asset { path: "css/tokens.css", content_type: "text/css; charset=utf-8", bytes: include_bytes!("../../../web/css/tokens.css") },
    Asset { path: "css/views.css", content_type: "text/css; charset=utf-8", bytes: include_bytes!("../../../web/css/views.css") },
    Asset { path: "favicon.svg", content_type: "image/svg+xml", bytes: include_bytes!("../../../web/favicon.svg") },
    Asset { path: "fonts/inter/InterVariable.woff2", content_type: "font/woff2", bytes: include_bytes!("../../../web/fonts/inter/InterVariable.woff2") },
    Asset { path: "fonts/inter/LICENSE", content_type: "text/plain; charset=utf-8", bytes: include_bytes!("../../../web/fonts/inter/LICENSE") },
    Asset { path: "icons.svg", content_type: "image/svg+xml", bytes: include_bytes!("../../../web/icons.svg") },
    Asset { path: "js/api.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/api.js") },
    Asset { path: "js/boot_theme.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/boot_theme.js") },
    Asset { path: "js/command/grammar.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/command/grammar.js") },
    Asset { path: "js/command/parts.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/command/parts.js") },
    Asset { path: "js/command/preview.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/command/preview.js") },
    Asset { path: "js/details/model.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/details/model.js") },
    Asset { path: "js/details/plan.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/details/plan.js") },
    Asset { path: "js/details/tab.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/details/tab.js") },
    Asset { path: "js/details/tips.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/details/tips.js") },
    Asset { path: "js/details/tree.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/details/tree.js") },
    Asset { path: "js/details/vars.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/details/vars.js") },
    Asset { path: "js/errors.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/errors.js") },
    Asset { path: "js/focus.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/focus.js") },
    Asset { path: "js/header/header.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/header/header.js") },
    Asset { path: "js/header/model.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/header/model.js") },
    Asset { path: "js/history/model.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/history/model.js") },
    Asset { path: "js/history/runview.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/history/runview.js") },
    Asset { path: "js/history/tab.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/history/tab.js") },
    Asset { path: "js/history/timeline.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/history/timeline.js") },
    Asset { path: "js/hostmenu/menu.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/hostmenu/menu.js") },
    Asset { path: "js/hostmenu/model.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/hostmenu/model.js") },
    Asset { path: "js/hostmenu/pair.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/hostmenu/pair.js") },
    Asset { path: "js/hosts/model.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/hosts/model.js") },
    Asset { path: "js/hosts/tab.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/hosts/tab.js") },
    Asset { path: "js/kebab.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/kebab.js") },
    Asset { path: "js/keys/key_block.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/keys/key_block.js") },
    Asset { path: "js/keys/key_client.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/keys/key_client.js") },
    Asset { path: "js/keys/keys_dialog.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/keys/keys_dialog.js") },
    Asset { path: "js/keys/places.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/keys/places.js") },
    Asset { path: "js/keys/reconnect.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/keys/reconnect.js") },
    Asset { path: "js/keys/signing.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/keys/signing.js") },
    Asset { path: "js/kit.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/kit.js") },
    Asset { path: "js/lib/colour/tokens.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/lib/colour/tokens.js") },
    Asset { path: "js/lib/colour/view.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/lib/colour/view.js") },
    Asset { path: "js/lib/keybox/bcrypt_pbkdf.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/lib/keybox/bcrypt_pbkdf.js") },
    Asset { path: "js/lib/keybox/key_vault.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/lib/keybox/key_vault.js") },
    Asset { path: "js/lib/keybox/key_worker.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/lib/keybox/key_worker.js") },
    Asset { path: "js/lib/keybox/openssh.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/lib/keybox/openssh.js") },
    Asset { path: "js/lib/keybox/relay.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/lib/keybox/relay.js") },
    Asset { path: "js/lib/keybox/seal.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/lib/keybox/seal.js") },
    Asset { path: "js/lib/keybox/ssh_sig.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/lib/keybox/ssh_sig.js") },
    Asset { path: "js/lib/keybox/wire.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/lib/keybox/wire.js") },
    Asset { path: "js/main.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/main.js") },
    Asset { path: "js/mount.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/mount.js") },
    Asset { path: "js/newmenu/menu.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/newmenu/menu.js") },
    Asset { path: "js/newmenu/model.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/newmenu/model.js") },
    Asset { path: "js/options/block.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/options/block.js") },
    Asset { path: "js/poll.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/poll.js") },
    Asset { path: "js/rules/model.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/rules/model.js") },
    Asset { path: "js/rules/view.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/rules/view.js") },
    Asset { path: "js/run/actions.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/run/actions.js") },
    Asset { path: "js/run/live.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/run/live.js") },
    Asset { path: "js/run/model.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/run/model.js") },
    Asset { path: "js/run/panel.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/run/panel.js") },
    Asset { path: "js/run/popup.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/run/popup.js") },
    Asset { path: "js/run/rollout.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/run/rollout.js") },
    Asset { path: "js/run/tab.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/run/tab.js") },
    Asset { path: "js/run/vars.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/run/vars.js") },
    Asset { path: "js/run/write.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/run/write.js") },
    Asset { path: "js/selector/menu.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/selector/menu.js") },
    Asset { path: "js/selector/model.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/selector/model.js") },
    Asset { path: "js/selector/tree.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/selector/tree.js") },
    Asset { path: "js/session.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/session.js") },
    Asset { path: "js/state.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/state.js") },
    Asset { path: "js/tabs.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/tabs.js") },
    Asset { path: "js/terminal/dom.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/terminal/dom.js") },
    Asset { path: "js/terminal/lines.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/terminal/lines.js") },
    Asset { path: "js/terminal/view.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/terminal/view.js") },
    Asset { path: "js/theme.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/theme.js") },
    Asset { path: "js/toast.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/toast.js") },
    Asset { path: "js/ui.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/ui.js") },
    Asset { path: "js/vendor/argon2id.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/vendor/argon2id.js") },
    Asset { path: "js/vendor/argon2id.provenance.json", content_type: "text/plain; charset=utf-8", bytes: include_bytes!("../../../web/js/vendor/argon2id.provenance.json") },
    Asset { path: "js/volume/model.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/volume/model.js") },
    Asset { path: "js/volume/view.js", content_type: "text/javascript; charset=utf-8", bytes: include_bytes!("../../../web/js/volume/view.js") },
    // ASSETS END
];

/// The shell of the page (5.28), with the markers `{{base}}` and `{{build}}`.
pub const SHELL: &str = include_str!("../../../web/shell.html");

/// The marker of the relative path to the root in [`SHELL`].
pub const MARKER_BASE: &str = "{{base}}";

/// The marker of the build identifier in [`SHELL`].
pub const MARKER_BUILD: &str = "{{build}}";

/// The identifier of the build (5.28): the first 12 hexadecimal characters of a SHA-256 over all
/// static files.
///
/// The hash reads the files of [`ASSETS`] in the order of their paths. For each file it reads the
/// path, a zero byte, the bytes and a zero byte. The shell is not a static file, so it is not in
/// the input. The value is the same for each call of one binary.
pub fn build_id() -> &'static str {
    static BUILD: OnceLock<String> = OnceLock::new();
    BUILD.get_or_init(|| {
        let mut input = Vec::new();
        for asset in ASSETS {
            input.extend_from_slice(asset.path.as_bytes());
            input.push(0);
            input.extend_from_slice(asset.bytes);
            input.push(0);
        }
        sha256_hex(&input)[..12].to_string()
    })
}

/// The relative path from the path of a request to the root `/` (5.28).
///
/// A path with one `/` gives `./`. A path with n `/`, n of 2 or more, gives `../` n - 1 times. The
/// function counts each `/` of the path that the server received, also an empty segment. A path
/// with no `/` gives `./`. The result holds only `.` and `/`, so it needs no escape.
pub fn base_of(path: &str) -> String {
    let slashes = path.bytes().filter(|b| *b == b'/').count();
    if slashes <= 1 { "./".to_owned() } else { "../".repeat(slashes - 1) }
}

/// The shell of a page for the path of a request (5.28). The element `<base href>` is the relative
/// path from this path to the root, so the page stays below the prefix of its address.
pub fn render_shell(path: &str) -> String {
    SHELL.replace(MARKER_BASE, &base_of(path)).replace(MARKER_BUILD, build_id())
}

/// The static file for a path below `/static/<build>/`. It gives `None` for a path that is not in
/// the list.
pub fn find(path: &str) -> Option<&'static Asset> {
    ASSETS.binary_search_by(|asset| asset.path.as_bytes().cmp(path.as_bytes())).ok().map(|i| &ASSETS[i])
}

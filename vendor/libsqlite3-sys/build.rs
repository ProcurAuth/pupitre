// hune: this build script replaces the one of the upstream crate. It builds the bundled amalgamation
// `sqlite3/sqlite3.c` with the crate `cc`, with one fixed list of compile options. It reads no environment variable
// of its own: the upstream variables `LIBSQLITE3_SYS_USE_PKG_CONFIG`, `LIBSQLITE3_FLAGS`, `SQLITE_MAX_VARIABLE_NUMBER`,
// `SQLITE_MAX_EXPR_DEPTH` and `SQLITE_MAX_COLUMN` are gone, and so are the bindgen, pkg-config, vcpkg, SQLCipher,
// loadable extension and Windows or wasm paths. The only variable that it reads is `OUT_DIR`, which cargo sets, and
// the variables that the crate `cc` reads for the C compiler. The notes on each option are in the comments below.
use std::env;
use std::path::Path;

/// The compile options of SQLite, fixed. Hune opens one database file with one process and no extension, so the
/// list removes the code that Hune cannot use.
const OPTIONS: &[&str] = &[
    // Not an extension: the core of the library.
    "-DSQLITE_CORE",
    // Serialized mode. A connection is used by one thread at a time, but the mode costs little and it keeps the
    // library safe if a connection ever crosses threads. rusqlite checks that the mode is not 0.
    "-DSQLITE_THREADSAFE=1",
    // No loadable extension: `load_extension()` and `sqlite3_load_extension()` do not exist, so an SQL text cannot
    // load native code. SQLite has no network code. These options leave the file system as the only outside access.
    "-DSQLITE_OMIT_LOAD_EXTENSION=1",
    // No shared cache (deprecated by the authors), no deprecated interface, no `TCL` variables.
    "-DSQLITE_OMIT_SHARED_CACHE=1",
    "-DSQLITE_OMIT_DEPRECATED=1",
    "-DSQLITE_OMIT_TCL_VARIABLE=1",
    // Double quotes are for identifiers only, so a typo in a string literal is an error and not a column name.
    "-DSQLITE_DQS=0",
    // Foreign keys are on for each connection. Hune also sets the pragma at the open.
    "-DSQLITE_DEFAULT_FOREIGN_KEYS=1",
    // A connection does not trust the schema (views, triggers and functions of the schema) by default.
    "-DSQLITE_TRUSTED_SCHEMA=0",
    // Durability. With the journal mode WAL, `synchronous=FULL` syncs the log at each commit: a commit that returned
    // is on the disk after a power loss. The default of WAL without this option is the same value, but the two
    // options write the choice in the binary and Hune sets the pragma at each open as well.
    "-DSQLITE_DEFAULT_SYNCHRONOUS=2",
    "-DSQLITE_DEFAULT_WAL_SYNCHRONOUS=2",
    // Temporary tables and indexes stay in memory. No temporary file is made, so only the database file and its
    // `-wal`, `-shm` and lock files exist on the disk (rule R4).
    "-DSQLITE_TEMP_STORE=3",
    // The checks of the arguments of the interface: a bad pointer or a closed handle gives an error code.
    "-DSQLITE_ENABLE_API_ARMOR=1",
    // `LIKE` never matches a BLOB, as it does for a TEXT value only.
    "-DSQLITE_LIKE_DOESNT_MATCH_BLOBS=1",
    // No memory statistics: the counters cost a mutex on each allocation.
    "-DSQLITE_DEFAULT_MEMSTATUS=0",
    // `usleep` and `localtime_r` exist on the targets of Hune (Linux, glibc and musl).
    "-DHAVE_USLEEP=1",
    "-DHAVE_LOCALTIME_R=1",
];

fn main() {
    let out_dir = env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    let manifest = env!("CARGO_MANIFEST_DIR");
    let source = Path::new(manifest).join("sqlite3").join("sqlite3.c");
    // The bindings are the pregenerated file `sqlite3/bindgen_bundled_version.rs`, which `src/lib.rs` includes
    // from the source tree. Nothing is generated or copied at build time.
    println!("cargo:include={}", Path::new(manifest).join("sqlite3").display());
    println!("cargo:rerun-if-changed={}", source.display());
    println!("cargo:rerun-if-changed=build.rs");
    let mut build = cc::Build::new();
    build.file(&source).warnings(false);
    for option in OPTIONS {
        build.flag(option);
    }
    build.compile("sqlite3");
    println!("cargo:lib_dir={out_dir}");
}

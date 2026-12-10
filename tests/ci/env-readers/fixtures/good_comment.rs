// std::env::var("HOME") is never called here.
/* getenv(x) */
fn f() { let _s = "std::env::var is a text"; }

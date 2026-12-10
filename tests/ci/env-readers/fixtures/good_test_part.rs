fn f() {}

#[cfg(test)]
mod tests {
    #[test]
    fn t() { let _ = std::env::var("HOME"); }
}

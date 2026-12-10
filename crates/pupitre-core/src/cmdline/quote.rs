// SPDX-License-Identifier: MIT OR Apache-2.0
//! The bash quotes of the display form (4.16).

/// True for a character that needs no quote: `A-Z a-z 0-9 _ @ % + = : , . / -`.
fn is_plain(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '@' | '%' | '+' | '=' | ':' | ',' | '.' | '/' | '-')
}

/// The text for use inside single quotes: each `'` becomes `'\''`. A `$` stays literal.
pub(super) fn single(text: &str) -> String {
    text.replace('\'', "'\\''")
}

/// One shell word. A text with only plain characters stays as it is. Any other text, also the
/// empty text, is in single quotes.
pub(super) fn word(text: &str) -> String {
    if !text.is_empty() && text.chars().all(is_plain) { text.to_string() } else { format!("'{}'", single(text)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p4_16_a_plain_word_has_no_quote() {
        for plain in ["a", "web-01,web-02", "inventories/prod/hosts.yml", "a@b+c=d:e%f_g.h/i-J9"] {
            assert_eq!(word(plain), plain);
        }
    }

    #[test]
    fn p4_16_a_word_with_another_character_is_in_single_quotes() {
        assert_eq!(word(""), "''");
        assert_eq!(word("a b"), "'a b'");
        assert_eq!(word("$HOME"), "'$HOME'");
        assert_eq!(word("a;b"), "'a;b'");
        assert_eq!(word("it's"), "'it'\\''s'");
        assert_eq!(word("'"), "''\\'''");
    }

    #[test]
    fn p4_16_a_single_quote_inside_a_quoted_text_is_closed_and_escaped() {
        assert_eq!(single("a'b'c"), "a'\\''b'\\''c");
        assert_eq!(single("$x `y` \"z\""), "$x `y` \"z\"");
    }
}

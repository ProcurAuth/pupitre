// SPDX-License-Identifier: MIT OR Apache-2.0
//! The text of a float on the wire (5.3).
//!
//! A JSON answer holds no number with a fraction (2.10). A value of the type `float` goes as a JSON
//! text. The text is the shortest decimal text that reads back as the same 64-bit number. From
//! 0.0001 to 10^16 it has a point and one or more digits after it. Else it has the form
//! `<digits>e<exponent>`.

/// The text of a float: the shortest text that reads back as the same number (5.3).
///
/// The special values are `.inf`, `-.inf` and `.nan`, as YAML writes them.
pub fn float_text(value: f64) -> String {
    if value.is_nan() {
        ".nan".to_string()
    } else if value == f64::INFINITY {
        ".inf".to_string()
    } else if value == f64::NEG_INFINITY {
        "-.inf".to_string()
    } else {
        // The debug form of a finite `f64` is the shortest round trip text. It switches to the
        // exponent form below 1e-4 and from 1e16, and it has a point in the other forms.
        format!("{value:?}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p5_3_a_float_has_the_shortest_round_trip_text() {
        for (value, text) in [
            (0.5, "0.5"),
            (1000.0, "1000.0"),
            (1e3, "1000.0"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e16"),
            (0.0001, "0.0001"),
            (1e-5, "1e-5"),
            (1.5e-7, "1.5e-7"),
            (0.1 + 0.2, "0.30000000000000004"),
            (-2.5, "-2.5"),
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (f64::MAX, "1.7976931348623157e308"),
            (f64::MIN_POSITIVE, "2.2250738585072014e-308"),
        ] {
            assert_eq!(float_text(value), text, "{value:?}");
        }
    }

    #[test]
    fn p5_3_the_special_values_have_the_yaml_text() {
        assert_eq!(float_text(f64::INFINITY), ".inf");
        assert_eq!(float_text(f64::NEG_INFINITY), "-.inf");
        assert_eq!(float_text(f64::NAN), ".nan");
        assert_eq!(float_text(-f64::NAN), ".nan");
    }

    #[test]
    fn p5_3_the_text_reads_back_as_the_same_number() {
        for value in [0.5, 1000.0, 1e16, 0.0001, 1e-5, 1.5e-7, 123456.789, 1e300, 5e-324] {
            let back: f64 = float_text(value).parse().unwrap();
            assert_eq!(back.to_bits(), value.to_bits(), "{value:?}");
        }
    }

    #[test]
    fn p5_3_the_form_with_no_exponent_has_a_point() {
        for value in [1.0, 12.0, 100000.0, 123456789012345.0, 0.0001, 0.00012] {
            let text = float_text(value);
            assert!(!text.contains('e'), "{text}");
            assert!(text.contains('.'), "{text}");
        }
    }
}

//! Java-compatible `Double.toString` / `Float.toString` formatting.
//!
//! Java prints finite values in `[1e-3, 1e7)` as plain decimals with at least
//! one fractional digit (`"1.0"`, `"0.001"`) and everything else in
//! "computerized scientific notation" (`"1.0E7"`, `"1.5E-5"`).
//!
//! Digit selection follows the JDK 19+ specification: let `m` be the length
//! of the shortest decimal that rounds to the value (Rust's `{:e}` gives it);
//! Java then prints the decimal of length `max(m, 2)` *closest* to the exact
//! value, breaking ties towards an even last digit. Rust's exact-precision
//! formatting (`{:.N$e}`) is correctly rounded with ties-to-even, so it yields
//! exactly that decimal. This is why `Double.MIN_VALUE` prints as `4.9E-324`
//! and `-2460938.25f` as `-2460938.2`.
//!
//! Parity note: JDK 6–8 `FloatingDecimal` occasionally emitted a longer digit
//! string (e.g. `"0.0020"`); these strings are display-only (NBT `toString`,
//! logs) and never reach the wire or save files.

/// `Double.toString(v)`.
pub fn double_to_string(v: f64) -> String {
    if let Some(special) = special(v.is_nan(), v.is_infinite(), v == 0.0, v.is_sign_negative()) {
        return special.to_owned();
    }
    let digits = significant_digits(&format!("{v:e}")).max(2);
    layout(
        &format!("{v:.*e}", digits - 1),
        (1e-3..1e7).contains(&v.abs()),
    )
}

/// `Float.toString(v)`.
pub fn float_to_string(v: f32) -> String {
    if let Some(special) = special(v.is_nan(), v.is_infinite(), v == 0.0, v.is_sign_negative()) {
        return special.to_owned();
    }
    let digits = significant_digits(&format!("{v:e}")).max(2);
    layout(
        &format!("{v:.*e}", digits - 1),
        (1e-3..1e7).contains(&v.abs()),
    )
}

fn special(nan: bool, infinite: bool, zero: bool, negative: bool) -> Option<&'static str> {
    match (nan, infinite, zero, negative) {
        (true, ..) => Some("NaN"),
        (_, true, _, false) => Some("Infinity"),
        (_, true, _, true) => Some("-Infinity"),
        (_, _, true, false) => Some("0.0"),
        (_, _, true, true) => Some("-0.0"),
        _ => None,
    }
}

/// Number of mantissa digits in a `{:e}` string such as `-1.2345e6`.
fn significant_digits(sci: &str) -> usize {
    let mantissa = sci.split_once('e').map_or(sci, |(m, _)| m);
    mantissa.chars().filter(char::is_ascii_digit).count()
}

/// Converts Rust's shortest scientific form (`-1.2345e6`) into Java's layout.
fn layout(sci: &str, plain: bool) -> String {
    let (negative, body) = match sci.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, sci),
    };
    let (mantissa, exp) = body
        .split_once('e')
        .expect("`{:e}` output always contains an exponent");
    let exp: i32 = exp.parse().expect("`{:e}` exponent is an integer");
    let mut digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }

    let mut out = String::with_capacity(digits.len() + 8);
    if negative {
        out.push('-');
    }
    if plain {
        if exp >= 0 {
            let int_len = exp as usize + 1;
            if digits.len() <= int_len {
                out.push_str(&digits);
                out.extend(std::iter::repeat_n('0', int_len - digits.len()));
                out.push_str(".0");
            } else {
                out.push_str(&digits[..int_len]);
                out.push('.');
                out.push_str(&digits[int_len..]);
            }
        } else {
            out.push_str("0.");
            out.extend(std::iter::repeat_n('0', (-exp - 1) as usize));
            out.push_str(&digits);
        }
    } else {
        out.push_str(&digits[..1]);
        out.push('.');
        if digits.len() > 1 {
            out.push_str(&digits[1..]);
        } else {
            out.push('0');
        }
        out.push('E');
        out.push_str(&exp.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected strings produced by `Double.toString` on OpenJDK 21.
    #[test]
    fn doubles_match_jdk() {
        let cases: &[(f64, &str)] = &[
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (-1.5, "-1.5"),
            (100.0, "100.0"),
            (0.001, "0.001"),
            (0.000_999, "9.99E-4"),
            (1234567.0, "1234567.0"),
            (1e7, "1.0E7"),
            (12345678.9, "1.23456789E7"),
            (0.1, "0.1"),
            (65.62000000476837, "65.62000000476837"),
            (1.5e-5, "1.5E-5"),
            (f64::MAX, "1.7976931348623157E308"),
            (f64::MIN_POSITIVE, "2.2250738585072014E-308"),
            (f64::NAN, "NaN"),
            (f64::NEG_INFINITY, "-Infinity"),
        ];
        for (v, want) in cases {
            assert_eq!(double_to_string(*v), *want, "Double.toString({v:?})");
        }
    }

    /// Expected strings produced by `Float.toString` on OpenJDK 21.
    #[test]
    fn floats_match_jdk() {
        let cases: &[(f32, &str)] = &[
            (0.0, "0.0"),
            (1.0, "1.0"),
            (0.1, "0.1"),
            (1.62, "1.62"),
            (20.0, "20.0"),
            (-0.5, "-0.5"),
            (1e7, "1.0E7"),
            (3.4028235e38, "3.4028235E38"),
            (1e-4, "1.0E-4"),
            (f32::INFINITY, "Infinity"),
        ];
        for (v, want) in cases {
            assert_eq!(float_to_string(*v), *want, "Float.toString({v:?})");
        }
    }
}

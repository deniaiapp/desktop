//! Numbers as `Intl.NumberFormat` writes them in English and Japanese, for the
//! interactive blocks (`lib/intelligent-ui/format.ts`).

use super::spec::{Format, NumberStyle};
use crate::i18n::is_japanese;

/// Currencies with a symbol: code, English, Japanese.
const SYMBOLS: [(&str, &str, &str); 22] = [
    ("AUD", "A$", "A$"),
    ("BRL", "R$", "R$"),
    ("CAD", "CA$", "CA$"),
    ("CNY", "CN¥", "元"),
    ("EUR", "€", "€"),
    ("GBP", "£", "£"),
    ("HKD", "HK$", "HK$"),
    ("ILS", "₪", "₪"),
    ("INR", "₹", "₹"),
    ("JPY", "¥", "￥"),
    ("KRW", "₩", "₩"),
    ("MXN", "MX$", "MX$"),
    ("NZD", "NZ$", "NZ$"),
    ("PHP", "₱", "PHP"),
    ("TWD", "NT$", "NT$"),
    ("USD", "$", "$"),
    ("VND", "₫", "₫"),
    ("XAF", "FCFA", "FCFA"),
    ("XCD", "EC$", "EC$"),
    ("XCG", "Cg.", "Cg"),
    ("XOF", "F\u{202f}CFA", "F\u{202f}CFA"),
    ("XPF", "CFPF", "CFPF"),
];

/// Currencies written without decimals.
const WHOLE: &str = "AFN ALL BIF CLP COP DJF GNF HUF IDR IQD IRR ISK JPY KMF KPW KRW LAK LBP MGA \
                     MMK PKR PYG RWF SLL SOS SYP UGX VND VUV XAF XOF XPF YER";

/// `value` in plain digits with `least` to `most` decimals, halves away from
/// zero. Works on the shortest decimal form, so 1.005 gives 1.01.
fn fixed(value: f64, least: usize, most: usize) -> (String, String) {
    let text = value.abs().to_string();
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let mut digits: Vec<u8> = whole.bytes().chain(fraction.bytes().take(most)).collect();
    let up = fraction
        .as_bytes()
        .get(most)
        .is_some_and(|digit| *digit >= b'5');
    if up {
        let mut at = digits.len();
        loop {
            if at == 0 {
                digits.insert(0, b'1');
                break;
            }
            at -= 1;
            if digits[at] < b'9' {
                digits[at] += 1;
                break;
            }
            digits[at] = b'0';
        }
    }
    let decimals = fraction.len().min(most);
    let split = digits.len() - decimals;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let mut fraction = text(&digits[split..]);
    while fraction.len() > least && fraction.ends_with('0') {
        fraction.pop();
    }
    while fraction.len() < least {
        fraction.push('0');
    }
    (text(&digits[..split]), fraction)
}

fn grouped(whole: &str) -> String {
    let mut out = String::new();
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn join(whole: String, fraction: String) -> String {
    if fraction.is_empty() {
        whole
    } else {
        format!("{whole}.{fraction}")
    }
}

fn sign(value: f64) -> &'static str {
    if value.is_sign_negative() { "-" } else { "" }
}

/// With thousands separators and up to `most` decimals.
pub fn plain(value: f64, most: usize) -> String {
    let (whole, fraction) = fixed(value, 0, most);
    format!("{}{}", sign(value), join(grouped(&whole), fraction))
}

/// `share` (0 to 1) as a percentage with at most one decimal.
pub fn percent(share: f64) -> String {
    format!("{}%", plain(share * 100., 1))
}

/// Short, for an axis: 1.2K, 3.4M; in Japanese 1.2万, 3.4億.
pub fn compact(value: f64) -> String {
    compact_in(value, is_japanese())
}

fn compact_in(value: f64, japanese: bool) -> String {
    let (units, digits): (&[&str], usize) = if japanese {
        (&["", "万", "億", "兆", "京"], 4)
    } else {
        (&["", "K", "M", "B", "T"], 3)
    };
    let step = 10f64.powi(digits as i32);
    let (mut unit, mut scaled) = (0, value);
    while scaled.abs() >= step && unit + 1 < units.len() {
        scaled /= step;
        unit += 1;
    }
    let (mut whole, mut fraction) = fixed(scaled, 0, 1);
    // 999.95K rounds to 1M.
    if whole.len() > digits && unit + 1 < units.len() {
        (whole, fraction) = ("1".into(), String::new());
        unit += 1;
    }
    let whole = if whole.len() > 4 {
        grouped(&whole)
    } else {
        whole
    };
    format!("{}{}{}", sign(value), join(whole, fraction), units[unit])
}

/// A calculator's result; a result that is no number shows as a dash.
pub fn result(value: f64, format: &Format) -> String {
    result_in(value, format, is_japanese())
}

fn result_in(value: f64, format: &Format, japanese: bool) -> String {
    if !value.is_finite() {
        return "—".into();
    }
    let decimals = format.decimals();
    let number = |value: f64, least: usize, most: usize| {
        let (whole, fraction) = fixed(value, decimals.unwrap_or(least), decimals.unwrap_or(most));
        join(grouped(&whole), fraction)
    };
    let text = match (format.format, &format.currency) {
        (NumberStyle::Currency, Some(code)) => {
            let least = if WHOLE.contains(code.as_str()) { 0 } else { 2 };
            let symbol = SYMBOLS
                .iter()
                .find(|(known, ..)| known == code)
                .map(|(_, en, ja)| if japanese { *ja } else { *en })
                .unwrap_or(code);
            // A symbol that ends in a letter keeps its distance.
            let space = if symbol.ends_with(|c: char| c.is_ascii_alphabetic()) {
                "\u{a0}"
            } else {
                ""
            };
            format!("{symbol}{space}{}", number(value, least, 2))
        }
        (NumberStyle::Percent, _) => format!("{}%", number(value * 100., 0, 1)),
        _ => number(value, 0, 2),
    };
    match format.unit.as_deref().filter(|unit| !unit.is_empty()) {
        Some(unit) => format!("{}{text} {unit}", sign(value)),
        None => format!("{}{text}", sign(value)),
    }
}

/// Evenly spaced round numbers that cover `min` to `max`.
pub fn ticks(min: f64, max: f64, target: usize) -> Vec<f64> {
    if !min.is_finite() || !max.is_finite() {
        return vec![0., 1.];
    }
    if min == max {
        if min == 0. {
            return vec![0., 1.];
        }
        let pad = min.abs() * 0.5;
        return ticks(min - pad, max + pad, target);
    }
    let raw = (max - min) / (target.max(2) - 1) as f64;
    let magnitude = 10f64.powf(raw.log10().floor());
    let normal = raw / magnitude;
    let step = magnitude
        * [1., 2., 2.5, 5.]
            .into_iter()
            .find(|step| normal <= *step)
            .unwrap_or(10.);
    if !step.is_finite() || step <= 0. {
        return vec![min, max];
    }
    let (first, last) = ((min / step).floor() as i64, (max / step).ceil() as i64);
    (first..=last)
        // Twelve digits drop drift such as 0.30000000000000004.
        .map(|index| {
            let value = index as f64 * step;
            format!("{value:.11e}").parse().unwrap_or(value)
        })
        .collect()
}

/// A number the way JavaScript prints it (`12`, `0.5`), rounded to 12 digits.
pub fn bare(value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let value: f64 = format!("{value:.11e}").parse().unwrap_or(value);
    value.to_string()
}

#[cfg(test)]
mod tests {
    use super::{Format, NumberStyle, bare, compact_in, percent, plain, result_in, ticks};

    #[test]
    fn matches_intl() {
        assert_eq!(plain(1.005, 2), "1.01");
        assert_eq!(plain(0.125, 2), "0.13");
        assert_eq!(plain(1_234_567.891, 2), "1,234,567.89");
        assert_eq!(plain(-1200., 2), "-1,200");
        assert_eq!(percent(0.12345), "12.3%");
        assert_eq!(bare(0.1 + 0.2), "0.3");
    }

    #[test]
    fn compact_numbers() {
        for (value, en, ja) in [
            (0., "0", "0"),
            (0.25, "0.3", "0.3"),
            (950.25, "950.3", "950.3"),
            (1234., "1.2K", "1234"),
            (9999.96, "10K", "1万"),
            (15250., "15.3K", "1.5万"),
            (999_950., "1M", "100万"),
            (12_345_678., "12.3M", "1234.6万"),
            (1.5e9, "1.5B", "15億"),
            (2.5e12, "2.5T", "2.5兆"),
            (1.2345e16, "12,345T", "1.2京"),
            (-1500., "-1.5K", "-1500"),
        ] {
            assert_eq!(compact_in(value, false), en);
            assert_eq!(compact_in(value, true), ja);
        }
    }

    #[test]
    fn results() {
        let money = |code: &str| Format {
            format: NumberStyle::Currency,
            currency: Some(code.into()),
            ..Format::default()
        };
        assert_eq!(result_in(1234.5, &money("USD"), false), "$1,234.50");
        assert_eq!(result_in(-5., &money("USD"), true), "-$5.00");
        assert_eq!(result_in(1234.567, &money("JPY"), false), "¥1,234.57");
        assert_eq!(result_in(5000., &money("JPY"), true), "￥5,000");
        assert_eq!(result_in(1234.5, &money("CHF"), false), "CHF\u{a0}1,234.50");
        let months = Format {
            unit: Some("months".into()),
            decimals: Some(1.),
            ..Format::default()
        };
        assert_eq!(result_in(12., &months, false), "12.0 months");
        assert_eq!(result_in(f64::INFINITY, &months, false), "—");
    }

    #[test]
    fn axis_ticks() {
        assert_eq!(ticks(0., 97., 5), [0., 25., 50., 75., 100.]);
        assert_eq!(ticks(0., 0.35, 5), [0., 0.1, 0.2, 0.3, 0.4]);
        assert_eq!(ticks(-12., 30., 5), [-20., 0., 20., 40.]);
        assert_eq!(ticks(0., 0., 5), [0., 1.]);
    }
}

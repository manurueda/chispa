//! Numbers as people read them.

use crate::stats::Spread;

/// Three figures. Nobody should trust more of a timing.
pub(crate) fn three_figures(value: f64) -> String {
    let decimals = match value.abs() {
        0.0 => 0,
        value if value >= 100.0 => 0,
        value if value >= 10.0 => 1,
        value if value >= 1.0 => 2,
        value if value >= 0.1 => 3,
        _ => 4,
    };
    // The sum of nothing is -0, and nobody writes that.
    format!("{:.decimals$}", value + 0.0)
}

pub(crate) fn seconds(value: f64) -> String {
    format!("{} s", three_figures(value))
}

pub(crate) fn bytes(value: f64) -> String {
    let units = [(1e9, "GB"), (1e6, "MB"), (1e3, "kB"), (1.0, "B")];
    let (size, unit) = units.into_iter().find(|(size, _)| value.abs() >= *size).unwrap_or((1.0, "B"));
    format!("{} {unit}", three_figures(value / size))
}

/// The median, and the quartiles around it.
pub(crate) fn spread(spread: Spread) -> String {
    format!("{} ({} to {})", seconds(spread.median), seconds(spread.q1), seconds(spread.q3))
}

/// "0.92 times" what something else takes.
pub(crate) fn times(ratio: f64) -> String {
    format!("{ratio:.2} times")
}

/// "1 block", "3 blocks".
pub(crate) fn several(number: usize, what: &str) -> String {
    format!("{number} {what}{}", if number == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_figures_are_enough() {
        let said = [0.0, -0.0, 0.0017, 0.41234, 3.456, 12.34, 612.4].map(seconds);
        assert_eq!(said, ["0 s", "0 s", "0.0017 s", "0.412 s", "3.46 s", "12.3 s", "612 s"]);
        let said = [0.0, 512.0, 993_980_000.0, -51_539_607_552.0].map(bytes);
        assert_eq!(said, ["0 B", "512 B", "994 MB", "-51.5 GB"]);
    }

    #[test]
    fn one_is_not_several() {
        assert_eq!((several(1, "block"), several(3, "block")), ("1 block".into(), "3 blocks".into()));
    }
}

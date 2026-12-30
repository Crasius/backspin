//! Rates as a line is sold.

use backspin::prelude::*;
use backspin::words::Value;

/// A rate in Mbit/s with one decimal under 10 and none above ("4.2 Mbit/s", "38 Mbit/s").
#[must_use]
pub fn mbit(bits_per_second: u64) -> String {
    #[expect(clippy::cast_precision_loss, reason = "a line's rate, far below 2^52")]
    let megabits = bits_per_second as f64 / 1_000_000.0;
    let decimals = usize::from(megabits < 10.0);
    t!("rate.mbit", rate = Value::decimal(megabits, decimals))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_read_as_a_line_is_sold() {
        let rates = [4_240_000, 38_400_000, 1_000_000_000].map(mbit);
        assert_eq!(rates, ["4.2 Mbit/s", "38 Mbit/s", "1000 Mbit/s"]);
    }
}

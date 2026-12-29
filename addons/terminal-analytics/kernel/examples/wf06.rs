use analytics_kernel::{begin_series, ema, push_close, sma};

fn row(method: &str, values: &[Option<f64>], period: u32) -> Vec<Option<f64>> {
    assert!(begin_series(period));
    let mut result = Vec::new();
    for value in values {
        let output = value.and_then(|v| {
            let status = push_close(v);
            if status == 2 {
                None
            } else {
                Some(if method == "EMA" { ema() } else { sma() })
            }
        });
        match output {
            Some(v) => print!("{:016x} ", v.to_bits()),
            None => print!("none "),
        }
        result.push(output);
    }
    println!();
    result
}

fn main() {
    let original = [100., 100., 100., 104., 101.].map(Some);
    let corrected = [100., 100., 100., 100., 101.].map(Some);
    let first = row("EMA", &original, 3);
    row("SMA", &first, 2);
    row("SMA", &original, 3);
    row("EMA", &original, 2);
    row("EMA", &corrected, 3);
}

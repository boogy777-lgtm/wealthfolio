//! Native scalar results for exact comparison with the embedded Wasm payload.
use analytics_kernel::*;

fn main() {
    for period in [1, 2, 3, 5, 9, 20, 21, 50, 100, 200] {
        assert!(begin_series(period));
        for i in 0..512 {
            let close = 80.0 + f64::from((i * 73 + i * i) % 5007) / 100.0;
            let status = push_close(close);
            println!("row {period} {close} {status} {} {}", ema(), sma());
        }
    }
    for spot in [89., 90., 99., 100., 101., 104., 110., 120.] {
        for sign in [1, -1] {
            for quantity in [-1, 2, 4] {
                let value = option_pnl(spot, 100., 4., quantity, sign, 10.);
                println!("pnl {spot} {quantity} {sign} {value}");
            }
            println!("level {sign} {}", option_break_even(100., 4., sign));
        }
    }
    for capital in [0., 4000., 5000., 9999., 10000., 100000.] {
        println!("size {capital} {}", futures_size(capital));
    }
}

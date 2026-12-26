//! Print what the engine decides in a number of random sessions, to compare one
//! platform with another. `npm run lab:same` does that.

use roxmltree as _;

fn main() {
    let count = std::env::args().nth(1).and_then(|text| text.parse().ok());
    for number in 0..count.unwrap_or(300) {
        println!("{:016x}", xvp_core::engine::decisions(number));
    }
}

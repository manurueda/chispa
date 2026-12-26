//! Leaves in the program what rustc was not told about it, for `chispa doctor`.

fn main() {
    println!("cargo::rerun-if-changed=../../.cargo/config.toml");
    let told = std::env::var("CARGO_ENCODED_RUSTFLAGS").unwrap_or_default();
    let config = include_str!("../../.cargo/config.toml");
    let ours = config.lines().find_map(|it| it.strip_prefix("rustflags = [")).expect("the options are there");
    let left_out: Vec<_> = ours.split('"').skip(1).step_by(2).filter(|it| !told.contains(it)).collect();
    println!("cargo::rustc-env=CHISPA_LEFT_OUT={}", left_out.join(" "));
}

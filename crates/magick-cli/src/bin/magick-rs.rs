//! `magick-rs` binary; identical behavior and `magick: ` prefix as `magick`.

fn main() {
    std::process::exit(magick_cli::run());
}

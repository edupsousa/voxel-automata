//! Writes every sample configuration as a `.caconf` file.
//! Usage: `cargo run -p ca-script --example gen_samples -- samples`

use ca_script::samples;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir: PathBuf = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "samples".into())
        .into();
    std::fs::create_dir_all(&dir)?;
    for s in samples::all() {
        let path = dir.join(s.file_name);
        std::fs::write(&path, s.config.to_bytes()?)?;
        println!("{}  {}", path.display(), s.title);
    }
    Ok(())
}

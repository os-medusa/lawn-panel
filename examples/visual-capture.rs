#[path = "../src/visual_capture.rs"]
mod visual_capture;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output = std::env::args_os()
        .nth(1)
        .ok_or("Output directory required")?;
    visual_capture::run(output.into())
}

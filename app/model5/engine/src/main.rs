use keyboard_mask::{Processor, DELAY};
use std::{
    env,
    fs::File,
    io::{BufReader, BufWriter, Read, Write},
};
fn main() -> std::io::Result<()> {
    let args: Vec<_> = env::args_os().collect();
    assert!(args.len() >= 3, "program input.f32 output.f32 [--texture]");
    let texture = args.iter().any(|s| s == "--texture");
    let mut p = if args.iter().any(|s| s == "--personal") {
        let p = Processor::with_active_profile(texture);
        if !p.has_personal_profile() {
            return Err(std::io::Error::other("No active model"));
        }
        p
    } else {
        Processor::new(texture)
    };
    let f = File::open(&args[1])?;
    let len = f.metadata()?.len();
    assert_eq!(len % 4, 0);
    let mut input = BufReader::new(f);
    let mut output = BufWriter::new(File::create(&args[2])?);
    let mut b = [0; 4];
    for _ in 0..len / 4 {
        input.read_exact(&mut b)?;
        output.write_all(&p.process_sample(f32::from_le_bytes(b)).to_le_bytes())?;
    }
    for _ in 0..DELAY {
        output.write_all(&p.process_sample(0.).to_le_bytes())?;
    }
    output.flush()
}

//! Stream a reference 30 Hz RGBA clip on stdin. See tests/compare_passage.py.
use dq9_at::Engine;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Read},
    time::Instant,
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().collect();
    let mut engine = Engine::new(&fs::read(&args[1])?)?;
    let start = args[3].parse::<f64>()?;
    engine.execute(json!({"op":"survey","video":args[2]}))?;
    engine.execute(json!({"op":"passage_start","start":start,"anchor":args[4].parse::<f64>()?}))?;
    let mut input = io::stdin().lock();
    let mut frame = vec![0; 512 * 192 * 4];
    let begin = Instant::now();
    for i in 0.. {
        if let Err(e) = input.read_exact(&mut frame) {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                break;
            }
            return Err(e.into());
        }
        let row: Value =
            serde_json::from_str(&engine.passage_frame(start + i as f64 / 30., &frame)?)?;
        if row["ready"] == true {
            io::copy(&mut input, &mut io::sink())?;
            break;
        }
    }
    eprintln!("observations {:?}", begin.elapsed());
    let now = Instant::now();
    let result=engine.execute(json!({"op":"passage_solve","save_support":true,"measurements":true,"entry_window":[0,args[5].parse::<usize>()?-1]}))?;
    eprintln!("solve {:?}", now.elapsed());
    println!("{result}");
    Ok(())
}

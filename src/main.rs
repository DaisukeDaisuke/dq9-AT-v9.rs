use dq9_at::Engine;
use std::{
    env, fs,
    io::{self, BufRead},
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let path = args
        .next()
        .ok_or("usage: dq9-at ROM|- [request.json ...] (or JSON Lines on stdin)")?;
    let mut engine = if path == "-" {
        Engine::new(&[])?
    } else {
        Engine::new(&fs::read(path)?)?
    };
    if args.len() == 0 {
        for line in io::stdin().lock().lines() {
            println!("{}", engine.query(&line?)?)
        }
    } else {
        for p in args {
            println!("{}", engine.query(&fs::read_to_string(p)?)?)
        }
    }
    Ok(())
}

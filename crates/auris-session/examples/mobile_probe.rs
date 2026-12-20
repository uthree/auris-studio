//! Exercise the session a mobile frontend would drive, with optional live output.

use std::{error::Error, path::PathBuf};

#[path = "mobile_probe/check.rs"]
mod check;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let parent = PathBuf::from(args.next().ok_or("expected output directory [--play]")?);
    let play = match args.next().as_deref() {
        None => false,
        Some(flag) if flag == "--play" => true,
        _ => return Err("expected output directory [--play]".into()),
    };
    if args.next().is_some() {
        return Err("expected output directory [--play]".into());
    }
    println!("{}", check::run(&parent, play)?);
    Ok(())
}

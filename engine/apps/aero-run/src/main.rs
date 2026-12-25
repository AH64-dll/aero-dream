//! Runs a game from its folder.
use aero_app::{run, Setup};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match Setup::read(&args) {
        Ok(setup) => run(&setup, &|_| Ok(())),
        Err(why) => {
            eprintln!("{why}");
            2
        }
    };
    std::process::exit(code);
}

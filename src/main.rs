use clap::Parser;
use cluck::{driver, Cli};

fn main() {
    if !driver::compile(&Cli::parse()) {
        std::process::exit(1);
    }
}

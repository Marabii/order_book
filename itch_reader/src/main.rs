use anyhow::Result;
use clap::Parser;
use itch_reader::{book::BookManager, source::get_runner};

#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Args {
    #[arg(short, long)]
    source: String,
}

fn main() -> Result<()> {
    let args = Args::parse();

    let mut book_manager = BookManager::new();
    let mut runner = get_runner(&args.source);

    runner.run(args.source, &mut book_manager)?;

    Ok(())
}

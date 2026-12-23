use clap::Parser;

fn main() {
    if let Err(err) = md2pdf::run(md2pdf::Args::parse()) {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

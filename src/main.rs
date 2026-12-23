use clap::Parser;

fn main() {
    md2pdf::completion::answer();
    if let Err(err) = md2pdf::run(md2pdf::Args::parse()) {
        eprintln!("error: {}", md2pdf::printable(&format!("{err:#}")));
        std::process::exit(1);
    }
}

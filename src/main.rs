use clap::Parser;

fn main() {
    md2pdf::completion::answer();
    if let Err(err) = md2pdf::run(md2pdf::Args::parse()) {
        md2pdf::say(&format!("error: {err:#}"));
        std::process::exit(1);
    }
}

use clap::Parser;

fn main() -> anyhow::Result<()> {
    md2pdf::run(md2pdf::Args::parse())
}

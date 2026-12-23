use clap::Parser;

fn main() {
    let args = match md2pdf::Args::try_parse() {
        Ok(a) => a,
        Err(e) => {
            use clap::error::ErrorKind;
            match e.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
                    print!("{e}");
                    std::process::exit(0);
                }
                _ => {
                    eprintln!("md2pdf : {}", md2pdf::clap_error_fr(e));
                    eprintln!("Voir `md2pdf --help`.");
                    std::process::exit(2);
                }
            }
        }
    };
    if let Err(err) = md2pdf::run(args) {
        eprintln!("md2pdf : {err:#}");
        std::process::exit(1);
    }
}

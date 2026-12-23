//! Shell completion. The shell calls the program again at each request, so the
//! list of templates is always up to date.

use std::ffi::OsStr;

use anyhow::{Context, Result};
use clap::CommandFactory;
use clap_complete::engine::{CompletionCandidate, PathCompleter, ValueCompleter};
use clap_complete::env::{CompleteEnv, Shells};
use clap_complete::Shell;

use crate::{template, Args};

/// Variable set by the shell when it asks for candidates.
const VARIABLE: &str = "MD2PDF_COMPLETE";
const PROGRAM: &str = "md2pdf";

/// Answers the request of a shell, then exits. Does nothing in normal use.
pub fn answer() {
    CompleteEnv::with_factory(Args::command)
        .var(VARIABLE)
        .complete();
}

/// Script that sets up the completion in a shell.
pub fn script(shell: Shell) -> Result<Vec<u8>> {
    let shells = Shells::builtins();
    let completer = shells
        .completer(&shell.to_string())
        .with_context(|| format!("no completion for {shell}"))?;
    let mut script = Vec::new();
    completer.write_registration(VARIABLE, PROGRAM, PROGRAM, PROGRAM, &mut script)?;
    Ok(script)
}

/// Values of `--template`: names, or folders once a path is started.
pub fn templates(current: &OsStr) -> Vec<CompletionCandidate> {
    let text = current.to_string_lossy();
    if template::is_path(&text) {
        return PathCompleter::dir().complete(current);
    }
    template::available()
        .into_iter()
        .filter(|(name, _)| name.starts_with(&*text))
        .map(|(name, origin)| CompletionCandidate::new(name).help(Some(origin.into())))
        .collect()
}

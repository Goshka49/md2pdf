//! Converts again each time a file changes.

use crate::Args;
use anyhow::{bail, Result};

pub fn run(_args: &Args) -> Result<()> {
    bail!("--watch is not available yet")
}

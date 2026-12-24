//! Images of the web, only when the user asks for them.

use crate::meta::Metadata;
use crate::Args;

/// Settings key, read in the storage folder only.
pub const KEY: &str = "remote-images";

/// What can be downloaded: nothing by default.
#[derive(Debug, Clone, Default)]
pub struct Options {}

impl Options {
    /// Reads the command line, then the settings of the user.
    pub fn read(_args: &Args, user_config: &mut Metadata, _warnings: &mut Vec<String>) -> Self {
        user_config.remove(KEY);
        Self::default()
    }
}

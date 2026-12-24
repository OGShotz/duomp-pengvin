//! This build is brought up to date by hand: what Duomp fetches by itself is the Windows one.
use std::path::Path;

pub fn can(_: &Path) -> bool {
    false
}
pub fn said(_: &Path) -> Option<String> {
    None
}

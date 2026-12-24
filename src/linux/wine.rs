//! The join code also goes through files, for a desktop whose clipboard can't be reached.
use std::fs;
use std::path::Path;

const MINE: &str = "my-code.txt";
const THEIRS: &str = "friend-code.txt";

pub fn line() -> Option<String> {
    let is = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    Some(format!("linux: native, for Pengvin, desktop {}", is("XDG_CURRENT_DESKTOP").as_deref().unwrap_or("?")))
}

/// This isn't Windows' own program under Wine, so nothing has to be done around that.
pub fn on() -> bool {
    false
}
pub fn write(_: usize, _: &[u8]) -> bool {
    false
}

pub fn keep_code(dir: &Path, code: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let file = dir.join(MINE);
    let done = fs::write(&file, code).is_ok();
    // Whoever has the code can join.
    let _ = fs::set_permissions(&file, fs::Permissions::from_mode(0o600));
    done
}

pub fn friends_code(dir: &Path) -> Option<String> {
    fs::read_to_string(dir.join(THEIRS)).ok().filter(|c| crate::link::parse_code(c).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_goes_through_the_files_and_nonsense_does_not() {
        let dir = std::env::temp_dir().join(format!("duomp-linux-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(friends_code(&dir).is_none());
        assert!(keep_code(&dir, "a code") && fs::read_to_string(dir.join(MINE)).unwrap() == "a code");
        fs::write(dir.join(THEIRS), "no code at all").unwrap();
        assert!(friends_code(&dir).is_none());
        assert!(!keep_code(&dir.join("not there"), "a code"));
        let _ = fs::remove_dir_all(&dir);
    }
}

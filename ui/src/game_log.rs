//! Bounded preview for the currently running game, independent of the launcher history.
use std::path::Path;

pub(crate) fn tail(directory: &Path) -> Option<String> {
    if !directory.is_absolute() {
        return None;
    }
    let game = directory.canonicalize().ok()?;
    let file = game.join("logs/latest.log");
    if file.canonicalize().ok()? != file || !file.is_file() {
        return None;
    }
    bamboo_ui_launch::history::read_excerpt(&file, 16 * 1024, false)
        .ok()
        .filter(|text| !text.is_empty())
}

#[derive(Default)]
pub(crate) struct Preview {
    generation: u64,
    pub(crate) text: Option<String>,
}

impl Preview {
    pub(crate) fn begin(&mut self, loading: &str) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.text = Some(loading.to_owned());
        self.generation
    }

    pub(crate) fn complete(&mut self, generation: u64, text: String) -> bool {
        if self.generation != generation || self.text.is_none() {
            return false;
        }
        self.text = Some(text);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn closing_or_reopening_ignores_an_old_read() {
        let mut preview = Preview::default();
        let first = preview.begin("loading");
        preview.text.take();
        assert!(!preview.complete(first, "stale".into()));
        let second = preview.begin("loading");
        assert!(preview.complete(second, "new".into()));
        assert!(!preview.complete(first, "old".into()));
        assert_eq!(preview.text.as_deref(), Some("new"));
    }

    #[test]
    fn excerpt_is_bounded_and_drops_a_partial_first_line() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(tail(root).is_none());
        let file = root.join("logs/latest.log");
        fs::create_dir(root.join("logs")).unwrap();
        fs::write(&file, []).unwrap();
        assert!(tail(root).is_none());
        fs::write(&file, "a".repeat(18_000)).unwrap();
        assert_eq!(tail(root).unwrap().len(), 16 * 1024);
        fs::write(&file, format!("{}\nlatest\n", "x".repeat(18_000))).unwrap();
        assert_eq!(tail(root).as_deref(), Some("latest\n"));
        fs::write(&file, [0xff, b'y']).unwrap();
        assert_eq!(tail(root).as_deref(), Some("�y"));
        assert!(tail(Path::new("")).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn neither_the_log_nor_its_directory_may_be_a_link() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let file = other.path().join("latest.log");
        fs::write(&file, "private").unwrap();
        let logs = root.path().join("logs");
        symlink(other.path(), &logs).unwrap();
        assert!(tail(root.path()).is_none());
        fs::remove_file(&logs).unwrap();
        fs::create_dir(&logs).unwrap();
        symlink(&file, logs.join("latest.log")).unwrap();
        assert!(tail(root.path()).is_none());
    }
}

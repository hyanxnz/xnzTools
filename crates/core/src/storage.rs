//! Small JSON files, written atomically.

use crate::error::Result;
use serde::{Serialize, de::DeserializeOwned};
use std::io::Write;
use std::path::Path;

/// Reads `path`, or returns the default when it does not exist. A file that no longer parses is set
/// aside as `<name>.corrupt` rather than overwritten, so the user can still recover it.
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(bytes) = std::fs::read(path) else { return T::default() };
    serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        let _ = std::fs::rename(path, path.with_extension("json.corrupt"));
        T::default()
    })
}

/// Writes to a sibling temporary file and renames it over `path`: readers see the old or the new
/// content, never half of it.
pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&serde_json::to_vec_pretty(value)?)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_sets_corrupt_files_aside() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sub/s.json");
        save(&p, &vec![1, 2]).unwrap();
        assert_eq!(load::<Vec<i32>>(&p), [1, 2]);
        std::fs::write(&p, "{oops").unwrap();
        assert!(load::<Vec<i32>>(&p).is_empty());
        assert!(p.with_extension("json.corrupt").exists());
    }
}

use std::path::{Path, PathBuf};

/// Where the app keeps its own files. The portable build points this next to the executable.
#[derive(Debug, Clone)]
pub struct Env {
    pub data_dir: PathBuf,
    pub portable: bool,
    /// Nothing may be written outside `data_dir`: the portable build, or a folder chosen by hand.
    pub contained: bool,
}

impl Env {
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { data_dir: dir.into(), portable: false, contained: false }
    }

    /// Portable when a `portable.txt` sits beside the executable; `XNZ_DATA_DIR` overrides both.
    pub fn detect() -> Self {
        if let Some(dir) = std::env::var_os("XNZ_DATA_DIR").filter(|d| !d.is_empty()) {
            return Self { contained: true, ..Self::at(dir) };
        }
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        if let Some(dir) = exe_dir.filter(|d| d.join("portable.txt").is_file()) {
            return Self { data_dir: dir.join("data"), portable: true, contained: true };
        }
        let base = dirs::config_dir().unwrap_or_else(std::env::temp_dir);
        Self::at(base.join("xnzTools"))
    }

    pub fn components_dir(&self) -> PathBuf {
        self.data_dir.join("components")
    }
}

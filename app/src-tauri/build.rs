// Copies the word lists from /wordlists into the ui folder so they get baked
// into the exe. The repo keeps a single copy; the ui copies are git-ignored.
use std::{fs, path::Path};

fn main() {
    let src = Path::new("../../wordlists");
    for entry in fs::read_dir(src).expect("wordlists folder is missing").flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "tsv") {
            fs::copy(&path, Path::new("../ui").join(entry.file_name())).expect("couldn't copy a word list");
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    tauri_build::build()
}

//! peek in WSL: the Windows clipboard and settings through one long-lived `powershell.exe` (`host`), shared as
//! `Arc<Mutex<Host>>` by `clipboard::WinClipboard` and `system::WinSystem`, and the Windows browser
//! (`opener::WslOpener`). Like every adapter they import only `base`; the composition root reads the environment
//! (`$PEEK_WSL_POWERSHELL`, `PATH`) and hands it in. They compile on every OS: what they run (`powershell.exe`,
//! `wslpath`, `wslview`, `explorer.exe`) exists only in WSL, where they are chosen.
pub mod clipboard;
pub mod host;
pub mod opener;
pub mod system;

use std::path::Path;
use std::process::{Command, Stdio};

/// `path` as Windows names it, through `wslpath -w` (`wslpath`'s words, then `-w` and the path); or why not.
pub fn windows_path(wslpath: &[String], path: &Path) -> Result<String, String> {
    let (program, words) = wslpath.split_first().ok_or("no wslpath command")?;
    let out = Command::new(program)
        .args(words)
        .arg("-w")
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{program} -w {} failed: {} {}", path.display(), out.status, why.trim()));
    }
    let windows = String::from_utf8_lossy(&out.stdout).trim_end_matches(['\r', '\n']).to_string();
    if windows.is_empty() {
        return Err(format!("{program} -w {} gave no path", path.display()));
    }
    Ok(windows)
}

/// The `wslpath` command in WSL.
pub fn wslpath() -> Vec<String> {
    vec!["wslpath".to_string()]
}

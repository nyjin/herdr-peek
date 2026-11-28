//! Where the user sits (spec "Access"): at this machine's desktop or console, in WSL on Windows, or over SSH.
//! Detection is pure: the composition module reads the environment into `EnvFacts` once, at start, and asks here.
//! What an access can do is which implementations the composition module gives it; features never ask.

/// The OS peek was built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Linux,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// At this machine's desktop.
    Local,
    /// Linux at this machine without a display: a console, a container.
    Console,
    /// Linux in WSL, the user at the Windows desktop.
    Wsl,
    /// Over SSH: the user's clipboard and browser are on another machine.
    Ssh,
}

/// The environment's facts that decide the access.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnvFacts {
    /// `WSL_DISTRO_NAME` is set.
    pub wsl_distro: bool,
    /// `WSL_INTEROP` is set.
    pub wsl_interop: bool,
    /// `/run/WSL` exists.
    pub run_wsl: bool,
    /// `/proc/sys/fs/binfmt_misc/WSLInterop` exists.
    pub binfmt_wsl: bool,
    /// The kernel release (`/proc/sys/kernel/osrelease`); empty where there is none.
    pub kernel_release: String,
    /// `SSH_CONNECTION` or `SSH_TTY` is set.
    pub ssh: bool,
    /// `DISPLAY` or `WAYLAND_DISPLAY` is set.
    pub display: bool,
    /// `PEEK_ACCESS`, which overrides detection (for tests and corner cases).
    pub forced: Option<String>,
}

/// The access on `os` with the facts `f`:
/// - `PEEK_ACCESS` wins when it names an access (`local`, `console`, `wsl` or `ssh`), on every OS;
/// - a Mac is always `Local` (a remote Mac is a non-goal);
/// - on Linux SSH wins over WSL, since the user is not at that Windows machine;
/// - WSL is any of herdr's WSL markers, or "microsoft" in the kernel release;
/// - otherwise a display makes it `Local`, and none `Console`.
pub fn detect(os: Os, f: &EnvFacts) -> Access {
    if let Some(forced) = f.forced.as_deref().and_then(named) {
        return forced;
    }
    if os == Os::Mac {
        return Access::Local;
    }
    let wsl = f.wsl_distro
        || f.wsl_interop
        || f.run_wsl
        || f.binfmt_wsl
        || f.kernel_release.to_ascii_lowercase().contains("microsoft");
    if f.ssh {
        Access::Ssh
    } else if wsl {
        Access::Wsl
    } else if f.display {
        Access::Local
    } else {
        Access::Console
    }
}

/// The access a `PEEK_ACCESS` value names, if any.
fn named(value: &str) -> Option<Access> {
    match value.trim().to_ascii_lowercase().as_str() {
        "local" => Some(Access::Local),
        "console" => Some(Access::Console),
        "wsl" => Some(Access::Wsl),
        "ssh" => Some(Access::Ssh),
        _ => None,
    }
}

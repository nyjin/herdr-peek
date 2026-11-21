//! `peek auth github`: a GitHub token, read from stdin, saved in the token store.
use crate::base::platform::TokenStore;
use crate::unix::tty::read_secret;
use std::io;

/// `peek auth github`: the token comes from stdin.
pub fn run_auth(args: &[String], tokens: &dyn TokenStore) -> io::Result<()> {
    let usage = || io::Error::new(io::ErrorKind::InvalidInput, "Usage: peek auth github");
    let missing = || io::Error::new(io::ErrorKind::InvalidInput, "nothing was entered; nothing was saved");
    match args {
        [service] if service == "github" => {
            let token = read_secret("GitHub token with read access to the repositories: ")?;
            if token.is_empty() {
                return Err(missing());
            }
            tokens.set("github", &token)?;
            eprintln!("Saved the GitHub token.");
        }
        _ => return Err(usage()),
    }
    Ok(())
}

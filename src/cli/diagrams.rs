//! `peek diagrams`: turn diagram renderers on and off. With no option, the settings screen at its Diagrams section
//! (`cli::settings`) on this terminal; `--open` opens it in a herdr popup; `--install <id>…` downloads each renderer
//! with its progress drawn, `--remove <id>…` removes them. The store is `services::renderers`'.
use crate::services::herdr;
use crate::services::renderers::{self, renderer, Kind, Progress};
use std::io;
use std::path::Path;

/// The kinds `names` name (`Kind::id`), or the first name that is none.
pub fn kinds(names: &[String]) -> Result<Vec<Kind>, String> {
    names.iter().map(|n| Kind::from_id(n).ok_or_else(|| n.clone())).collect()
}

/// `peek diagrams --install <kinds>`: each downloaded in turn; the first failure stops it, naming the renderer.
pub fn install(kinds: &[Kind]) -> io::Result<()> {
    let cache = renderers::cache_from_env();
    let cdn = renderers::cdn();
    for &kind in kinds {
        install_drawn(&cache, kind, &cdn)
            .map_err(|e| io::Error::new(e.kind(), format!("{} renderer: {e}", kind.label())))?;
    }
    Ok(())
}

/// `peek diagrams --remove <kinds>`.
pub fn remove(kinds: &[Kind]) -> io::Result<()> {
    let cache = renderers::cache_from_env();
    for &kind in kinds {
        renderers::remove(&cache, kind)?;
        eprintln!("peek: {} renderer removed", kind.label());
    }
    Ok(())
}

/// One renderer installed with its progress drawn on stderr, as Chrome's download is.
pub fn install_drawn(cache: &Path, kind: Kind, cdn: &str) -> io::Result<()> {
    use indicatif::{ProgressBar, ProgressStyle};
    let r = renderer(kind);
    let bar = ProgressBar::new(r.bytes());
    let template = "  [{bar:28}] {percent:>3}%  {binary_bytes}/{binary_total_bytes}  {binary_bytes_per_sec}";
    if let Ok(style) = ProgressStyle::with_template(template) {
        bar.set_style(style.progress_chars("\u{2588}\u{2588}\u{2591}"));
    }
    eprintln!("peek: downloading the {} renderer {} \u{b7} {}", kind.label(), r.version, indicatif::BinaryBytes(r.bytes()));
    let result = renderers::install(cache, r, cdn, &mut |p| match p {
        Progress::Waiting => bar.println("  another peek is downloading; waiting\u{2026}"),
        Progress::Downloaded(n) => bar.set_position(n),
        Progress::File { .. } | Progress::Done(_) => {}
    });
    bar.finish_and_clear();
    if result.is_ok() {
        eprintln!("  done");
    }
    result
}

/// `peek diagrams --open`, the herdr action: the settings screen at its Diagrams section in a popup over the current
/// tab; an older herdr that knows no popup gets it as an overlay.
pub fn open() -> io::Result<()> {
    herdr::open_diagrams()
}

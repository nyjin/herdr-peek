//! What kind of file a path names, by its name and extension, and whether a file is binary.
//!
//! Source and plain text are told apart by whether syntect has a syntax for the file, so the syntax set lives here
//! and `page` highlights with the same one.
use crate::services::renderers::Kind;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;
use syntect::parsing::{SyntaxReference, SyntaxSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Markdown,
    Source,
    Image,
    Svg,
    Html,
    Text,
    /// A diagram file of its own (`.mmd`, `.dot`, `.d2`): drawn by its renderer, the whole file one block.
    Diagram(Kind),
}

/// How much of a file is read to tell text from binary.
const SNIFF: usize = 8 * 1024;

pub(crate) static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);

fn lower_ext(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// syntect's syntax for a file, matched by file name (`Makefile`) then extension; none for plain text.
pub(crate) fn syntax_for(path: &Path) -> Option<&'static SyntaxReference> {
    let name = path.file_name()?.to_str()?;
    let ext = path.extension().and_then(|e| e.to_str());
    SYNTAXES
        .find_syntax_by_extension(name)
        .or_else(|| ext.and_then(|e| SYNTAXES.find_syntax_by_extension(e)))
        .filter(|s| s.name != "Plain Text")
}

pub fn kind_of(path: &Path) -> FileKind {
    match lower_ext(path).as_str() {
        "md" | "markdown" | "mdown" | "mkd" | "mkdn" => FileKind::Markdown,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" | "avif" | "heic" => FileKind::Image,
        "svg" => FileKind::Svg,
        "html" | "htm" | "xhtml" => FileKind::Html,
        "mmd" | "mermaid" => FileKind::Diagram(Kind::Mermaid),
        "dot" | "gv" => FileKind::Diagram(Kind::Graphviz),
        "d2" => FileKind::Diagram(Kind::D2),
        _ if syntax_for(path).is_some() => FileKind::Source,
        _ => FileKind::Text,
    }
}

/// A file that is not an image and has a NUL byte in its first 8 KiB.
pub fn is_binary(path: &Path) -> bool {
    if matches!(kind_of(path), FileKind::Image | FileKind::Svg) {
        return false;
    }
    let Ok(file) = File::open(path) else { return false };
    let mut head = Vec::with_capacity(SNIFF);
    file.take(SNIFF as u64).read_to_end(&mut head).is_ok() && head.contains(&0)
}

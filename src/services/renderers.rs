//! The diagram renderers (spec "The renderer table", "Storage", "Updates"): each library's pinned files, and the
//! store that keeps them in `<cache>/<id>/<version>/`.
//!
//! The table is the only place a version appears. A renderer's state is read from its folders, with no settings file
//! beside them: no folder is not ticked (`Off`), a folder that is not the pinned version complete is ticked but not
//! ready (`Pending`), and the pinned version's folder is `Ready`. A lock file (`<cache>/.lock`) covers each download,
//! removal and prune. A download lands in a temporary folder, each file checked against its sha256 as it arrives, and
//! is renamed into place, so a half-written version is never seen. A version a viewer holds (`hold`) is not pruned.
//! Every change touches the stamp (`<cache>/changed`), which open viewers follow.
use crate::base::fetch;
use crate::base::fsutil::lock_folder_saying;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// A diagram format, and so its renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Mermaid,
    Graphviz,
    D2,
    Math,
}

impl Kind {
    /// Every kind, in the table's order (the settings screen's rows).
    pub const ALL: [Kind; 4] = [Kind::Mermaid, Kind::Graphviz, Kind::D2, Kind::Math];

    /// The renderer's id: its folder in the cache, its name on the command line and in the page.
    pub fn id(self) -> &'static str {
        match self {
            Kind::Mermaid => "mermaid",
            Kind::Graphviz => "graphviz",
            Kind::D2 => "d2",
            Kind::Math => "math",
        }
    }

    /// The format's name as people read it.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Mermaid => "Mermaid",
            Kind::Graphviz => "Graphviz",
            Kind::D2 => "D2",
            Kind::Math => "Math",
        }
    }

    /// The kind named by its id.
    pub fn from_id(id: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.id() == id)
    }

    /// The kind a fenced block's info string names, by its first word (`mermaid title="x"` is Mermaid).
    pub fn for_fence(info: &str) -> Option<Kind> {
        let lang = info.split(|c: char| c.is_whitespace() || c == ',' || c == '{').next().unwrap_or("");
        match lang.to_ascii_lowercase().as_str() {
            "mermaid" => Some(Kind::Mermaid),
            "dot" | "graphviz" => Some(Kind::Graphviz),
            "d2" => Some(Kind::D2),
            "math" => Some(Kind::Math),
            _ => None,
        }
    }

    /// Whether the renderer compiles WebAssembly, so its page needs `'wasm-unsafe-eval'`.
    pub fn wasm(self) -> bool {
        matches!(self, Kind::Graphviz | Kind::D2)
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// One pinned file of a renderer.
#[derive(Debug)]
pub struct LibFile {
    /// Its path after the CDN root: `<package>@<version>/<file>`.
    pub npm: &'static str,
    /// Its path inside the version's folder.
    pub local: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

/// A renderer: its kind, pinned version and files.
#[derive(Debug)]
pub struct Renderer {
    pub kind: Kind,
    pub version: &'static str,
    pub files: &'static [LibFile],
}

impl Renderer {
    /// The download's size in bytes.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.bytes).sum()
    }
}

/// The CDN the files come from: jsDelivr's npm mirror.
pub const CDN: &str = "https://cdn.jsdelivr.net/npm/";

/// The CDN to use: `$PEEK_RENDERERS_CDN` when set and not empty (tests), else `CDN`.
pub fn cdn() -> String {
    std::env::var("PEEK_RENDERERS_CDN").ok().filter(|c| !c.is_empty()).unwrap_or_else(|| CDN.to_string())
}

macro_rules! file {
    ($npm:expr, $local:expr, $sha:expr, $bytes:expr) => {
        LibFile { npm: $npm, local: $local, sha256: $sha, bytes: $bytes }
    };
}

macro_rules! katex_font {
    ($name:literal, $sha:literal, $bytes:literal) => {
        file!(
            concat!("katex@0.19.1/dist/fonts/", $name, ".woff2"),
            concat!("fonts/", $name, ".woff2"),
            $sha,
            $bytes
        )
    };
}

static MERMAID: Renderer = Renderer {
    kind: Kind::Mermaid,
    version: "12.4.0",
    files: &[file!(
        "mermaid@12.4.0/dist/mermaid.min.js",
        "mermaid.min.js",
        "c0891e4c0413d0710ad193b431d8cbbe9d031636e51c467d11daa4721ba22094",
        5756654
    )],
};

static GRAPHVIZ: Renderer = Renderer {
    kind: Kind::Graphviz,
    version: "3.31.0",
    files: &[file!(
        "@viz-js/viz@3.31.0/dist/viz-global.js",
        "viz-global.js",
        "c9e0b310f9883910e01c66054b48b7ff4be3d8695141116635e72b0af152692e",
        1329882
    )],
};

static D2: Renderer = Renderer {
    kind: Kind::D2,
    version: "0.2.0",
    files: &[
        file!(
            "@d2lang/d2@0.2.0/dist/browser/index.js",
            "index.js",
            "526cd232373571cd97f47bdc58351e52104dc08f710e5a87655cc80a983124af",
            4971752
        ),
        file!(
            "@d2lang/d2@0.2.0/dist/browser/worker.js",
            "worker.js",
            "7544b2d2bac1b6987c03f6ef101510a49d8162a573e9e6e003c8a4c189b775fd",
            171154
        ),
    ],
};

static MATH: Renderer = Renderer {
    kind: Kind::Math,
    version: "0.19.1",
    files: &[
        file!(
            "katex@0.19.1/dist/katex.min.js",
            "katex.min.js",
            "fa140498b8cfc8302cbe5e7cb1bdbc1f952bc38b3fa258ede09e73edbf9a74bc",
            273081
        ),
        file!(
            "katex@0.19.1/dist/katex.min.css",
            "katex.min.css",
            "00e0b094171b07f58422075f469b4feac2b2f7bce1aeec943c08da4d697f4dcf",
            24793
        ),
        katex_font!("KaTeX_AMS-Regular", "0cdd387c9590a1a9f9794560022dbb59654a7d86f187aa0c81495ad42d3a7308", 28076),
        katex_font!("KaTeX_Caligraphic-Bold", "de7701e42cf1f4cf0b766c03fb27977207eee2f4fd5d76fa82188406da43ea4c", 6912),
        katex_font!(
            "KaTeX_Caligraphic-Regular",
            "5d53e70ad607c2352162dec9e0923fb54ecdafaccbf604cd8dcf7d00facb989b",
            6908
        ),
        katex_font!("KaTeX_Fraktur-Bold", "74444efd593c005e3f4573b44524704c0af0a937fe911cca9e94068d0d140d3f", 11348),
        katex_font!("KaTeX_Fraktur-Regular", "51814d270d06ff0255dba0799994fa4d8c84d11f09951d47595f4abb1f3602dc", 11316),
        katex_font!("KaTeX_Main-Bold", "0f60d1b897938ec918c8ce073092411baf9438f6739465693ff18b0f9d20b021", 25324),
        katex_font!("KaTeX_Main-BoldItalic", "99cd42a3c072d918f2f44984a807cf7aa16e13545fd0875fc07c6c65f99e715b", 16780),
        katex_font!("KaTeX_Main-Italic", "97479ca6cce906abc961ecac96faa5f9ca2e61b8e7670d475826bcdee9a7c267", 16988),
        katex_font!("KaTeX_Main-Regular", "c2342cd8b869e01752a9321dc17213fc40d4d04c79688c1d43f2cf316abd7866", 26272),
        katex_font!("KaTeX_Math-BoldItalic", "dc47344dbb6cb5b655c8460d561f4df5f501b90c804ad3c6cec65fe322351ab1", 16400),
        katex_font!("KaTeX_Math-Italic", "7af58c5ec8f132a2ddde9027c6d7814decce4d3b822a11192a42a20e2e973264", 16440),
        katex_font!("KaTeX_SansSerif-Bold", "e99ae51144bf1232efcc1bfe5add36262c6866b0faab24fa75740e1b98577a62", 12216),
        katex_font!("KaTeX_SansSerif-Italic", "00b26ac825e2095056396e0553b8ac26d3f8ad158c3826e28b4c45b385c4714a", 12028),
        katex_font!(
            "KaTeX_SansSerif-Regular",
            "68e8c73ef42afd3ccec58bf0fba302cce448938e7fc020a5e31f8a952eee1342",
            10344
        ),
        katex_font!("KaTeX_Script-Regular", "036d4e95149b69ff9bcc0cd55771efeb25ffa3947293e69acd78d5ac328c684b", 9644),
        katex_font!("KaTeX_Size1-Regular", "6b47c40166b6dbe21a5dfca7718413f2147fd2399be1ba605d8ad39cedf25dfe", 5468),
        katex_font!("KaTeX_Size2-Regular", "d04c54219f9eaec6d4d4fd42dfb28785975a4794d6b2fc71e566b9cd6db842dd", 5208),
        katex_font!("KaTeX_Size3-Regular", "73d591271b1604960cb10bb90fee021670af7297017e0e98480b332d11f51995", 3624),
        katex_font!("KaTeX_Size4-Regular", "a4af7d414440a1c1790825cfb700cf9cf43b0f2c4b04f0ebc523011ad9853ec0", 4928),
        katex_font!(
            "KaTeX_Typewriter-Regular",
            "71d517d67827787cfabdf186914cc3358eda539e37931941f2b2fd4a21f68c0b",
            13568
        ),
    ],
};

/// The pinned renderer of `kind`.
pub fn renderer(kind: Kind) -> &'static Renderer {
    match kind {
        Kind::Mermaid => &MERMAID,
        Kind::Graphviz => &GRAPHVIZ,
        Kind::D2 => &D2,
        Kind::Math => &MATH,
    }
}

/// The renderer cache: `$XDG_CACHE_HOME/peek/renderers` when that is set and not empty, else
/// `~/.cache/peek/renderers`.
pub fn cache_dir(xdg_cache_home: Option<&Path>, home: &Path) -> PathBuf {
    match xdg_cache_home.filter(|d| !d.as_os_str().is_empty()) {
        Some(dir) => dir.join("peek/renderers"),
        None => home.join(".cache/peek/renderers"),
    }
}

/// This process's renderer cache, from its environment.
pub fn cache_from_env() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    cache_dir(var("XDG_CACHE_HOME").as_deref(), &var("HOME").unwrap_or_default())
}

/// A renderer's state, read from its folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Not ticked: no version folder.
    Off,
    /// Ticked, not ready: a version folder, but not the pinned one complete (an update is due).
    Pending,
    /// The pinned version's folder holds every file.
    Ready,
}

/// Dotted numbers: what a version, and so a version's folder, is named.
fn is_version(name: &str) -> bool {
    name.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// The version folders of `id` in `cache`, by name.
fn versions(cache: &Path, id: &str) -> Vec<String> {
    let Ok(dir) = fs::read_dir(cache.join(id)) else { return Vec::new() };
    dir.filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| is_version(n))
        .collect()
}

/// `r`'s state in `cache`.
pub fn state(cache: &Path, r: &Renderer) -> State {
    let id = r.kind.id();
    let dir = cache.join(id).join(r.version);
    if dir.is_dir() && r.files.iter().all(|f| dir.join(f.local).is_file()) {
        return State::Ready;
    }
    if versions(cache, id).is_empty() {
        State::Off
    } else {
        State::Pending
    }
}

/// Every pinned renderer's state, read at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct States(pub [State; 4]);

impl States {
    /// Every renderer `Off`: a page built without a cache.
    pub const OFF: States = States([State::Off; 4]);

    pub fn read(cache: &Path) -> States {
        States(Kind::ALL.map(|k| state(cache, renderer(k))))
    }

    pub fn get(&self, kind: Kind) -> State {
        self.0[kind.index()]
    }
}

/// What an install reports, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Another process holds the cache's lock (it is downloading): this one waits for it.
    Waiting,
    /// The next file, and its size.
    File { local: String, bytes: u64 },
    /// The bytes of the renderer downloaded so far.
    Downloaded(u64),
    Done(Kind),
}

/// The change stamp, touched after every install, update and removal.
pub fn stamp(cache: &Path) -> PathBuf {
    cache.join("changed")
}

fn touch_stamp(cache: &Path) -> io::Result<()> {
    File::create(stamp(cache))?.set_modified(std::time::SystemTime::now())
}

/// Where the last failed automatic update of `kind` says why.
fn error_file(cache: &Path, kind: Kind) -> PathBuf {
    cache.join(kind.id()).join("last-error")
}

/// Why the last automatic update of `kind` failed, when it did and nothing has been installed since.
pub fn last_error(cache: &Path, kind: Kind) -> Option<String> {
    fs::read_to_string(error_file(cache, kind)).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Download `r`'s files from `cdn` into `cache`, each checked against its sha256, and put them in place as
/// `<id>/<version>/`; older versions of the id that no viewer holds go, and the stamp is touched. A failure leaves
/// the cache as it was.
pub fn install(cache: &Path, r: &Renderer, cdn: &str, on_progress: &mut dyn FnMut(Progress)) -> io::Result<()> {
    let _lock = lock_folder_saying(cache, &mut || on_progress(Progress::Waiting))?;
    install_locked(cache, r, cdn, on_progress)
}

fn install_locked(cache: &Path, r: &Renderer, cdn: &str, on_progress: &mut dyn FnMut(Progress)) -> io::Result<()> {
    if !cdn.starts_with("https://") && !fetch::loopback(cdn) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("the CDN {cdn} is not https")));
    }
    // what an interrupted download left (a popup closed meanwhile): nobody else downloads while the lock is held
    for entry in fs::read_dir(cache)?.filter_map(|e| e.ok()) {
        if entry.file_name().to_string_lossy().starts_with(".download-") {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    let id = r.kind.id();
    let tmp = cache.join(format!(".download-{id}-{}", std::process::id()));
    fs::create_dir_all(&tmp)?;
    let result = download_all(&tmp, r, cdn, on_progress).and_then(|()| {
        let target = cache.join(id).join(r.version);
        fs::create_dir_all(cache.join(id))?;
        let _ = fs::remove_dir_all(&target);
        fs::rename(&tmp, &target)
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp);
        // an id folder this install made, holding nothing but what it made
        let _ = fs::remove_dir(cache.join(id));
        return result;
    }
    prune(cache, r);
    let _ = fs::remove_file(error_file(cache, r.kind));
    touch_stamp(cache)?;
    on_progress(Progress::Done(r.kind));
    Ok(())
}

fn download_all(tmp: &Path, r: &Renderer, cdn: &str, on_progress: &mut dyn FnMut(Progress)) -> io::Result<()> {
    let root = if cdn.ends_with('/') { cdn.to_string() } else { format!("{cdn}/") };
    let mut total = 0u64;
    for f in r.files {
        on_progress(Progress::File { local: f.local.to_string(), bytes: f.bytes });
        let url = format!("{root}{}", f.npm);
        let fail = |what: String| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {what}", f.local));
        let response = fetch::agent(&url).get(&url).call().map_err(|e| fail(e.to_string()))?;
        let path = tmp.join(f.local);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut out = File::create(&path)?;
        let mut reader = response.into_reader().take(f.bytes + 1);
        let (mut buf, mut got, mut hash) = (vec![0u8; 256 * 1024], 0u64, Sha256::new());
        loop {
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(fail(e.to_string())),
            };
            out.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
            got += n as u64;
            on_progress(Progress::Downloaded(total + got));
        }
        out.flush()?;
        let sum = format!("{:x}", hash.finalize());
        if got != f.bytes || sum != f.sha256 {
            return Err(fail(format!("got {got} bytes with sha256 {sum}, expected {} with {}", f.bytes, f.sha256)));
        }
        total += got;
    }
    Ok(())
}

/// Versions of `r`'s id other than its pinned one, removed unless a viewer holds them.
fn prune(cache: &Path, r: &Renderer) {
    for v in versions(cache, r.kind.id()).into_iter().filter(|v| v != r.version) {
        let dir = cache.join(r.kind.id()).join(&v);
        let in_use = File::create(dir.join(".in-use")).map(|f| f.try_lock().is_err()).unwrap_or(false);
        if !in_use {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Untick `kind`: every version folder of it goes, and the stamp is touched.
pub fn remove(cache: &Path, kind: Kind) -> io::Result<()> {
    let _lock = lock_folder_saying(cache, &mut || {})?;
    match fs::remove_dir_all(cache.join(kind.id())) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    touch_stamp(cache)
}

/// The automatic update: every pinned renderer that is ticked but not ready is installed. Each result, for the log;
/// a failure is remembered for the settings screen (`last_error`).
pub fn update_ticked(cache: &Path, cdn: &str) -> Vec<(Kind, io::Result<()>)> {
    let table: Vec<&'static Renderer> = Kind::ALL.into_iter().map(renderer).collect();
    update_ticked_with(cache, cdn, &table)
}

/// `update_ticked` over the renderers `table` (tests).
pub fn update_ticked_with(cache: &Path, cdn: &str, table: &[&Renderer]) -> Vec<(Kind, io::Result<()>)> {
    let mut out = Vec::new();
    for r in table {
        if state(cache, r) != State::Pending {
            continue;
        }
        let result = lock_folder_saying(cache, &mut || {}).and_then(|_lock| {
            // another process may have installed it meanwhile
            if state(cache, r) != State::Pending {
                return Ok(());
            }
            install_locked(cache, r, cdn, &mut |_| {})
        });
        if let Err(e) = &result {
            let _ = fs::write(error_file(cache, r.kind), e.to_string());
        }
        out.push((r.kind, result));
    }
    out
}

/// Mark `r`'s pinned version as in use for as long as the returned file is open: no prune removes it. `None` when
/// that version is not there.
pub fn hold(cache: &Path, r: &Renderer) -> Option<File> {
    let dir = cache.join(r.kind.id()).join(r.version);
    if !dir.is_dir() {
        return None;
    }
    let file = File::create(dir.join(".in-use")).ok()?;
    file.lock_shared().ok()?;
    Some(file)
}

// The drawings cache (spec "The SVG cache is required"): each drawn block's HTML, as the adapter placed it, under
// `<cache>/svg/<key>.svg`. Math is never cached.

/// The drawings cache's bound: above it, the least recently used drawings go first.
const SVG_BYTES: u64 = 64 * 1024 * 1024;

/// A drawing's key: the sha256 (hex) of the renderer, its version, the adapters' revision, the theme and the text.
pub fn svg_key(kind: Kind, version: &str, dark: bool, text: &str) -> String {
    let rev = crate::services::diagrams::ADAPTER_REVISION;
    let mut h = Sha256::new();
    h.update(format!("{}\0{version}\0{rev}\0{}\0", kind.id(), if dark { "dark" } else { "light" }));
    h.update(text.as_bytes());
    format!("{:x}", h.finalize())
}

/// Whether `key` is a key `svg_key` makes (and so a file name in the cache, never a path).
pub fn is_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn svg_dir(cache: &Path) -> PathBuf {
    cache.join("svg")
}

/// The cached drawing of `key`, its use noted (its modification time) for the pruning.
pub fn cached_svg(cache: &Path, key: &str) -> Option<String> {
    if !is_key(key) {
        return None;
    }
    let path = svg_dir(cache).join(format!("{key}.svg"));
    let text = fs::read_to_string(&path).ok()?;
    if let Ok(f) = File::options().append(true).open(&path) {
        let _ = f.set_modified(std::time::SystemTime::now());
    }
    Some(text)
}

/// Keep `drawn` (`[(key, html)]`) in the cache, then prune it to its bound, least recently used first. Entries whose
/// key is no key are left out.
pub fn cache_svgs(cache: &Path, drawn: &[(String, String)]) -> io::Result<()> {
    let dir = svg_dir(cache);
    for (key, html) in drawn.iter().filter(|(k, _)| is_key(k)) {
        crate::base::fsutil::write_atomic(&dir.join(format!("{key}.svg")), html.as_bytes())?;
    }
    prune_svgs(&dir, SVG_BYTES);
    Ok(())
}

/// The drawings in `dir` beyond `bound` bytes in all, the least recently used removed first.
fn prune_svgs(dir: &Path, bound: u64) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, len, path) in files {
        if total <= bound {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

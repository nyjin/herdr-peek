//! The page scripts that draw diagrams (`services::diagrams`), at the level of their text: the libraries' text
//! changes, block text kept out of the code, find and selection passing over drawn diagrams, and each library read
//! once. The engine tests (`cdp_diagrams`, `mac_diagrams`) run them in a page.
mod common;

use peek::services::diagrams::{d2_classic, d2_worker_on_main, katex_css, library, run};
use peek::services::renderers::{renderer, Kind};
use peek::services::script;
use std::path::Path;
use std::sync::Arc;

#[test]
fn d2_modules_become_classic_scripts() {
    let out = d2_classic("var a=1;class D2{};export{D2 as D2};").unwrap();
    assert!(!out.contains("export{"), "{out}");
    assert!(out.contains("globalThis.D2"), "{out}");
    // the class's own name in the module is whatever the bundler chose
    let out = d2_classic("var r=class{};export{r as D2};\n").unwrap();
    assert!(out.contains("globalThis.D2 = r"), "{out}");
    // a file of another shape is refused, not evaluated half changed
    assert!(d2_classic("var a=1;").is_err());
}

#[test]
fn d2_worker_start_becomes_a_function() {
    let out = d2_worker_on_main("var decoder=1;function bw(a,b,c){};bw(!1,self,decoder)").unwrap();
    // the call no longer runs: it is the body of the start function
    assert!(out.contains("globalThis.__d2Start=(self)=>bw(!1,self,decoder)"), "{out}");
    assert_eq!(out.matches("bw(!1,self,").count(), 1, "{out}");
    let out = d2_worker_on_main("function bw(){};bw(!1,self,decoder);export{bw as setupMessageHandler};").unwrap();
    assert!(!out.contains("export{"), "{out}");
    assert!(d2_worker_on_main("function bw(){}").is_err());
}

#[test]
fn katex_fonts_point_into_the_cache() {
    let css = ".a{src:url(fonts/KaTeX_Main-Regular.woff2) format(\"woff2\")}";
    let out = katex_css(css, Path::new("/c/math/0.19.1/fonts"));
    assert!(out.contains("url(file:///c/math/0.19.1/fonts/KaTeX_Main-Regular.woff2)"), "{out}");
}

#[test]
fn block_text_is_data() {
    let js = run(&[Kind::Mermaid], true);
    // the adapter reads each container's text from the page, never from the script
    assert!(js.contains("textContent"), "{js}");
    assert!(!js.contains("flowchart"), "{js}");
}

#[test]
fn skip_passes_over_drawn_diagrams() {
    assert!(script::SKIP.contains("[data-drawn]"));
}

/// A renderer cache holding small stand-in files for `kind`'s pinned version.
fn stand_in(cache: &Path, kind: Kind) {
    let r = renderer(kind);
    for f in r.files {
        let body = match f.local {
            "index.js" => "var r=class{};export{r as D2};",
            "worker.js" => "function bw(){};bw(!1,self,decoder);export{bw as setupMessageHandler};",
            _ => "/* stand-in */",
        };
        common::write_file(&cache.join(kind.id()).join(r.version), f.local, body);
    }
}

#[test]
fn library_reads_the_pinned_files_once() {
    let (a, b) = (common::Temp::new(), common::Temp::new());
    for kind in Kind::ALL {
        stand_in(&a.root, kind);
        stand_in(&b.root, kind);
    }
    for kind in Kind::ALL {
        let first = library(&a.root, kind).unwrap();
        let again = library(&a.root, kind).unwrap();
        assert!(Arc::ptr_eq(&first, &again), "{kind:?}");
        let other = library(&b.root, kind).unwrap();
        assert!(!Arc::ptr_eq(&first, &other), "{kind:?}");
    }
    // a kind whose files are not there is an error
    let empty = common::Temp::new();
    assert!(library(&empty.root, Kind::Mermaid).is_err());
}

#[test]
fn mermaid_ids_come_from_the_key() {
    let js = run(&[Kind::Mermaid], false);
    assert!(js.contains("'peek-' +"), "{js}");
}

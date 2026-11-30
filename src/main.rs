//! The `peek` command: link handler action, herdr actions, the viewer pane and the select-to-open watcher. Argument
//! handling only: `compose` puts the platform together.
use peek::services::settings_screen::Start;
use std::process::ExitCode;

const USAGE: &str =
    "Usage: peek link | action <name> | viewer [<file>] | watch [--spawn | --ensure] | select <text> | chrome\n       \
     | settings [--open | --first-run] | open-path | pick\n       \
     | diagrams [--open | --install <name>... | --remove <name>...] (names: mermaid, graphviz, d2, math)";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pane = std::env::var("HERDR_PANE_ID").unwrap_or_default();
    // Any run inside herdr makes sure select to open has its watcher, as `watch --ensure` does on every pane focus, so
    // it needs no herdr restart after an install, an update or once its watcher has left.
    if matches!(args.first().map(String::as_str), Some("link" | "action" | "viewer")) {
        peek::cli::watch::ensure_running();
    }
    let result = match args.first().map(String::as_str) {
        Some("link") => {
            let clicked = std::env::var("HERDR_PLUGIN_CLICKED_URL").unwrap_or_default();
            peek::cli::link::run_link(&clicked, &pane, &*peek::compose::opener(), &peek::compose::tmp_root())
        }
        Some("action") if args.len() == 2 && args[1] == "select-to-open" => {
            peek::cli::link::toggle_select(peek::compose::watcher_available())
        }
        Some("action") if args.len() == 2 => peek::cli::link::run_action(&args[1], &pane),
        Some("viewer") => peek::compose::viewer(args.get(1).map(std::path::Path::new)),
        Some("watch") if args.get(1).is_some_and(|a| a == "--spawn") => peek::cli::watch::spawn(),
        // the `pane.focused` hook: the first run's key and settings screen, once; then a watcher when none runs, or
        // when another installation's runs
        Some("watch") if args.len() == 2 && args[1] == "--ensure" => {
            peek::cli::settings::first_run();
            peek::cli::watch::ensure_running();
            Ok(())
        }
        Some("watch") if args.len() == 1 => peek::compose::watch(),
        // Which Chrome the Linux viewer would use, downloading one when there is none.
        Some("chrome") if args.len() == 1 => peek::compose::chrome_command(),
        // "Open a path on screen": the paths the focused pane shows, one opened or several listed (`pick`).
        Some("open-path") if args.len() == 1 => peek::cli::pick::run(&pane, &peek::compose::tmp_root()),
        Some("pick") if args.len() == 1 => peek::cli::pick::screen(),
        // The settings screen at its General section, and the herdr action that opens it in a popup; `--first-run`
        // is the pane peek opens by itself once.
        Some("settings") if args.len() == 1 => settings(Start::General, false),
        Some("settings") if args.len() == 2 && args[1] == "--first-run" => settings(Start::General, true),
        Some("settings") if args.len() == 2 && args[1] == "--open" => peek::services::herdr::open_settings(false),
        // The settings screen at its Diagrams section, and the herdr action that opens it in a popup.
        Some("diagrams") if args.len() == 1 => settings(Start::Diagrams, false),
        Some("diagrams") if args.len() == 2 && args[1] == "--open" => peek::cli::diagrams::open(),
        // Turn diagram renderers on or off.
        Some("diagrams") if args.len() > 2 && matches!(args[1].as_str(), "--install" | "--remove") => {
            match peek::cli::diagrams::kinds(&args[2..]) {
                Ok(kinds) if args[1] == "--install" => peek::cli::diagrams::install(&kinds),
                Ok(kinds) => peek::cli::diagrams::remove(&kinds),
                Err(name) => {
                    eprintln!("peek: no renderer named {name:?}\n{USAGE}");
                    return ExitCode::from(2);
                }
            }
        }
        // One selection through select to open, as the watcher would; for tests and by hand.
        Some("select") if args.len() == 2 => {
            peek::cli::link::run_select(&args[1], &peek::compose::tmp_root()).map(|opened| {
                if let Some(opened) = opened {
                    println!("opened {opened}");
                }
            })
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("peek: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The settings screen at `start`, select to open shown as this session allows.
fn settings(start: Start, first_run: bool) -> std::io::Result<()> {
    peek::cli::settings::screen(start, first_run, peek::compose::watcher_available())
}

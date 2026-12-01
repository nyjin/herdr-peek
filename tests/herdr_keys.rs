//! peek's one key binding in herdr's `config.toml` (`services::herdr_keys`): appended with every other byte kept,
//! refused when the key is taken (by the user or by herdr's defaults), undone when `herdr config check` fails, and
//! tried once per config file. herdr is the fake (`tests/fixtures/fake_herdr.sh`); the real one is never called.
use peek::services::herdr_keys::{
    config_path, ensure_default, key_taken, peek_keys, with_binding, write_default, KeyOutcome, ACTION, DEFAULT_KEY,
};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

/// The tests that run herdr set the process's environment: one at a time.
static ENV: Mutex<()> = Mutex::new(());

/// The fake herdr in `PEEK_HERDR`, logging to `dir/calls.log`, its `config check` failing when `check_fails`.
fn fake_herdr(dir: &Path, check_fails: bool) -> MutexGuard<'static, ()> {
    let guard = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let fake = dir.join("fake_herdr.sh");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_herdr.sh"), &fake).unwrap();
    std::env::set_var("PEEK_HERDR", format!("sh {}", fake.display()));
    std::env::set_var("FAKE_LOG", dir.join("calls.log"));
    // the config file is the test's, never the herdr config of the session running the tests
    std::env::remove_var("HERDR_CONFIG_PATH");
    if check_fails {
        std::env::set_var("FAKE_CONFIG_CHECK_FAILS", "1");
    } else {
        std::env::remove_var("FAKE_CONFIG_CHECK_FAILS");
    }
    guard
}

fn calls(dir: &Path) -> Vec<String> {
    let log = std::fs::read_to_string(dir.join("calls.log")).unwrap_or_default();
    log.lines().map(|l| l.replace('\u{1f}', " ").trim().to_string()).collect()
}

/// The `[[keys.command]]` entries of `config`.
fn commands(config: &str) -> usize {
    let doc: toml_edit::DocumentMut = config.parse().unwrap();
    doc.get("keys").and_then(|k| k.get("command")).and_then(|c| c.as_array_of_tables()).map_or(0, |a| a.len())
}

#[test]
fn with_binding_keeps_the_rest_byte_for_byte() {
    let configs = [
        "",
        "# herdr\r\n[ui]\r\ncopy_on_select = true # mine\r\n",
        "[ui]\ncopy_on_select = true\n# a trailing comment, no newline",
        "[keys]\nprefix = \"ctrl+a\"\n\n[[keys.command]]\nkey = \"prefix+t\"\ntype = \"shell\"\ncommand = \"top\"\n",
    ];
    for config in configs {
        let out = with_binding(config, DEFAULT_KEY).unwrap();
        assert!(out.starts_with(config), "{out:?}");
        assert_eq!(commands(&out), commands(config) + 1, "{out:?}");
        assert_eq!(peek_keys(&out), vec![DEFAULT_KEY.to_string()]);
        assert!(out.contains("# added by peek"));
        if config.contains("\r\n") {
            assert!(!out[config.len()..].replace("\r\n", "").contains('\n'), "CRLF kept: {out:?}");
        }
    }
}

#[test]
fn prefix_p_is_taken_by_default_but_free_when_moved() {
    assert!(key_taken("", "prefix+p"));
    assert!(!key_taken("[keys]\nprevious_tab = \"ctrl+-\"\n", "prefix+p"));
}

#[test]
fn a_users_binding_takes_the_key() {
    let command = "[[keys.command]]\nkey = \"Prefix+F\"\ntype = \"shell\"\ncommand = \"top\"\n";
    assert!(key_taken(command, DEFAULT_KEY));
    assert!(key_taken("[keys]\nzoom = [\"prefix+z\", \"prefix+f\"]\n", DEFAULT_KEY), "a key in an array");
}

#[test]
fn peek_keys_lists_the_keys_bound_to_its_action() {
    let config = format!(
        "[[keys.command]]\nkey = \"prefix+t\"\ntype = \"shell\"\ncommand = \"top\"\n\n\
         [[keys.command]]\nkey = \"alt+o\"\ntype = \"plugin_action\"\ncommand = \"{ACTION}\"\n"
    );
    assert_eq!(peek_keys(&config), vec!["alt+o".to_string()]);
    assert_eq!(peek_keys(""), Vec::<String>::new());
}

#[test]
fn a_failed_check_restores_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let _env = fake_herdr(dir.path(), true);
    let path = dir.path().join("herdr/config.toml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let original = b"# mine\r\n[ui]\r\ncopy_on_select = true\r\n";
    std::fs::write(&path, original).unwrap();
    assert_eq!(write_default(&path), KeyOutcome::CheckFailed);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    // with no file before, none after
    let missing = dir.path().join("other/herdr/config.toml");
    assert_eq!(write_default(&missing), KeyOutcome::CheckFailed);
    assert!(!missing.exists());
    assert!(!calls(dir.path()).iter().any(|c| c.starts_with("server reload-config")), "no reload after a failure");
}

#[test]
fn a_taken_key_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let _env = fake_herdr(dir.path(), false);
    let path = dir.path().join("config.toml");
    let original = "[keys]\nzoom = \"prefix+f\"\n";
    std::fs::write(&path, original).unwrap();
    assert_eq!(write_default(&path), KeyOutcome::Taken);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    assert!(calls(dir.path()).is_empty(), "herdr not asked: {:?}", calls(dir.path()));
}

#[test]
fn a_written_binding_is_checked_then_reloaded() {
    let dir = tempfile::tempdir().unwrap();
    let _env = fake_herdr(dir.path(), false);
    let path = dir.path().join("new/herdr/config.toml");
    assert_eq!(write_default(&path), KeyOutcome::Written);
    assert_eq!(peek_keys(&std::fs::read_to_string(&path).unwrap()), vec![DEFAULT_KEY.to_string()]);
    assert_eq!(calls(dir.path()), vec!["config check".to_string(), "server reload-config".to_string()]);
}

#[test]
fn written_once_per_config_file() {
    let dir = tempfile::tempdir().unwrap();
    let _env = fake_herdr(dir.path(), false);
    let state = dir.path().join("state");
    std::env::set_var("XDG_CONFIG_HOME", dir.path().join("xdg"));
    let path = dir.path().join("xdg/herdr/config.toml");
    ensure_default(&state);
    assert_eq!(peek_keys(&std::fs::read_to_string(&path).unwrap()), vec![DEFAULT_KEY.to_string()]);
    // the user removes it: peek does not put it back
    std::fs::write(&path, "").unwrap();
    ensure_default(&state);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
    // another config file (a herdr of its own) gets its own attempt
    std::env::set_var("XDG_CONFIG_HOME", dir.path().join("xdg2"));
    ensure_default(&state);
    let other = std::fs::read_to_string(dir.path().join("xdg2/herdr/config.toml")).unwrap();
    assert_eq!(peek_keys(&other), vec![DEFAULT_KEY.to_string()]);
    std::env::remove_var("XDG_CONFIG_HOME");
}

#[test]
fn the_binding_names_the_action_as_herdr_finds_it() {
    // herdr 0.9.5 finds a keybinding's plugin action by `<plugin id>.<action id>` or by the action id alone
    let manifest: toml_edit::DocumentMut =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("herdr-plugin.toml")).unwrap().parse().unwrap();
    let plugin = manifest["id"].as_str().unwrap();
    let actions = manifest["actions"].as_array_of_tables().unwrap();
    assert!(actions.iter().any(|a| a["id"].as_str() == Some("open-path")), "the manifest has the action");
    assert_eq!(ACTION, format!("{plugin}.open-path"));
    // a key the user bound to the action id alone is the same action
    let bare = "[[keys.command]]\nkey = \"alt+o\"\ntype = \"plugin_action\"\ncommand = \"open-path\"\n";
    assert_eq!(peek_keys(bare), vec!["alt+o".to_string()]);
}

#[test]
fn config_path_follows_herdr() {
    // herdr reads HERDR_CONFIG_PATH first, then XDG_CONFIG_HOME
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var("XDG_CONFIG_HOME", "/x/config");
    std::env::set_var("HERDR_CONFIG_PATH", "/y/herdr.toml");
    assert_eq!(config_path(), Path::new("/y/herdr.toml"));
    std::env::remove_var("HERDR_CONFIG_PATH");
    assert_eq!(config_path(), Path::new("/x/config/herdr/config.toml"));
    std::env::remove_var("XDG_CONFIG_HOME");
}

#[test]
fn a_key_the_user_gave_the_action_is_kept() {
    // a config synced from another machine, where the user moved peek's key to alt+o
    let dir = tempfile::tempdir().unwrap();
    let _env = fake_herdr(dir.path(), false);
    let path = dir.path().join("config.toml");
    let original = format!("[[keys.command]]\nkey = \"alt+o\"\ntype = \"plugin_action\"\ncommand = \"{ACTION}\"\n");
    std::fs::write(&path, &original).unwrap();
    assert_eq!(write_default(&path), KeyOutcome::Taken);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    assert!(calls(dir.path()).is_empty());
}

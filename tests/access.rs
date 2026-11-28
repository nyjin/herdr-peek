//! `Access`: where the user sits, detected from the environment's facts (`base::access::detect`).
use peek::base::access::{detect, Access, EnvFacts, Os};

/// Linux at a desktop: a display, nothing else.
fn desktop() -> EnvFacts {
    EnvFacts { display: true, kernel_release: "6.8.0-45-generic".into(), ..EnvFacts::default() }
}

#[test]
fn wsl_markers_mean_wsl() {
    let markers: [fn(&mut EnvFacts); 5] = [
        |f| f.wsl_distro = true,
        |f| f.wsl_interop = true,
        |f| f.run_wsl = true,
        |f| f.binfmt_wsl = true,
        |f| f.kernel_release = "5.15.153.1-Microsoft-standard-WSL2".into(),
    ];
    for (i, mark) in markers.iter().enumerate() {
        let mut f = desktop();
        mark(&mut f);
        assert_eq!(detect(Os::Linux, &f), Access::Wsl, "marker {i}");
        // without a display too: WSL is WSL before the display is asked
        f.display = false;
        assert_eq!(detect(Os::Linux, &f), Access::Wsl, "marker {i}, no display");
    }
    assert_eq!(detect(Os::Linux, &desktop()), Access::Local);
}

#[test]
fn ssh_wins_over_wsl() {
    let f = EnvFacts { ssh: true, wsl_distro: true, wsl_interop: true, ..desktop() };
    assert_eq!(detect(Os::Linux, &f), Access::Ssh);
    assert_eq!(detect(Os::Linux, &EnvFacts { ssh: true, ..desktop() }), Access::Ssh);
}

#[test]
fn linux_without_a_display_is_console() {
    assert_eq!(detect(Os::Linux, &EnvFacts { display: false, ..desktop() }), Access::Console);
    assert_eq!(detect(Os::Linux, &EnvFacts::default()), Access::Console);
}

#[test]
fn peek_access_overrides_detection() {
    let forced = |v: &str| Some(v.to_string());
    let wsl = EnvFacts { wsl_distro: true, ..desktop() };
    assert_eq!(detect(Os::Linux, &EnvFacts { forced: forced("ssh"), ..desktop() }), Access::Ssh);
    assert_eq!(detect(Os::Linux, &EnvFacts { forced: forced("local"), ..wsl.clone() }), Access::Local);
    assert_eq!(detect(Os::Linux, &EnvFacts { forced: forced("wsl"), ..desktop() }), Access::Wsl);
    assert_eq!(detect(Os::Linux, &EnvFacts { forced: forced("console"), ..desktop() }), Access::Console);
    // on a Mac too, so tests there can stand in for an SSH session
    assert_eq!(detect(Os::Mac, &EnvFacts { forced: forced("ssh"), ..EnvFacts::default() }), Access::Ssh);
    // a value that names no access leaves detection to the facts
    assert_eq!(detect(Os::Linux, &EnvFacts { forced: forced("moon"), ..wsl.clone() }), Access::Wsl);
    assert_eq!(detect(Os::Linux, &EnvFacts { forced: forced(""), ..desktop() }), Access::Local);
}

#[test]
fn mac_is_always_local() {
    // a remote Mac is a non-goal: whatever the environment says, a Mac is at its desktop
    let every = EnvFacts {
        wsl_distro: true,
        wsl_interop: true,
        run_wsl: true,
        binfmt_wsl: true,
        kernel_release: "microsoft".into(),
        ssh: true,
        display: false,
        forced: None,
    };
    assert_eq!(detect(Os::Mac, &every), Access::Local);
    assert_eq!(detect(Os::Mac, &EnvFacts::default()), Access::Local);
    assert_eq!(detect(Os::Mac, &EnvFacts { ssh: true, ..EnvFacts::default() }), Access::Local);
}

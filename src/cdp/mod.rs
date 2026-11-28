//! The CDP engine: headless Chrome over its `--remote-debugging-pipe`. `launch` starts one Chrome per viewer and
//! `pipe` is the connection to it. Nothing outside `cdp/` sees a CDP type. It imports only `base`.
pub mod launch;
pub mod pipe;

#![no_main]

use std::ffi::OsString;

use libfuzzer_sys::fuzz_target;
use magick_cli::{compat, parse_args, CliError};

fuzz_target!(|data: &[u8]| {
    // Split into at most 6 tokens on ASCII whitespace / NUL, lossy UTF-8.
    let tokens: Vec<OsString> = data
        .split(|byte| byte.is_ascii_whitespace() || *byte == 0)
        .filter(|token| !token.is_empty())
        .take(6)
        .map(|token| OsString::from(String::from_utf8_lossy(token).into_owned()))
        .collect();

    match parse_args(&tokens) {
        Ok(command) => {
            let _ = &command;
        }
        Err(error) => {
            let _ = error.to_string();
            if let CliError::InvalidOption(option) = &error {
                let _ = compat::invalid_argument_option(option);
            }
        }
    }

    // Also exercise the raw OsString path (non-UTF-8 bytes preserved).
    let raw: Vec<OsString> = data
        .split(|byte| byte.is_ascii_whitespace() || *byte == 0)
        .filter(|token| !token.is_empty())
        .take(6)
        .map(|token| {
            #[cfg(unix)]
            {
                use std::os::unix::ffi::OsStrExt;
                std::ffi::OsStr::from_bytes(token).to_os_string()
            }
            #[cfg(not(unix))]
            {
                OsString::from(String::from_utf8_lossy(token).into_owned())
            }
        })
        .collect();
    let _ = parse_args(&raw);
});

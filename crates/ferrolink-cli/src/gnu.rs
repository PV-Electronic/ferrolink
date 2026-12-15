//! Owned by T-014: GNU style option names (`--name value`, `--name=value`, `--help`).

use crate::resolve::Opt;

/// Maps a lowercase GNU option name (without the leading `--`) to its option.
pub(crate) fn lookup(name: &str) -> Option<Opt> {
    Some(match name {
        "help" => Opt::Help,
        "version" => Opt::Version,
        "admin" | "console" => Opt::Admin,
        "fullscreen" => Opt::Fullscreen,
        "public" => Opt::Public,
        "prompt" => Opt::Prompt,
        "size" => Opt::Size,
        "user" => Opt::User,
        "domain" => Opt::Domain,
        "config" => Opt::Config,
        "open" => Opt::Open,
        "session" => Opt::Session,
        "log-level" => Opt::LogLevel,
        "debug" => Opt::DebugLog,
        _ => return None,
    })
}

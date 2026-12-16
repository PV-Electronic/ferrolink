//! Command-line parsing (mstsc and GNU style).

#![forbid(unsafe_code)]

pub mod api;
mod gnu;
mod help;
mod mstsc;
mod resolve;

pub use api::*;

#[cfg(test)]
mod tests {
    use super::*;
    use ferrolink_core::model::{ConnectionSettings, DisplayMode};
    use std::path::PathBuf;
    use uuid::Uuid;

    const SESSION: &str = "6f1c0c5e-2d1a-4f7b-9b8e-0a1b2c3d4e5f";

    fn ok(args: &[&str]) -> LaunchRequest {
        parse(args.iter().copied()).expect("arguments should parse")
    }

    fn err(args: &[&str]) -> CliError {
        parse(args.iter().copied()).expect_err("arguments should be rejected")
    }

    fn connect(args: &[&str]) -> ConnectArgs {
        match ok(args).mode {
            LaunchMode::Connect(connect) => connect,
            other => panic!("expected Connect, got {other:?}"),
        }
    }

    fn host(name: &str, port: Option<u16>) -> ConnectTarget {
        ConnectTarget::Host {
            host: name.to_owned(),
            port,
        }
    }

    fn settings(edit: impl FnOnce(&mut ConnectionSettings)) -> ConnectionSettings {
        let mut settings = ConnectionSettings::default();
        edit(&mut settings);
        settings
    }

    #[test]
    fn empty_args_is_launcher() {
        let request = ok(&[]);
        assert_eq!(request.mode, LaunchMode::Launcher);
        assert!(request.warnings.is_empty());
    }

    #[test]
    fn v_host() {
        assert_eq!(connect(&["/v:srv01"]).target, host("srv01", None));
    }

    #[test]
    fn v_host_port() {
        let args = connect(&["/v:srv01:3390"]);
        assert_eq!(args.target, host("srv01", Some(3390)));
    }

    #[test]
    fn v_ipv6_bracketed_port() {
        assert_eq!(
            connect(&["/v:[fe80::1]:3390"]).target,
            host("fe80::1", Some(3390))
        );
    }

    #[test]
    fn v_ipv6_bare() {
        assert_eq!(connect(&["/v:fe80::1"]).target, host("fe80::1", None));
    }

    #[test]
    fn case_insensitive_and_dash_prefix() {
        let args = connect(&["-V:SRV01", "/F"]);
        assert_eq!(args.target, host("SRV01", None));
        assert_eq!(args.overrides.display, Some(DisplayMode::Fullscreen));

        let args = connect(&["/V:s", "/W:800", "-H:600", "--USER", "bob"]);
        assert_eq!(
            args.overrides.display,
            Some(DisplayMode::Fixed {
                width: 800,
                height: 600
            })
        );
        assert_eq!(args.overrides.username.as_deref(), Some("bob"));
    }

    #[test]
    fn rdp_file_positional() {
        assert_eq!(
            ok(&["a.rdp"]).mode,
            LaunchMode::Connect(ConnectArgs {
                target: ConnectTarget::RdpFile(PathBuf::from("a.rdp")),
                overrides: ConnectionSettings::default(),
                public_mode: false,
            })
        );
        assert_eq!(
            connect(&["B.RDP"]).target,
            ConnectTarget::RdpFile(PathBuf::from("B.RDP"))
        );
    }

    #[test]
    fn rdp_file_with_v_override() {
        assert_eq!(
            connect(&["a.rdp", "/v:other"]).target,
            ConnectTarget::RdpFileWithHost {
                file: PathBuf::from("a.rdp"),
                host: "other".to_owned(),
                port: None,
            }
        );
    }

    #[test]
    fn unix_absolute_path_is_file() {
        assert_eq!(
            connect(&["/home/me/x.rdp"]).target,
            ConnectTarget::RdpFile(PathBuf::from("/home/me/x.rdp"))
        );
        // An existing file without the .rdp extension is also a file, not an unknown option.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("connection");
        std::fs::write(&path, b"").expect("write fixture");
        let text = path.to_str().expect("utf-8 temp path");
        assert_eq!(connect(&[text]).target, ConnectTarget::RdpFile(path));
    }

    #[test]
    fn directory_positional_is_not_a_file() {
        // A directory is not an existing file: as a path it is an unknown `/` option, never an
        // RdpFile target.
        let dir = tempfile::tempdir().expect("tempdir");
        let text = dir.path().to_str().expect("utf-8 temp path");
        let result = parse([text]);
        assert!(
            !matches!(
                result,
                Ok(LaunchRequest {
                    mode: LaunchMode::Connect(ConnectArgs {
                        target: ConnectTarget::RdpFile(_),
                        ..
                    }),
                    ..
                })
            ),
            "a directory must not become an RdpFile: {result:?}"
        );
        // Unix: a leading `/` makes it an unknown option. Windows: `C:\...` is read as host:port
        // and rejected as invalid. Either way it is an error.
        assert!(
            matches!(result, Err(CliError::Unknown(_) | CliError::Invalid { .. })),
            "{result:?}"
        );
    }

    #[test]
    fn admin_and_console_alias() {
        for args in [
            ["/v:s", "/admin"],
            ["/v:s", "/console"],
            ["/v:s", "--admin"],
            ["/v:s", "--console"],
        ] {
            assert_eq!(
                connect(&args).overrides.admin_session,
                Some(true),
                "{args:?}"
            );
        }
    }

    #[test]
    fn fullscreen_overrides_size_with_warning() {
        let request = ok(&["/v:s", "/w:1600", "/h:900", "/f"]);
        assert!(request
            .warnings
            .iter()
            .any(|w| w == "fullscreen overrides /w /h"));
        match request.mode {
            LaunchMode::Connect(args) => {
                assert_eq!(args.overrides.display, Some(DisplayMode::Fullscreen));
            }
            other => panic!("expected Connect, got {other:?}"),
        }
    }

    #[test]
    fn w_without_h_invalid() {
        for args in [["/v:s", "/w:1600"], ["/v:s", "/h:900"]] {
            let error = err(&args);
            assert!(
                matches!(error, CliError::Invalid { .. }),
                "{args:?}: {error:?}"
            );
            assert_eq!(error.exit_code(), 2);
        }
    }

    #[test]
    fn size_gnu() {
        let args = connect(&["--size", "1280x720", "srv"]);
        assert_eq!(
            args.overrides.display,
            Some(DisplayMode::Fixed {
                width: 1280,
                height: 720
            })
        );
        assert_eq!(args.target, host("srv", None));
        assert_eq!(
            connect(&["--size=1024x768", "srv"]).overrides.display,
            Some(DisplayMode::Fixed {
                width: 1024,
                height: 768
            })
        );
        assert!(matches!(
            err(&["--size", "100x900", "srv"]),
            CliError::Invalid { .. }
        ));
    }

    #[test]
    fn user_with_domain_backslash() {
        let args = connect(&["--user", "CORP\\bob", "--size", "1280x720", "srv"]);
        assert_eq!(args.overrides.username.as_deref(), Some("bob"));
        assert_eq!(args.overrides.domain.as_deref(), Some("CORP"));
        assert_eq!(
            args.overrides.display,
            Some(DisplayMode::Fixed {
                width: 1280,
                height: 720
            })
        );

        let args = connect(&["--user", "bob@corp.example", "srv"]);
        assert_eq!(args.overrides.username.as_deref(), Some("bob"));
        assert_eq!(args.overrides.domain.as_deref(), Some("corp.example"));

        let args = connect(&["--domain", "CORP", "--user", "bob", "srv"]);
        assert_eq!(args.overrides.domain.as_deref(), Some("CORP"));
    }

    #[test]
    fn multimon_warns_and_fullscreen() {
        for flag in ["/multimon", "/span"] {
            let request = ok(&["/v:s", flag]);
            assert!(request
                .warnings
                .iter()
                .any(|w| w.starts_with("multi-monitor is not supported yet")));
            match request.mode {
                LaunchMode::Connect(args) => {
                    assert_eq!(
                        args.overrides.display,
                        Some(DisplayMode::Fullscreen),
                        "{flag}"
                    );
                }
                other => panic!("expected Connect, got {other:?}"),
            }
        }
    }

    #[test]
    fn gateway_unsupported_exit_5() {
        let error = err(&["/v:s", "/g:gw"]);
        assert_eq!(error.exit_code(), 5);
        assert!(matches!(error, CliError::Unsupported { ref option, .. } if option == "/g"));
    }

    #[test]
    fn restrictedadmin_unsupported() {
        let error = err(&["/v:s", "/restrictedadmin"]);
        assert_eq!(error.exit_code(), 5);
        assert!(error.to_string().contains("Kerberos"));
    }

    #[test]
    fn shadow_unsupported() {
        for args in [
            vec!["/v:s", "/shadow:1"],
            vec!["/v:s", "/control"],
            vec!["/v:s", "/remoteguard"],
            vec!["/v:s", "/noconsentprompt"],
        ] {
            let error = parse(args.iter().copied()).expect_err("unsupported");
            assert_eq!(error.exit_code(), 5, "{args:?}");
        }
    }

    #[test]
    fn public_mode() {
        let args = connect(&["/v:s", "/public", "/prompt"]);
        assert!(args.public_mode);
        assert!(connect(&["--public", "srv"]).public_mode);
    }

    #[test]
    fn prompt_flag() {
        assert_eq!(
            connect(&["/v:s", "/prompt"])
                .overrides
                .prompt_for_credentials,
            Some(true)
        );
        assert_eq!(
            connect(&["--prompt", "srv"])
                .overrides
                .prompt_for_credentials,
            Some(true)
        );
    }

    #[test]
    fn edit_mode() {
        assert_eq!(
            ok(&["/edit", "a.rdp"]).mode,
            LaunchMode::Edit(PathBuf::from("a.rdp"))
        );
        assert_eq!(
            ok(&["/edit:b.rdp"]).mode,
            LaunchMode::Edit(PathBuf::from("b.rdp"))
        );
        assert!(matches!(err(&["/edit"]), CliError::Invalid { .. }));
        assert!(matches!(
            err(&["/edit", "a.rdp", "/v:s"]),
            CliError::Invalid { .. }
        ));
    }

    #[test]
    fn list_monitors_mode() {
        assert_eq!(ok(&["/l"]).mode, LaunchMode::ListMonitors);
        assert!(matches!(err(&["/l", "/v:s"]), CliError::Invalid { .. }));
    }

    #[test]
    fn help_variants() {
        for args in [vec!["-h"], vec!["/?"], vec!["--help"], vec!["/h"]] {
            assert_eq!(ok(&args).mode, LaunchMode::Help(help_text()), "{args:?}");
        }
        let help = help_text();
        assert!(help.contains("/v:<server>"));
        assert!(help.contains("Exit codes"));
        assert!(help.contains("Not supported yet"));
    }

    #[test]
    fn migrate_help() {
        assert_eq!(
            ok(&["/migrate"]).mode,
            LaunchMode::Help("mstsc /migrate is not supported by FerroLink".to_owned())
        );
    }

    #[test]
    fn help_lines_fit_100_columns() {
        assert!(help_text().lines().all(|line| line.chars().count() <= 100));
    }

    #[test]
    fn unknown_option_exit_2() {
        for args in [["/x"], ["--bogus"], ["-z"]] {
            let error = err(&args);
            assert!(matches!(error, CliError::Unknown(_)), "{args:?}: {error:?}");
            assert_eq!(error.exit_code(), 2);
        }
    }

    #[test]
    fn two_targets_invalid() {
        for args in [
            vec!["a.rdp", "b.rdp"],
            vec!["/v:a", "/v:b"],
            vec!["srv1", "srv2"],
            vec!["--open", "X", "a.rdp"],
            vec!["--open", "X", "/v:s"],
        ] {
            let error = parse(args.iter().copied()).expect_err("two targets");
            assert!(
                matches!(error, CliError::Invalid { .. }),
                "{args:?}: {error:?}"
            );
        }
    }

    #[test]
    fn admin_without_target_invalid() {
        match err(&["/admin"]) {
            CliError::Invalid { option, reason } => {
                assert_eq!(option, "/admin");
                assert_eq!(reason, "needs /v:<server> or a .rdp file");
            }
            other => panic!("expected Invalid, got {other:?}"),
        }
    }

    #[test]
    fn session_uuid() {
        assert_eq!(
            connect(&["--session", SESSION]).target,
            ConnectTarget::SessionId(Uuid::parse_str(SESSION).expect("uuid"))
        );
        let error = err(&["--session", "not-a-uuid"]);
        assert!(matches!(error, CliError::Invalid { .. }));
        assert_eq!(error.exit_code(), 2);
    }

    #[test]
    fn open_saved() {
        assert_eq!(
            connect(&["--open", "Web 1"]).target,
            ConnectTarget::Saved("Web 1".to_owned())
        );
        assert_eq!(
            connect(&["--open=Web 1"]).target,
            ConnectTarget::Saved("Web 1".to_owned())
        );
    }

    #[test]
    fn config_dir_and_log_level() {
        let request = ok(&["--config", "/tmp/c", "--log-level", "debug"]);
        assert_eq!(request.mode, LaunchMode::Launcher);
        assert_eq!(request.config_dir, Some(PathBuf::from("/tmp/c")));
        assert_eq!(request.log_level.as_deref(), Some("debug"));
    }

    #[test]
    fn bare_host_positional() {
        assert_eq!(connect(&["srv01"]).target, host("srv01", None));
        assert_eq!(connect(&["srv01:3390"]).target, host("srv01", Some(3390)));
    }

    #[test]
    fn dash_h_is_help_but_h_colon_is_height() {
        assert_eq!(ok(&["-h"]).mode, LaunchMode::Help(help_text()));
        let args = connect(&["/v:s", "/w:1600", "-h:900"]);
        assert_eq!(
            args.overrides.display,
            Some(DisplayMode::Fixed {
                width: 1600,
                height: 900
            })
        );
        let args = connect(&["/v:s", "/w:1600", "/h:900"]);
        assert_eq!(
            args.overrides.display,
            Some(DisplayMode::Fixed {
                width: 1600,
                height: 900
            })
        );
    }

    #[test]
    fn exit_codes_follow_the_spec() {
        assert_eq!(CliError::Unknown("/x".into()).exit_code(), 2);
        assert_eq!(
            CliError::Invalid {
                option: "/w".into(),
                reason: "x".into()
            }
            .exit_code(),
            2
        );
        assert_eq!(
            CliError::Unsupported {
                option: "/g".into(),
                reason: "x".into()
            }
            .exit_code(),
            5
        );
    }

    #[test]
    fn case_table() {
        let session = Uuid::parse_str(SESSION).expect("uuid");
        let fixed =
            |width, height| settings(|s| s.display = Some(DisplayMode::Fixed { width, height }));
        let rows: Vec<(Vec<&str>, Result<LaunchMode, i32>)> = vec![
            (vec![], Ok(LaunchMode::Launcher)),
            (
                vec!["srv01"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: host("srv01", None),
                    overrides: ConnectionSettings::default(),
                    public_mode: false,
                })),
            ),
            (
                vec!["/v:srv01:3390", "/admin"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: host("srv01", Some(3390)),
                    overrides: settings(|s| s.admin_session = Some(true)),
                    public_mode: false,
                })),
            ),
            (
                vec!["-V:SRV01", "/F"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: host("SRV01", None),
                    overrides: settings(|s| s.display = Some(DisplayMode::Fullscreen)),
                    public_mode: false,
                })),
            ),
            (
                vec!["/v:[fe80::1]:3390"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: host("fe80::1", Some(3390)),
                    overrides: ConnectionSettings::default(),
                    public_mode: false,
                })),
            ),
            (
                vec!["/v:fe80::1"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: host("fe80::1", None),
                    overrides: ConnectionSettings::default(),
                    public_mode: false,
                })),
            ),
            (
                vec!["a.rdp"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: ConnectTarget::RdpFile(PathBuf::from("a.rdp")),
                    overrides: ConnectionSettings::default(),
                    public_mode: false,
                })),
            ),
            (
                vec!["a.rdp", "/v:other"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: ConnectTarget::RdpFileWithHost {
                        file: PathBuf::from("a.rdp"),
                        host: "other".to_owned(),
                        port: None,
                    },
                    overrides: ConnectionSettings::default(),
                    public_mode: false,
                })),
            ),
            (
                vec!["/home/me/x.rdp"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: ConnectTarget::RdpFile(PathBuf::from("/home/me/x.rdp")),
                    overrides: ConnectionSettings::default(),
                    public_mode: false,
                })),
            ),
            (
                vec!["/v:s", "/w:1600", "/h:900"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: host("s", None),
                    overrides: fixed(1600, 900),
                    public_mode: false,
                })),
            ),
            (vec!["/v:s", "/w:1600"], Err(2)),
            (
                vec!["/v:s", "/w:1600", "/h:900", "/f"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: host("s", None),
                    overrides: settings(|s| s.display = Some(DisplayMode::Fullscreen)),
                    public_mode: false,
                })),
            ),
            (
                vec!["/v:s", "/multimon"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: host("s", None),
                    overrides: settings(|s| s.display = Some(DisplayMode::Fullscreen)),
                    public_mode: false,
                })),
            ),
            (vec!["/v:s", "/g:gw"], Err(5)),
            (
                vec!["/v:s", "/public", "/prompt"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: host("s", None),
                    overrides: settings(|s| s.prompt_for_credentials = Some(true)),
                    public_mode: true,
                })),
            ),
            (
                vec!["--user", "CORP\\bob", "--size", "1280x720", "srv"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: host("srv", None),
                    overrides: settings(|s| {
                        s.username = Some("bob".to_owned());
                        s.domain = Some("CORP".to_owned());
                        s.display = Some(DisplayMode::Fixed {
                            width: 1280,
                            height: 720,
                        });
                    }),
                    public_mode: false,
                })),
            ),
            (
                vec!["/edit", "a.rdp"],
                Ok(LaunchMode::Edit(PathBuf::from("a.rdp"))),
            ),
            (vec!["/l"], Ok(LaunchMode::ListMonitors)),
            (vec!["-h"], Ok(LaunchMode::Help(help_text()))),
            (vec!["/?"], Ok(LaunchMode::Help(help_text()))),
            (vec!["--help"], Ok(LaunchMode::Help(help_text()))),
            (vec!["--version"], Ok(LaunchMode::Version)),
            (vec!["/admin"], Err(2)),
            (vec!["/x"], Err(2)),
            (
                vec!["--session", SESSION],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: ConnectTarget::SessionId(session),
                    overrides: ConnectionSettings::default(),
                    public_mode: false,
                })),
            ),
            (
                vec!["--open", "Web 1"],
                Ok(LaunchMode::Connect(ConnectArgs {
                    target: ConnectTarget::Saved("Web 1".to_owned()),
                    overrides: ConnectionSettings::default(),
                    public_mode: false,
                })),
            ),
            (
                vec!["--config", "/tmp/c", "--log-level", "debug"],
                Ok(LaunchMode::Launcher),
            ),
        ];
        for (args, want) in rows {
            let got = parse(args.iter().copied());
            match want {
                Ok(mode) => {
                    let request = got.unwrap_or_else(|e| panic!("{args:?} should parse: {e}"));
                    assert_eq!(request.mode, mode, "{args:?}");
                }
                Err(code) => {
                    let error = got.expect_err("should be rejected");
                    assert_eq!(error.exit_code(), code, "{args:?}");
                }
            }
        }
    }
}

use std::path::PathBuf;

use crate::error::{BarError, Result};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Cli {
    pub config: Option<PathBuf>,
    pub validate: bool,
    pub watch: bool,
    pub print_example_config: bool,
}

impl Cli {
    pub fn parse_env() -> Result<Self> {
        Self::parse(std::env::args().skip(1))
    }

    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self> {
        let mut cli = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-c" | "--config" => {
                    let Some(path) = args.next() else {
                        return Err(BarError::Config(format!("{arg} requires a path")));
                    };
                    cli.config = Some(PathBuf::from(path));
                }
                "--validate" => cli.validate = true,
                "--watch" => cli.watch = true,
                "--print-example-config" => cli.print_example_config = true,
                "-h" | "--help" => {
                    print_help();
                    std::process::exit(0);
                }
                "-V" | "--version" => {
                    println!("rs-yambar {}", env!("CARGO_PKG_VERSION"));
                    std::process::exit(0);
                }
                _ => return Err(BarError::Config(format!("unknown argument: {arg}"))),
            }
        }
        Ok(cli)
    }
}

fn print_help() {
    println!(
        "rs-yambar {}\n\nUsage: rs-yambar [-c <path>] [--validate] [--watch] [--print-example-config]\n\nOptions:\n  -c, --config <path>       Config path\n      --validate            Validate config and exit\n      --watch               Watch config and restart bar after valid edits\n      --print-example-config Print an example config\n  -h, --help                Print help\n  -V, --version             Print version",
        env!("CARGO_PKG_VERSION")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_config_short_flag() {
        let cli = Cli::parse(["-c".to_string(), "config.toml".to_string()]).unwrap();
        assert_eq!(cli.config, Some(PathBuf::from("config.toml")));
    }

    #[test]
    fn watch_is_opt_in() {
        assert!(!Cli::parse([]).unwrap().watch);
        assert!(Cli::parse(["--watch".to_string()]).unwrap().watch);
    }

    #[test]
    fn rejects_unknown_argument() {
        let err = Cli::parse(["--bad".to_string()]).unwrap_err();
        assert!(err.to_string().contains("unknown argument"));
    }
}

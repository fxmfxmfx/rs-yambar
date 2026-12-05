use std::path::PathBuf;

use anyhow::Context;
use rs_yambar::{cli::Cli, config, Config};

mod watch;

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse_env()?;

    if cli.print_example_config {
        print!("{}", config::example_config());
        return Ok(());
    }

    let config_path = cli.config.unwrap_or_else(default_config_path);
    if cli.watch && !cli.validate {
        std::process::exit(watch::run(&config_path)?);
    }
    let config = Config::from_path(&config_path)
        .with_context(|| format!("loading {}", config_path.display()))?;
    if cli.validate {
        println!("configuration OK: {}", config_path.display());
        return Ok(());
    }

    rs_yambar::wayland::run(config)
}

fn default_config_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("rs-yambar/config.toml")
}

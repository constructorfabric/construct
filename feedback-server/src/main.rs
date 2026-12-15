//! The feedback service: the Gears runtime with the API gateway, the static authentication and
//! authorization plugins, and the `feedback` gear. See the README for how to run and configure it.

#[cfg(unix)]
mod feedback;

// The gears are found through `inventory`: linking their crates is what registers them.
#[cfg(unix)]
use {
    api_gateway as _, authn_resolver as _, authz_resolver as _, cluster as _, grpc_hub as _,
    static_authn_plugin as _, static_authz_plugin as _, types_registry as _,
};

#[cfg(unix)]
const DEFAULT_CONFIG: &str = "feedback-server/config.yaml";

#[cfg(unix)]
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    use std::path::PathBuf;

    use toolkit::bootstrap::AppConfig;

    let path = std::env::args_os()
        .nth(1)
        .or_else(|| std::env::var_os("FEEDBACK_SERVER_CONFIG"))
        .map_or_else(|| PathBuf::from(DEFAULT_CONFIG), PathBuf::from);
    let config = AppConfig::load_or_default(Some(&path))?;
    toolkit::bootstrap::run_server(config).await
}

#[cfg(not(unix))]
fn main() -> std::process::ExitCode {
    eprintln!("feedback-server runs on Linux and macOS only");
    std::process::ExitCode::FAILURE
}

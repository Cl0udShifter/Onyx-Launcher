use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use specta::Type;

/// Action parsed from CLI arguments (either on cold start or forwarded via single-instance IPC).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CliAction {
    pub launch_instance: Option<String>,
    pub server: Option<String>,
    pub world: Option<String>,
    pub offline_username: Option<String>,
}

impl CliAction {
    pub fn is_empty(&self) -> bool {
        self.launch_instance.is_none()
            && self.server.is_none()
            && self.world.is_none()
            && self.offline_username.is_none()
    }
}

/// Full parsed command-line invocation for Onyx Launcher.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedCliArgs {
    pub data_dir: Option<PathBuf>,
    pub action: CliAction,
}

/// Parses command-line arguments from `std::env::args()` (skipping argv[0]).
pub fn parse_env_args() -> ParsedCliArgs {
    parse_cli_args(std::env::args().skip(1))
}

/// Parses an iterator of CLI arguments (without argv[0]).
/// Supported flags:
/// - `-d <path>` / `--dir <path>` / `--dir=<path>`
/// - `--launch <instanceId>` / `--launch=<instanceId>`
/// - `--server <host:port>` / `--server=<host:port>`
/// - `--world <folderName>` / `--world=<folderName>`
/// - `--offline <username>` / `--offline=<username>`
pub fn parse_cli_args<I, S>(args: I) -> ParsedCliArgs
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut parsed = ParsedCliArgs::default();
    let mut iter = args.into_iter().map(|s| s.as_ref().to_string());

    while let Some(arg) = iter.next() {
        let (flag, inline_val) = match arg.split_once('=') {
            Some((k, v)) if k.starts_with("--") => (k.to_string(), Some(v.to_string())),
            _ => (arg, None),
        };

        let mut next_val = || -> Option<String> {
            inline_val
                .clone()
                .or_else(|| iter.next())
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };

        match flag.as_str() {
            "-d" | "--dir" => {
                if let Some(dir) = next_val() {
                    parsed.data_dir = Some(PathBuf::from(dir));
                }
            }
            "--launch" => {
                if let Some(inst) = next_val() {
                    parsed.action.launch_instance = Some(inst);
                }
            }
            "--server" => {
                if let Some(srv) = next_val() {
                    parsed.action.server = Some(srv);
                }
            }
            "--world" => {
                if let Some(w) = next_val() {
                    parsed.action.world = Some(w);
                }
            }
            "--offline" => {
                if let Some(user) = next_val() {
                    parsed.action.offline_username = Some(user);
                }
            }
            _ => {}
        }
    }

    parsed
}

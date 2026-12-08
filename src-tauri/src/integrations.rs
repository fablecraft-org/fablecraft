use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use toml_edit::DocumentMut;

use serde::Serialize;
use serde_json::{Map as JsonMap, Value as JsonValue};

use crate::error::{AppError, AppErrorPayload, AppResult};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalIntegrationStatus {
    pub binary_exists: bool,
    pub binary_path: Option<String>,
    pub config_path: String,
    pub enabled: bool,
    pub needs_repair: bool,
    pub repaired: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalIntegrationStatuses {
    pub claude_desktop: LocalIntegrationStatus,
    pub codex: LocalIntegrationStatus,
}

#[derive(Clone, Copy)]
enum Client {
    Claude,
    Codex,
}

static CONFIG_LOCK: Mutex<()> = Mutex::new(());

#[tauri::command]
pub fn load_local_integration_statuses() -> Result<LocalIntegrationStatuses, AppErrorPayload> {
    let binary = resolve_existing_mcp_binary_path();
    let inspect = |client, config: PathBuf| {
        reconcile_config(client, &config, binary.as_deref(), false).unwrap_or_else(|error| {
            LocalIntegrationStatus {
                enabled: false,
                needs_repair: true,
                repaired: false,
                error: Some(error.to_string()),
                config_path: config.display().to_string(),
                binary_exists: binary.is_some(),
                binary_path: binary.as_ref().map(|p| p.display().to_string()),
            }
        })
    };
    Ok(LocalIntegrationStatuses {
        claude_desktop: inspect(Client::Claude, claude_desktop_config_path()?),
        codex: inspect(Client::Codex, codex_config_path()?),
    })
}

#[tauri::command]
pub fn enable_claude_desktop_integration() -> Result<LocalIntegrationStatus, AppErrorPayload> {
    Ok(client_status(
        Client::Claude,
        resolve_existing_mcp_binary_path().as_deref(),
        true,
    )?)
}

#[tauri::command]
pub fn enable_codex_integration() -> Result<LocalIntegrationStatus, AppErrorPayload> {
    Ok(client_status(
        Client::Codex,
        resolve_existing_mcp_binary_path().as_deref(),
        true,
    )?)
}

fn client_status(
    client: Client,
    binary: Option<&Path>,
    enable: bool,
) -> AppResult<LocalIntegrationStatus> {
    let config = match client {
        Client::Claude => claude_desktop_config_path()?,
        Client::Codex => codex_config_path()?,
    };
    reconcile_config(client, &config, binary, enable)
}

fn reconcile_config(
    client: Client,
    config: &Path,
    binary: Option<&Path>,
    enable: bool,
) -> AppResult<LocalIntegrationStatus> {
    let _guard = CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let contents = read_optional_text_file(config)?;
    let raw = contents.as_deref().unwrap_or_default();
    let (command, disabled) = match client {
        Client::Claude if !raw.trim().is_empty() => (
            parse_claude_config(raw)?
                .pointer("/mcpServers/fablecraft/command")
                .and_then(JsonValue::as_str)
                .map(PathBuf::from),
            false,
        ),
        Client::Claude => (None, false),
        Client::Codex => {
            let doc = parse_codex_config(raw)?;
            let server = doc.get("mcp_servers").and_then(|v| v.get("fablecraft"));
            (
                server
                    .and_then(|v| v.get("command"))
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from),
                server
                    .and_then(|v| v.get("enabled"))
                    .and_then(|v| v.as_bool())
                    == Some(false),
            )
        }
    };
    let mut matched = !disabled && binary.is_some() && binary == command.as_deref();
    let mut repaired = false;
    let legacy = command.as_ref().is_some_and(|p| {
        ["release", "debug"].iter().any(|profile| {
            p.ends_with(
                Path::new("src-tauri/target")
                    .join(profile)
                    .join(mcp_binary_name()),
            )
        })
    });
    let bundled = binary.and_then(Path::parent).is_some_and(is_bundle_macos);
    if !matched && (enable || (bundled && legacy && !disabled)) {
        let path = binary.ok_or_else(|| AppError::not_found("mcp_binary_missing",
            "The Fablecraft connector is missing. Reinstall Fablecraft or rebuild the development connector."))?;
        let updated = match client {
            Client::Claude => update_claude_config_contents(contents.as_deref(), path)?,
            Client::Codex => update_codex_config_contents(contents.as_deref(), path)?,
        };
        write_text_file(config, &updated, contents.as_deref())?;
        matched = true;
        repaired = command.is_some();
    }
    Ok(LocalIntegrationStatus {
        binary_exists: binary.is_some(),
        binary_path: binary.map(|p| p.display().to_string()),
        config_path: config.display().to_string(),
        enabled: matched,
        needs_repair: !disabled && command.is_some() && !matched,
        repaired,
        error: None,
    })
}

fn is_bundle_macos(directory: &Path) -> bool {
    directory.ends_with("Contents/MacOS")
        && directory
            .ancestors()
            .nth(2)
            .and_then(Path::extension)
            .is_some_and(|extension| extension == "app")
}

fn resolve_existing_mcp_binary_path() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let directory = exe.parent()?;
    if is_bundle_macos(directory) {
        let binary = directory.join(mcp_binary_name());
        return binary.is_file().then_some(binary);
    }
    directory
        .ancestors()
        .take(4)
        .flat_map(|p| binary_candidates_from_directory(p, mcp_binary_name()))
        .find(|p| p.is_file())
}

fn binary_candidates_from_directory(directory: &Path, binary_name: &str) -> Vec<PathBuf> {
    vec![
        directory.join(binary_name),
        directory.join("release").join(binary_name),
        directory.join("debug").join(binary_name),
        directory.join("target").join("release").join(binary_name),
        directory.join("target").join("debug").join(binary_name),
        directory
            .join("src-tauri")
            .join("target")
            .join("release")
            .join(binary_name),
        directory
            .join("src-tauri")
            .join("target")
            .join("debug")
            .join(binary_name),
    ]
}

#[cfg(target_os = "windows")]
fn mcp_binary_name() -> &'static str {
    "fablecraft-mcp.exe"
}

#[cfg(not(target_os = "windows"))]
fn mcp_binary_name() -> &'static str {
    "fablecraft-mcp"
}

fn home_directory() -> AppResult<PathBuf> {
    env::var_os("HOME").map(PathBuf::from).ok_or_else(|| {
        AppError::not_found(
            "home_directory_missing",
            "Fablecraft could not find the current home directory.",
        )
    })
}

fn claude_desktop_config_path() -> AppResult<PathBuf> {
    Ok(home_directory()?
        .join("Library")
        .join("Application Support")
        .join("Claude")
        .join("claude_desktop_config.json"))
}

fn codex_config_path() -> AppResult<PathBuf> {
    Ok(home_directory()?.join(".codex").join("config.toml"))
}

fn read_optional_text_file(path: &Path) -> AppResult<Option<String>> {
    match fs::read_to_string(path) {
        Ok(contents) => Ok(Some(contents)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(AppError::from(error)),
    }
}

fn write_text_file(path: &Path, contents: &str, previous: Option<&str>) -> AppResult<()> {
    // Follow an existing config symlink so replacing the file preserves the link.
    let target = if path.exists() {
        path.canonicalize()?
    } else {
        path.to_owned()
    };
    let parent = target.parent().unwrap();
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    if let Ok(metadata) = fs::metadata(&target) {
        temp.as_file().set_permissions(metadata.permissions())?;
    }
    temp.write_all(contents.as_bytes())?;
    temp.as_file().sync_all()?;
    if read_optional_text_file(path)?.as_deref() != previous {
        return Err(AppError::conflict(
            "integration_config_changed",
            "The client configuration changed. Retry the connection.",
        ));
    }
    temp.persist(&target).map_err(|e| e.error)?;
    Ok(())
}

fn update_claude_config_contents(contents: Option<&str>, binary_path: &Path) -> AppResult<String> {
    let mut parsed = match contents {
        Some(contents) if !contents.trim().is_empty() => parse_claude_config(contents)?,
        _ => JsonValue::Object(JsonMap::new()),
    };

    let root = parsed.as_object_mut().ok_or_else(|| {
        AppError::invalid_input(
            "claude_config_invalid",
            "Claude Desktop config must be a JSON object.",
        )
    })?;

    let mcp_servers = root
        .entry("mcpServers".to_string())
        .or_insert_with(|| JsonValue::Object(JsonMap::new()))
        .as_object_mut()
        .ok_or_else(|| {
            AppError::invalid_input(
                "claude_config_invalid",
                "Claude Desktop mcpServers must be an object.",
            )
        })?;

    let server = mcp_servers
        .entry("fablecraft")
        .or_insert_with(|| serde_json::json!({"args": [], "env": {}}))
        .as_object_mut()
        .ok_or_else(|| {
            AppError::invalid_input(
                "claude_config_invalid",
                "Fablecraft server settings must be an object.",
            )
        })?;
    server.insert("command".into(), binary_path.display().to_string().into());

    serde_json::to_string_pretty(&parsed).map_err(|error| {
        AppError::storage(
            "claude_config_serialize_failed",
            "Fablecraft could not serialize the Claude Desktop config.",
            Some(error.to_string()),
        )
    })
}

fn update_codex_config_contents(contents: Option<&str>, binary_path: &Path) -> AppResult<String> {
    let mut doc = parse_codex_config(contents.unwrap_or_default())?;
    let mut table: &mut dyn toml_edit::TableLike = doc.as_table_mut();
    for key in ["mcp_servers", "fablecraft"] {
        let entry = table
            .entry(key)
            .or_insert(toml_edit::Item::Table(toml_edit::Table::new()));
        table = entry.as_table_like_mut().ok_or_else(|| {
            AppError::invalid_input(
                "codex_config_invalid",
                "Codex MCP server settings must be tables.",
            )
        })?;
    }
    if table.get("enabled").and_then(|v| v.as_bool()) == Some(false) {
        table.insert("enabled", toml_edit::value(true));
    }
    table.insert(
        "command",
        toml_edit::value(binary_path.display().to_string()),
    );
    Ok(doc.to_string())
}

fn parse_codex_config(contents: &str) -> AppResult<DocumentMut> {
    contents.parse().map_err(|error| {
        AppError::invalid_input(
            "codex_config_parse_failed",
            format!("Codex config could not be parsed: {error}"),
        )
    })
}

fn parse_claude_config(contents: &str) -> AppResult<JsonValue> {
    serde_json::from_str(contents).map_err(|error| {
        AppError::invalid_input(
            "claude_config_parse_failed",
            format!("Claude Desktop config could not be parsed: {error}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn adds_fablecraft_to_claude_config_without_removing_preferences() {
        let contents = r#"{
  "preferences": {
    "sidebarMode": "chat"
  }
}"#;

        let updated = update_claude_config_contents(
            Some(contents),
            Path::new("/Applications/Fablecraft.app/Contents/MacOS/fablecraft-mcp"),
        )
        .expect("config should serialize");

        assert!(updated.contains("\"preferences\""));
        assert!(updated.contains("\"mcpServers\""));
        assert!(updated.contains("\"fablecraft\""));
    }

    #[test]
    fn adds_fablecraft_to_codex_config_without_removing_existing_servers() {
        let contents = r#"
[mcp_servers.linear]
url = "https://mcp.linear.app/mcp"
"#;

        let updated = update_codex_config_contents(
            Some(contents),
            Path::new("/Applications/Fablecraft.app/Contents/MacOS/fablecraft-mcp"),
        )
        .expect("config should serialize");

        assert!(updated.contains("[mcp_servers.linear]"));
        assert!(updated.contains("[mcp_servers.fablecraft]"));
        assert!(updated
            .contains("command = \"/Applications/Fablecraft.app/Contents/MacOS/fablecraft-mcp\""));
    }

    #[test]
    fn migrates_checkout_paths_once_and_preserves_client_options() {
        let bundle = Path::new("/Applications/Fablecraft.app/Contents/MacOS/fablecraft-mcp");
        let legacy = "/dev/fablecraft/src-tauri/target/release/fablecraft-mcp";
        for (client, initial) in [
            (Client::Claude, format!(r#"{{"mcpServers":{{"fablecraft":{{"command":"{legacy}","env":{{"KEEP":"yes"}}}}}}}}"#)),
            (Client::Codex, format!("[mcp_servers.fablecraft]\ncommand = '{legacy}'\n[mcp_servers.fablecraft.env]\nKEEP = 'yes'\n")),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let config = dir.path().join("config");
            fs::write(&config, &initial).unwrap();
            let status = reconcile_config(client, &config, Some(bundle), false).unwrap();
            assert!(status.repaired && status.enabled);
            let updated = fs::read_to_string(&config).unwrap();
            assert!(updated.contains("KEEP") && updated.contains(bundle.to_str().unwrap()));
            assert!(!updated.contains(legacy));
            assert!(!reconcile_config(client, &config, Some(bundle), false).unwrap().repaired);
            assert_eq!(fs::read_to_string(&config).unwrap(), updated);
        }
    }

    #[test]
    fn status_leaves_absent_custom_and_malformed_configs_alone() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        let bundle = Some(Path::new(
            "/Applications/Fablecraft.app/Contents/MacOS/fablecraft-mcp",
        ));
        assert!(
            !reconcile_config(Client::Codex, &config, bundle, false)
                .unwrap()
                .enabled
        );
        assert!(!config.exists());
        let custom = "[mcp_servers.fablecraft]\ncommand = 'custom-wrapper' # fablecraft-mcp\n";
        fs::write(&config, custom).unwrap();
        let status = reconcile_config(Client::Codex, &config, bundle, false).unwrap();
        assert!(status.needs_repair && !status.enabled && !status.repaired);
        assert_eq!(fs::read_to_string(&config).unwrap(), custom);
        fs::write(&config, "[").unwrap();
        assert!(reconcile_config(Client::Codex, &config, bundle, true).is_err());
        assert_eq!(fs::read_to_string(&config).unwrap(), "[");
    }

    #[test]
    fn disabled_codex_requires_explicit_enable() {
        let config_dir = tempfile::tempdir().unwrap();
        let config = config_dir.path().join("config.toml");
        let binary = Some(Path::new(
            "/Applications/Fablecraft.app/Contents/MacOS/fablecraft-mcp",
        ));
        let disabled = "[mcp_servers.fablecraft]\ncommand='/dev/src-tauri/target/debug/fablecraft-mcp'\nenabled=false\n";
        fs::write(&config, disabled).unwrap();
        assert!(
            !reconcile_config(Client::Codex, &config, binary, false)
                .unwrap()
                .enabled
        );
        assert_eq!(fs::read_to_string(&config).unwrap(), disabled);
        assert!(
            reconcile_config(Client::Codex, &config, binary, true)
                .unwrap()
                .enabled
        );
        assert!(
            reconcile_config(Client::Codex, &config, binary, false)
                .unwrap()
                .enabled
        );
    }

    #[test]
    fn includes_release_binary_when_searching_from_repo_root() {
        let candidates = binary_candidates_from_directory(
            Path::new("/Users/callum/Developer/fablecraft"),
            "fablecraft-mcp",
        );

        assert!(candidates.contains(
            &Path::new(
                "/Users/callum/Developer/fablecraft/src-tauri/target/release/fablecraft-mcp"
            )
            .to_path_buf()
        ));
    }

    #[test]
    fn includes_release_binary_when_searching_from_src_tauri_directory() {
        let candidates = binary_candidates_from_directory(
            Path::new("/Users/callum/Developer/fablecraft/src-tauri"),
            "fablecraft-mcp",
        );

        assert!(candidates.contains(
            &Path::new(
                "/Users/callum/Developer/fablecraft/src-tauri/target/release/fablecraft-mcp"
            )
            .to_path_buf()
        ));
    }

    #[test]
    fn codex_entry_preserves_existing_fablecraft_command_after_update() {
        let contents = r#"
[mcp_servers.fablecraft]
command = "/old/path/fablecraft-mcp"
args = []

[mcp_servers.linear]
url = "https://mcp.linear.app/mcp"
"#;

        let updated =
            update_codex_config_contents(Some(contents), Path::new("/new/path/fablecraft-mcp"))
                .expect("config should serialize");

        assert!(updated.contains("[mcp_servers.linear]"));
        assert!(updated.contains("command = \"/new/path/fablecraft-mcp\""));
        assert!(!updated.contains("/old/path/fablecraft-mcp"));
    }

    #[test]
    fn update_claude_config_rejects_non_object_root() {
        let contents = "[\"not\", \"an\", \"object\"]";

        let error = update_claude_config_contents(
            Some(contents),
            Path::new("/Applications/Fablecraft.app/Contents/MacOS/fablecraft-mcp"),
        )
        .expect_err("non-object roots should be rejected");

        assert_eq!(error.to_payload().code, "claude_config_invalid");
    }

    #[test]
    fn codex_config_escapes_quotes_in_paths() {
        let updated =
            update_codex_config_contents(None, Path::new("/some/path/with\"quote/fablecraft-mcp"))
                .expect("config should serialize");

        let doc = parse_codex_config(&updated).unwrap();
        assert_eq!(
            doc["mcp_servers"]["fablecraft"]["command"].as_str(),
            Some("/some/path/with\"quote/fablecraft-mcp")
        );
    }
}

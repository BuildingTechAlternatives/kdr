use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

fn profile_root() -> Option<PathBuf> {
    let configured = env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
    let home = || env::var_os("HOME").map(PathBuf::from).map(|path| path.join(".local/share"));
    // Windows has no HOME by default: keep profiles next to the other app data
    let local = || env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|path| path.is_absolute());
    configured.or_else(home).or_else(local).map(|base| base.join("kdr/profiles"))
}

pub fn home_for(cli: &str, profile: Option<&str>) -> Option<PathBuf> {
    let id = profile?;
    if !matches!(cli, "claude" | "codex")
        || id.len() > 60
        || !id.starts_with("profile_")
        || id.len() <= "profile_".len()
        || !id.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
    {
        return None;
    }
    Some(profile_root()?.join(cli).join(id))
}

fn private_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

fn prepare_codex_home(path: &Path) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path.join("config.toml")) {
        Ok(mut file) => file.write_all(b"cli_auth_credentials_store = \"file\"\n"),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn launch_prefix(cli: &str, profile: &str) -> Result<String, String> {
    let path = home_for(cli, Some(profile)).ok_or("Unknown CLI profile.")?;
    private_directory(&path).map_err(|error| format!("Could not create the profile folder: {error}"))?;
    if cli == "codex" {
        prepare_codex_home(&path).map_err(|error| format!("Could not prepare the Codex profile: {error}"))?;
    }
    let path = path.to_str().ok_or("The profile folder path is not valid UTF-8.")?;
    let quoted = path.replace('\'', "'\\''");
    let (key, clear) = match cli {
        "claude" => ("CLAUDE_CONFIG_DIR",
            "-u ANTHROPIC_API_KEY -u ANTHROPIC_AUTH_TOKEN -u CLAUDE_CODE_OAUTH_TOKEN -u CLAUDE_CODE_USE_BEDROCK -u CLAUDE_CODE_USE_VERTEX -u CLAUDE_CODE_USE_FOUNDRY"),
        "codex" => ("CODEX_HOME",
            "-u OPENAI_API_KEY -u CODEX_API_KEY -u OPENAI_ACCESS_TOKEN -u OPENAI_IDENTITY_TOKEN_FILE -u OPENAI_WORKLOAD_IDENTITY_CONFIG"),
        _ => return Err("This CLI does not support isolated profiles.".into()),
    };
    Ok(format!("env {clear} {key}='{quoted}' "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_ids_cannot_select_arbitrary_directories() {
        assert!(home_for("codex", Some("profile_demo123")).unwrap().ends_with("codex/profile_demo123"));
        assert!(home_for("codex", Some("profile_../../.ssh")).is_none());
        assert!(home_for("shell", Some("profile_demo123")).is_none());
        assert!(home_for("claude", None).is_none());
    }
}

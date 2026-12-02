use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=ONYX_CURSEFORGE_API_KEY");

    let env_local = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(".env.local");
    println!("cargo:rerun-if-changed={}", env_local.display());

    // Respect explicit process environment variable first.
    if let Ok(val) = std::env::var("ONYX_CURSEFORGE_API_KEY") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            println!("cargo:rustc-env=ONYX_CURSEFORGE_API_KEY={trimmed}");
            return;
        }
    }

    // Fallback to gitignored .env.local in the workspace root.
    if let Ok(contents) = std::fs::read_to_string(&env_local) {
        for raw_line in contents.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("ONYX_CURSEFORGE_API_KEY=") {
                let val = rest.trim().trim_matches('"').trim_matches('\'');
                if !val.is_empty() {
                    println!("cargo:rustc-env=ONYX_CURSEFORGE_API_KEY={val}");
                    return;
                }
            }
        }
    }
}

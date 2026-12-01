use std::{env, fs, path::PathBuf};

/// Set `DISKMANAGER_REQUIRE_ADMIN=1` when building a release that should always
/// start elevated. It is off by default because a `requireAdministrator` binary
/// cannot be spawned by a non-elevated `tauri dev` (Windows returns error 740).
const ADMIN_ENV: &str = "DISKMANAGER_REQUIRE_ADMIN";

fn main() {
    println!("cargo:rerun-if-env-changed={ADMIN_ENV}");
    println!("cargo:rerun-if-changed=windows/app.manifest.in");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_os == "windows" && target_env == "msvc" {
        embed_manifest_everywhere();
        let windows = tauri_build::WindowsAttributes::new_without_app_manifest();
        tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
            .expect("failed to run tauri-build");
    } else {
        tauri_build::build();
    }
}

/// tauri-build only embeds its manifest into `[[bin]]` targets, so `cargo test`
/// binaries miss the Common-Controls v6 dependency and die on startup with
/// STATUS_ENTRYPOINT_NOT_FOUND. Passing the manifest as a plain link argument
/// applies it to every artifact of this package, tests included.
fn embed_manifest_everywhere() {
    let require_admin = matches!(
        env::var(ADMIN_ENV).as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    );
    let level = if require_admin {
        "requireAdministrator"
    } else {
        "asInvoker"
    };

    let template = fs::read_to_string("windows/app.manifest.in").expect("read manifest template");
    let manifest = template.replace("{{EXECUTION_LEVEL}}", level);

    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("app.manifest");
    fs::write(&out, manifest).expect("write manifest");

    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", out.display());
    // Without this the linker may also merge in its own default UAC fragment.
    println!("cargo:rustc-link-arg=/MANIFESTUAC:NO");
}

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn find_rc_exe(arch_dir: &str) -> Option<PathBuf> {
    if let Ok(out) = Command::new("rc.exe").arg("/?").output()
        && (out.status.success() || !out.stdout.is_empty() || !out.stderr.is_empty())
    {
        return Some(PathBuf::from("rc.exe"));
    }

    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = fs::read_dir(kits_bin).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path().join(arch_dir).join("rc.exe"))
        .filter(|p| p.is_file())
        .collect();
    versions.sort();
    versions.pop()
}

fn resolve_git_sha() -> String {
    if let Ok(val) = env::var("CINDER_GIT_SHA") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    if let Ok(out) = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        && out.status.success()
    {
        let sha = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if !sha.is_empty() {
            return sha;
        }
    }
    "dev".to_owned()
}

fn main() {
    println!("cargo:rerun-if-changed=assets/cinder.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CINDER_GIT_SHA");
    let git_sha = resolve_git_sha();
    println!("cargo:rustc-env=CINDER_GIT_SHA={git_sha}");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }

    let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    let ico_path = PathBuf::from(&manifest_dir).join("assets/cinder.ico");
    if !ico_path.is_file() {
        return;
    }

    let arch_dir = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };
    let Some(rc_exe) = find_rc_exe(arch_dir) else {
        panic!("cinder icon build failed: rc.exe not found in PATH or Windows Kits 10");
    };

    let major = env::var("CARGO_PKG_VERSION_MAJOR").unwrap_or_else(|_| "0".to_owned());
    let minor = env::var("CARGO_PKG_VERSION_MINOR").unwrap_or_else(|_| "1".to_owned());
    let patch = env::var("CARGO_PKG_VERSION_PATCH").unwrap_or_else(|_| "0".to_owned());
    let pkg_ver = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_owned());
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR set by cargo"));
    let rc_path = out_dir.join("cinder.rc");
    let res_path = out_dir.join("cinder.res");
    let ico_escaped = ico_path.to_string_lossy().replace('\\', "/");
    let rc_body = format!(
        r#"1 ICON "{ico_escaped}"

1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "TavernTrace"
            VALUE "FileDescription", "cinder - Hearthstone Battlegrounds Companion & Overlay"
            VALUE "FileVersion", "{pkg_ver}"
            VALUE "InternalName", "cinder"
            VALUE "OriginalFilename", "cinder.exe"
            VALUE "ProductName", "cinder"
            VALUE "ProductVersion", "{pkg_ver}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );
    fs::write(&rc_path, rc_body).expect("writing cinder.rc");

    let output = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .output()
        .unwrap_or_else(|e| panic!("failed to launch {}: {e}", rc_exe.display()));
    if !output.status.success() {
        panic!(
            "rc.exe failed with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }

    println!("cargo:rustc-link-arg-bin=cinder={}", res_path.display());
}

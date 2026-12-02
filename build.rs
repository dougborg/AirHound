use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn main() {
    // Watch package inputs AND Git metadata (worktrees have external gitdirs).
    // Missing Git metadata is explicitly unknown, never presented as clean.
    println!("cargo:rerun-if-changed=.");
    // An unpacked source archive can live inside an unrelated checkout. Git's
    // upward search must not attribute that enclosing repository to this crate.
    if git(&["ls-files", "--error-unmatch", "Cargo.toml"]).is_none() {
        println!("cargo:rustc-env=AIRHOUND_FIRMWARE_REVISION=unknown");
        println!("cargo:rustc-env=AIRHOUND_FIRMWARE_DIRTY=unknown");
        return;
    }
    for path in ["HEAD", "index", "refs", "packed-refs"] {
        if let Some(path) = git(&["rev-parse", "--git-path", path]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    if let Some(reference) = git(&["symbolic-ref", "-q", "HEAD"]) {
        if let Some(path) = git(&["rev-parse", "--git-path", &reference]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    let revision = git(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let dirty = git(&["status", "--porcelain", "--untracked-files=normal"])
        .map(|status| if status.is_empty() { "false" } else { "true" })
        .unwrap_or("unknown");
    println!("cargo:rustc-env=AIRHOUND_FIRMWARE_REVISION={revision}");
    println!("cargo:rustc-env=AIRHOUND_FIRMWARE_DIRTY={dirty}");
}

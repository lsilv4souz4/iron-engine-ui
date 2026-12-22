//! Where and how the desktop gallery writes the run telemetry.
//!
//! One file per run, `iron-gallery-<platform>-<yyyymmdd-hhmmss>-<pid>.json`
//! (UTC start time), written once when the session ends (window closed or
//! probe finished). Folder: `--telemetry-dir=<folder>`; otherwise
//! `target/telemetry/` when the working folder is the repository; otherwise
//! `telemetry/` next to the executable. A program in a `bin` folder
//! (`cargo install`) uses the user data folder: other programs live there.
use iron_engine_ui::core::telemetry::TelemetryRecorder;
use std::path::{Path, PathBuf};

/// Default telemetry folder for the working folder `cwd`. `data_root` is the
/// platform's user data folder (`OsFamily::user_data_root`).
pub fn default_dir(cwd: &Path, exe: Option<&Path>, data_root: Option<&Path>) -> PathBuf {
    let repo =
        cwd.join("Cargo.toml").is_file() && cwd.join("examples").join("iron-gallery").is_dir();
    if repo {
        return cwd.join("target").join("telemetry");
    }
    if let Some(app) = exe.and_then(app_bundle_name) {
        let base = data_root.map_or_else(std::env::temp_dir, Path::to_path_buf);
        return base.join(app).join("telemetry");
    }
    let installed = exe
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .is_some_and(|dir| dir == "bin");
    if installed {
        let base = data_root.map_or_else(std::env::temp_dir, Path::to_path_buf);
        return base.join("Iron Gallery").join("telemetry");
    }
    exe.and_then(Path::parent)
        .map_or_else(|| cwd.join("telemetry"), |dir| dir.join("telemetry"))
}

/// Name of the `.app` (without the extension) when `exe` is in `<Name>.app/Contents/MacOS/`.
fn app_bundle_name(exe: &Path) -> Option<String> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    let is_bundle = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle.extension()? == "app";
    is_bundle
        .then(|| bundle.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .flatten()
}

/// `yyyymmdd-hhmmss` (UTC) of an instant in ms since 1970, without date crates.
pub fn utc_stamp(unix_ms: u64) -> String {
    let secs = unix_ms / 1000;
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    // Howard Hinnant, "civil_from_days".
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

/// File name of the run.
pub fn file_name(platform: &str, started_unix_ms: u64, pid: u32) -> String {
    format!(
        "iron-gallery-{platform}-{}-{pid}.json",
        utc_stamp(started_unix_ms)
    )
}

/// Code revision: `IRON_GIT_COMMIT` (run time or build time), otherwise the
/// one read from `.git` in the working folder (repository or worktree),
/// without running git.
pub fn git_commit(cwd: &Path) -> Option<String> {
    std::env::var("IRON_GIT_COMMIT")
        .ok()
        .or_else(|| option_env!("IRON_GIT_COMMIT").map(str::to_owned))
        .filter(|c| !c.trim().is_empty())
        .or_else(|| git_head(cwd))
}

fn git_head(cwd: &Path) -> Option<String> {
    let dot_git = cwd.join(".git");
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else {
        let link = std::fs::read_to_string(&dot_git).ok()?;
        let target = link.trim().strip_prefix("gitdir:")?.trim();
        cwd.join(target)
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    let Some(reference) = head.strip_prefix("ref:").map(str::trim) else {
        return Some(head.chars().take(12).collect());
    };
    // A worktree keeps its branches in the common directory.
    let common = std::fs::read_to_string(git_dir.join("commondir"))
        .ok()
        .map(|c| git_dir.join(c.trim()))
        .unwrap_or_else(|| git_dir.clone());
    for dir in [&git_dir, &common] {
        if let Ok(hash) = std::fs::read_to_string(dir.join(reference)) {
            return Some(hash.trim().chars().take(12).collect());
        }
    }
    let packed = std::fs::read_to_string(common.join("packed-refs")).ok()?;
    packed
        .lines()
        .filter_map(|line| line.split_once(' '))
        .find(|(_, name)| *name == reference)
        .map(|(hash, _)| hash.chars().take(12).collect())
}

/// Hooks the file write to the end of the `telemetry` session.
pub fn write_on_finish(telemetry: &TelemetryRecorder, dir: PathBuf) {
    let name = file_name(
        std::env::consts::OS,
        telemetry.started_unix_ms(),
        std::process::id(),
    );
    telemetry.set_on_finish(move |json| {
        let path = dir.join(&name);
        let written = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, json));
        match written {
            Ok(()) => println!("Telemetry written to {}", path.display()),
            Err(error) => eprintln!("Telemetry: could not write {}: {error}", path.display()),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_are_utc_calendar_dates() {
        assert_eq!(utc_stamp(0), "19700101-000000");
        // 2026-10-21 13:45:07 UTC.
        assert_eq!(utc_stamp(1_792_590_307_000), "20261021-134507");
        // Leap day.
        assert_eq!(utc_stamp(1_709_164_800_000), "20240229-000000");
        assert_eq!(
            file_name("windows", 0, 42),
            "iron-gallery-windows-19700101-000000-42.json"
        );
    }

    #[test]
    fn the_repository_keeps_runs_under_target() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        assert!(default_dir(&repo, None, None).ends_with("target/telemetry"));
        let elsewhere = std::env::temp_dir();
        let exe = elsewhere.join("app").join("iron-gallery.exe");
        assert_eq!(
            default_dir(&elsewhere, Some(&exe), None),
            elsewhere.join("app").join("telemetry")
        );
    }

    #[test]
    fn an_installed_program_writes_to_the_user_data_folder() {
        let elsewhere = std::env::temp_dir();
        let exe = elsewhere.join(".cargo").join("bin").join("iron-gallery");
        let data = elsewhere.join("data");
        assert_eq!(
            default_dir(&elsewhere, Some(&exe), Some(&data)),
            data.join("Iron Gallery").join("telemetry")
        );
    }

    #[test]
    fn inside_a_mac_app_bundle_runs_go_to_the_user_data_folder() {
        let elsewhere = std::env::temp_dir();
        let exe = elsewhere
            .join("Iron Gallery.app")
            .join("Contents")
            .join("MacOS")
            .join("iron-gallery");
        let data = elsewhere.join("Application Support");
        assert_eq!(
            default_dir(&elsewhere, Some(&exe), Some(&data)),
            data.join("Iron Gallery").join("telemetry")
        );
        // Never inside the bundle, even without a data folder.
        assert!(!default_dir(&elsewhere, Some(&exe), None)
            .starts_with(elsewhere.join("Iron Gallery.app")));
    }
}

//! Best-effort durable logging.
//!
//! Writes UTC-timestamped lines to `~/Library/Logs/Shelfmark/shelfmark.log`
//! and rotates by size (`shelfmark.log`, `.1`, `.2`) so the log can never grow
//! without bound. The implementation is dependency-free on purpose: the release
//! profile uses `panic = "abort"`, so the panic hook must write and flush
//! synchronously instead of handing work to a background thread.
//!
//! Logging never takes the app down. A failed write falls back to stderr and is
//! otherwise ignored, and the panic hook uses `try_lock` so a panic raised while
//! the log lock is held cannot deadlock the process.
//!
//! Privacy: document contents are never logged. Paths appear only when a read
//! or write fails, and only the path needed to diagnose that failure.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Rotate once the active file would exceed this size.
pub const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
/// Active log plus two rotated generations.
pub const MAX_LOG_FILES: usize = 3;

const LOG_FILE_NAME: &str = "shelfmark.log";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    fn label(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

static LOGGER: OnceLock<Logger> = OnceLock::new();

/// `~/Library/Logs/Shelfmark`, or a relative fallback when `HOME` is unset.
pub fn log_dir() -> PathBuf {
    log_dir_from(std::env::var_os("HOME"))
}

fn log_dir_from(home: Option<OsString>) -> PathBuf {
    home.map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Library/Logs/Shelfmark")
}

/// Create the log directory, install the panic hook, and record the launch
/// line. Call once, as early as possible in `main`.
pub fn init() {
    let logger = Logger::new(log_dir(), MAX_LOG_BYTES, MAX_LOG_FILES);
    if LOGGER.set(logger).is_err() {
        return;
    }
    install_panic_hook();
    info(format!("Shelfmark {} started", env!("CARGO_PKG_VERSION")));
}

pub fn info(message: impl AsRef<str>) {
    log(Level::Info, message.as_ref());
}

pub fn warn(message: impl AsRef<str>) {
    log(Level::Warn, message.as_ref());
}

pub fn error(message: impl AsRef<str>) {
    log(Level::Error, message.as_ref());
}

fn log(level: Level, message: &str) {
    if let Some(logger) = LOGGER.get() {
        logger.write(level, message);
    }
}

fn format_line(level: Level, message: &str) -> String {
    format!(
        "{} {} {message}\n",
        format_timestamp(SystemTime::now()),
        level.label()
    )
}

fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|location| format!("{}:{}", location.file(), location.line()))
            .unwrap_or_else(|| "unknown location".to_string());
        let payload = if let Some(message) = info.payload().downcast_ref::<&str>() {
            (*message).to_string()
        } else if let Some(message) = info.payload().downcast_ref::<String>() {
            message.clone()
        } else {
            "non-string panic payload".to_string()
        };
        if let Some(logger) = LOGGER.get() {
            logger.write_panicking(&format!("panic at {location}: {payload}"));
        }
        previous(info);
    }));
}

struct Logger {
    dir: PathBuf,
    max_bytes: u64,
    keep: usize,
    lock: Mutex<()>,
}

impl Logger {
    fn new(dir: PathBuf, max_bytes: u64, keep: usize) -> Self {
        let _ = fs::create_dir_all(&dir);
        Self {
            dir,
            max_bytes,
            keep: keep.max(1),
            lock: Mutex::new(()),
        }
    }

    fn path(&self) -> PathBuf {
        self.dir.join(LOG_FILE_NAME)
    }

    fn write(&self, level: Level, message: &str) {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.append(&format_line(level, message));
    }

    /// Panic path: never block on the lock. If it is held, the panic is
    /// written to stderr so it still reaches the console before the abort.
    fn write_panicking(&self, message: &str) {
        let line = format_line(Level::Error, message);
        match self.lock.try_lock() {
            Ok(_guard) => self.append(&line),
            Err(_) => {
                let _ = io::stderr().write_all(line.as_bytes());
            }
        }
    }

    fn append(&self, line: &str) {
        let path = self.path();
        let _ = fs::create_dir_all(&self.dir);
        self.rotate_if_needed(&path, line.len() as u64);
        let written = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut file| {
                file.write_all(line.as_bytes())?;
                file.flush()
            });
        if written.is_err() {
            let _ = io::stderr().write_all(line.as_bytes());
        }
    }

    fn rotate_if_needed(&self, path: &Path, incoming: u64) {
        let Ok(metadata) = fs::metadata(path) else {
            return;
        };
        if metadata.len().saturating_add(incoming) <= self.max_bytes {
            return;
        }
        if self.keep <= 1 {
            let _ = fs::remove_file(path);
            return;
        }
        let _ = fs::remove_file(rotated_path(path, self.keep - 1));
        for index in (1..self.keep - 1).rev() {
            let _ = fs::rename(rotated_path(path, index), rotated_path(path, index + 1));
        }
        let _ = fs::rename(path, rotated_path(path, 1));
    }
}

fn rotated_path(path: &Path, index: usize) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| LOG_FILE_NAME.to_string());
    path.with_file_name(format!("{name}.{index}"))
}

/// UTC ISO-8601 with millisecond precision, e.g. `2026-12-11T13:03:50.123Z`.
fn format_timestamp(time: SystemTime) -> String {
    let since_epoch = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = since_epoch.as_secs();
    let millis = since_epoch.subsec_millis();
    let days = (seconds / 86_400) as i64;
    let remaining = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        remaining / 3_600,
        (remaining % 3_600) / 60,
        remaining % 60
    )
}

/// Howard Hinnant's civil-from-days algorithm, valid for any Unix day count.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 {
        (mp + 3) as u32
    } else {
        (mp - 9) as u32
    };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_dir(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("shelfmark-logging-{tag}-{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn log_dir_lives_under_home() {
        assert_eq!(
            log_dir_from(Some(OsString::from("/Users/example"))),
            PathBuf::from("/Users/example/Library/Logs/Shelfmark")
        );
        assert_eq!(
            log_dir_from(None),
            PathBuf::from("./Library/Logs/Shelfmark")
        );
    }

    #[test]
    fn timestamps_are_utc_iso_8601() {
        assert_eq!(format_timestamp(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            format_timestamp(UNIX_EPOCH + Duration::from_millis(1_700_000_000_123)),
            "2023-11-14T22:13:20.123Z"
        );
        assert_eq!(
            format_timestamp(UNIX_EPOCH + Duration::from_millis(1_798_761_599_999)),
            "2026-12-31T23:59:59.999Z"
        );
    }

    #[test]
    fn rotation_keeps_a_bounded_number_of_files() {
        let dir = temp_dir("rotate");
        let logger = Logger::new(dir.clone(), 120, 3);

        for index in 0..20 {
            logger.write(Level::Info, &format!("rotation test line {index}"));
        }

        assert!(dir.join("shelfmark.log").exists());
        assert!(dir.join("shelfmark.log.1").exists());
        assert!(dir.join("shelfmark.log.2").exists());
        assert!(!dir.join("shelfmark.log.3").exists());

        for name in ["shelfmark.log", "shelfmark.log.1", "shelfmark.log.2"] {
            let size = fs::metadata(dir.join(name)).unwrap().len();
            // A single line may push the file past the cap, never further.
            assert!(size < 200, "{name} grew to {size} bytes");
        }

        let newest = fs::read_to_string(dir.join("shelfmark.log")).unwrap();
        assert!(newest.contains("rotation test line 19"));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_single_generation_truncates_instead_of_rotating() {
        let dir = temp_dir("truncate");
        let logger = Logger::new(dir.clone(), 32, 1);

        for index in 0..5 {
            logger.write(Level::Warn, &format!("truncate line {index}"));
        }

        assert!(dir.join("shelfmark.log").exists());
        assert!(!dir.join("shelfmark.log.1").exists());

        fs::remove_dir_all(&dir).unwrap();
    }
}

//! Opt-in supervisor: validate a config snapshot, then restart a child bar.

use std::{
    fs,
    io::{self, Write},
    os::unix::{
        fs::MetadataExt,
        process::{CommandExt, ExitStatusExt},
    },
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::atomic::{AtomicI32, Ordering},
    thread,
    time::Duration,
};

use anyhow::Context;
use rs_yambar::Config;

const POLL_INTERVAL: Duration = Duration::from_millis(500);
const SHUTDOWN_GRACE: Duration = Duration::from_millis(250);
static SIGNAL: AtomicI32 = AtomicI32::new(0);

pub fn run(path: &Path) -> anyhow::Result<i32> {
    install_signal_handlers()?;
    let mut watch = ConfigWatch::new(path)?;
    if let Some(signal) = shutdown_signal() {
        return Ok(128 + signal);
    }
    let executable = std::env::current_exe()?;
    let mut child = BarChild::start(&executable, &watch.active)?;

    loop {
        if let Some(signal) = shutdown_signal() {
            child.stop(signal)?;
            return Ok(128 + signal);
        }
        if child.exited()? {
            let status = child.stop(libc::SIGTERM)?;
            return Ok(status
                .code()
                .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)));
        }

        match watch.check(path) {
            Ok(Some(source)) => {
                if shutdown_signal().is_some() {
                    continue;
                }
                eprintln!("configuration changed: restarting bar");
                child.stop(libc::SIGTERM)?;
                if let Some(signal) = shutdown_signal() {
                    return Ok(128 + signal);
                }
                child = BarChild::start(&executable, &source)?;
                watch.active = source;
            }
            Ok(None) => {}
            Err(err) => eprintln!("keeping current bar: {err:#}"),
        }
        thread::sleep(POLL_INTERVAL);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileStamp {
    fn read(path: &Path) -> io::Result<Self> {
        let metadata = fs::metadata(path)?;
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.size(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

struct ConfigWatch {
    seen: Option<FileStamp>,
    active: String,
}

impl ConfigWatch {
    fn new(path: &Path) -> anyhow::Result<Self> {
        let seen =
            Some(FileStamp::read(path).with_context(|| format!("checking {}", path.display()))?);
        Ok(Self {
            seen,
            active: read_valid_config(path)?,
        })
    }

    fn check(&mut self, path: &Path) -> anyhow::Result<Option<String>> {
        let metadata = FileStamp::read(path);
        let stamp = metadata.as_ref().ok().copied();
        if self.seen == stamp {
            return Ok(None);
        }
        self.seen = stamp;
        metadata.with_context(|| format!("checking {}", path.display()))?;
        let source = read_valid_config(path)?;
        if source == self.active {
            Ok(None)
        } else {
            Ok(Some(source))
        }
    }
}

fn read_valid_config(path: &Path) -> anyhow::Result<String> {
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    Config::from_toml_str(&source).with_context(|| format!("validating {}", path.display()))?;
    Ok(source)
}

extern "C" fn handle_signal(signal: libc::c_int) {
    // Preserve the first requested shutdown signal.
    let _ = SIGNAL.compare_exchange(0, signal, Ordering::Relaxed, Ordering::Relaxed);
}

fn shutdown_signal() -> Option<i32> {
    let signal = SIGNAL.load(Ordering::Relaxed);
    (signal != 0).then_some(signal)
}

fn install_signal_handlers() -> io::Result<()> {
    // The supervisor is single threaded. The handler only updates a lock-free
    // atomic; cleanup and forwarding happen in the normal control flow.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handle_signal as *const () as usize;
        libc::sigemptyset(&mut action.sa_mask);
        for signal in [libc::SIGINT, libc::SIGTERM] {
            if libc::sigaction(signal, &action, std::ptr::null_mut()) == -1 {
                return Err(io::Error::last_os_error());
            }
        }
    }
    Ok(())
}

struct BarChild {
    child: Child,
    reaped: bool,
}

impl BarChild {
    fn start(executable: &Path, source: &str) -> anyhow::Result<Self> {
        Self::start_command(&mut Command::new(executable), source)
    }

    fn start_command(command: &mut Command, source: &str) -> anyhow::Result<Self> {
        // Send the exact validated bytes so an edit between validation and
        // startup cannot cause the replacement bar to read a different config.
        command
            .args(["--config", "/proc/self/fd/0"])
            .env("RS_YAMBAR_WATCH_CHILD", "1")
            .stdin(Stdio::piped());
        let mut bar = Self::spawn(command)?;
        let mut stdin = bar
            .child
            .stdin
            .take()
            .context("missing child config pipe")?;
        stdin
            .write_all(source.as_bytes())
            .context("sending validated config to bar")?;
        drop(stdin);
        Ok(bar)
    }

    fn spawn(command: &mut Command) -> io::Result<Self> {
        // Only this bar and subprocesses it creates belong to this group.
        let child = command.process_group(0).spawn()?;
        Ok(Self {
            child,
            reaped: false,
        })
    }

    fn exited(&self) -> io::Result<bool> {
        // Observe an exit without reaping: the leader's PID keeps the process
        // group ID reserved until all cleanup signals have been sent.
        loop {
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            let result = unsafe {
                libc::waitid(
                    libc::P_PID,
                    self.child.id(),
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            if result == 0 {
                return Ok(unsafe { info.si_pid() } != 0);
            }
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::Interrupted {
                return Err(err);
            }
        }
    }

    fn signal_group(&self, signal: i32) -> io::Result<()> {
        let result = unsafe { libc::kill(-(self.child.id() as i32), signal) };
        if result == -1 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::ESRCH) {
                return Err(err);
            }
        }
        Ok(())
    }

    fn stop(&mut self, signal: i32) -> io::Result<ExitStatus> {
        self.signal_group(signal)?;
        thread::sleep(SHUTDOWN_GRACE);
        // Even if the bar already exited, scripts may still be alive.
        self.signal_group(libc::SIGKILL)?;
        let status = self.child.wait()?;
        self.reaped = true;
        Ok(status)
    }
}

impl Drop for BarChild {
    fn drop(&mut self) {
        if !self.reaped {
            if let Err(err) = self.stop(libc::SIGTERM) {
                eprintln!("failed to clean up watched bar: {err}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::PathBuf, time::Instant};

    fn replace(path: &Path, source: &str) {
        let replacement = path.with_extension("tmp");
        fs::write(&replacement, source).unwrap();
        fs::rename(replacement, path).unwrap();
    }

    fn config_path() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[bar]\nheight = 26\n").unwrap();
        (dir, path)
    }

    #[test]
    fn watches_atomic_saves_and_preserves_last_good_config() {
        let (_dir, path) = config_path();
        let mut watch = ConfigWatch::new(&path).unwrap();
        assert!(watch.check(&path).unwrap().is_none());

        replace(&path, "[bar]\nheight = 0\n");
        assert!(watch.check(&path).is_err());
        assert_eq!(watch.active, "[bar]\nheight = 26\n");
        assert!(watch.check(&path).unwrap().is_none());

        replace(&path, "[bar]\nheight = 32\n");
        let source = watch.check(&path).unwrap().unwrap();
        assert_eq!(source, "[bar]\nheight = 32\n");
        watch.active = source;
        replace(&path, "[bar]\nheight = 32\n");
        assert!(watch.check(&path).unwrap().is_none());
    }

    #[test]
    fn retries_after_config_reappears() {
        let (_dir, path) = config_path();
        let mut watch = ConfigWatch::new(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(watch.check(&path).is_err());
        assert!(watch.check(&path).unwrap().is_none());
        fs::write(&path, "[bar]\nheight = 42\n").unwrap();
        assert!(watch.check(&path).unwrap().is_some());
    }

    #[test]
    fn child_reads_the_exact_validated_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let executable = dir.path().join("child");
        fs::write(
            &executable,
            "#!/bin/sh\n[ \"$RS_YAMBAR_WATCH_CHILD\" = 1 ] || exit 1\n[ \"$1\" = --config ] || exit 2\ncat \"$2\" > \"$0.output\"\n",
        )
        .unwrap();
        let source = "[bar]\nheight = 42\n";
        let mut child =
            BarChild::start_command(Command::new("sh").arg(&executable), source).unwrap();
        let start = Instant::now();
        while !child.exited().unwrap() {
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(10));
        }
        assert!(child.stop(libc::SIGTERM).unwrap().success());
        assert_eq!(
            fs::read_to_string(executable.with_extension("output")).unwrap(),
            source
        );
    }

    #[test]
    fn observes_child_exit_and_preserves_exit_status() {
        let mut child = BarChild::spawn(Command::new("sh").args(["-c", "exit 7"])).unwrap();
        let start = Instant::now();
        while !child.exited().unwrap() {
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(child.stop(libc::SIGTERM).unwrap().code(), Some(7));
    }

    #[test]
    fn kills_subprocesses_in_its_own_group() {
        let dir = tempfile::tempdir().unwrap();
        let pidfile = dir.path().join("pid");
        let mut command = Command::new("sh");
        command.args([
            "-c",
            "trap '' TERM; sleep 60 & echo $! > \"$1\"; wait",
            "sh",
        ]);
        command.arg(&pidfile);
        let mut child = BarChild::spawn(&mut command).unwrap();
        let start = Instant::now();
        let pid = loop {
            if let Ok(pid) = fs::read_to_string(&pidfile) {
                if let Ok(pid) = pid.trim().parse::<i32>() {
                    break pid;
                }
            }
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(unsafe { libc::getpgid(pid) }, child.child.id() as i32);
        assert_eq!(
            child.stop(libc::SIGTERM).unwrap().signal(),
            Some(libc::SIGKILL)
        );
        let start = Instant::now();
        loop {
            // Orphaned descendants may briefly be zombies pending reaping.
            match fs::read_to_string(format!("/proc/{pid}/stat")) {
                Ok(stat)
                    if !stat
                        .rsplit_once(") ")
                        .is_some_and(|(_, rest)| rest.starts_with("Z ")) => {}
                _ => break,
            }
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(10));
        }
    }
}

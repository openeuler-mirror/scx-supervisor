// SPDX-License-Identifier: MulanPSL-2.0
use std::fs;
use std::io::Write;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use clap::Parser;
use scx_supervisord::config::{SupervisorConfig, DEFAULT_CONFIG_PATH, SCX_SUPERVISOR_VERSION};
use scx_supervisord::control::spawn_control_server;
use scx_supervisord::monitor::PolicyMonitor;
use scx_supervisord::signal::setup_shutdown_signal;

const MONITOR_INTERVAL: Duration = Duration::from_millis(500);

fn parse_log_level(level_str: &str) -> log::LevelFilter {
    match level_str.to_lowercase().as_str() {
        "trace" => log::LevelFilter::Trace,
        "debug" => log::LevelFilter::Debug,
        "info" => log::LevelFilter::Info,
        "warn" => log::LevelFilter::Warn,
        "error" => log::LevelFilter::Error,
        _ => log::LevelFilter::Info,
    }
}

/// 同时写文件 + stderr：文件用于持久存档，stderr 由 systemd/journald 捕获，
/// 使 `systemctl status` 能显示实时日志行。
fn init_logger(level: log::LevelFilter, log_file: Option<&str>) {
    use std::io::Write;

    // 若配置了日志文件，将文件写入与 stderr 合并为一个多路 writer
    if let Some(path) = log_file {
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            Ok(file) => {
                // 用 Arc<Mutex<>> 包裹文件，让 MultiWriter 实现 Send
                let file = std::sync::Arc::new(std::sync::Mutex::new(file));
                struct MultiWriter {
                    file: std::sync::Arc<std::sync::Mutex<std::fs::File>>,
                }
                impl Write for MultiWriter {
                    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                        let _ = std::io::stderr().write_all(buf);
                        if let Ok(mut f) = self.file.lock() {
                            let _ = f.write_all(buf);
                        }
                        Ok(buf.len())
                    }
                    fn flush(&mut self) -> std::io::Result<()> {
                        let _ = std::io::stderr().flush();
                        if let Ok(mut f) = self.file.lock() {
                            let _ = f.flush();
                        }
                        Ok(())
                    }
                }
                let mut builder = env_logger::Builder::from_default_env();
                builder.filter_level(level);
                builder.target(env_logger::Target::Pipe(Box::new(MultiWriter { file })));
                let _ = builder.try_init();
                return;
            }
            Err(e) => {
                eprintln!(
                    "WARN: failed to open log file '{}': {}, falling back to stderr",
                    path, e
                );
            }
        }
    }

    // 无日志文件或打开失败，直接写 stderr
    let mut builder = env_logger::Builder::from_default_env();
    builder.filter_level(level);
    let _ = builder.try_init();
}

/// scx-supervisord: scheduler policy process supervisor
#[derive(Parser, Debug)]
#[command(name = "scx-supervisord", version = SCX_SUPERVISOR_VERSION, about = "sched_ext policy process supervisor")]
struct Cli {
    /// Path to scx-supervisor.toml
    #[arg(short = 'c', long = "config", value_name = "FILE", default_value = DEFAULT_CONFIG_PATH)]
    config: String,
}

struct PidFileGuard {
    path: String,
    file: Option<fs::File>,
}

impl PidFileGuard {
    fn create(path: String) -> anyhow::Result<Self> {
        if let Some(parent) = Path::new(&path).parent() {
            fs::create_dir_all(parent)?;
        }

        let mut file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&path)?;

        let fd = file.as_raw_fd();
        let ret = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) };
        if ret != 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK)
                || err.raw_os_error() == Some(libc::EAGAIN)
            {
                return Err(anyhow::anyhow!(
                    "another scx-supervisord instance is already running"
                ));
            }
            return Err(anyhow::anyhow!(
                "failed to lock pid file '{}': {}",
                path,
                err
            ));
        }

        write!(file, "{}", std::process::id())?;

        Ok(Self {
            path,
            file: Some(file),
        })
    }
}

impl Drop for PidFileGuard {
    fn drop(&mut self) {
        // Closing the file releases the lock
        self.file = None;
        if let Err(e) = fs::remove_file(&self.path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                log::warn!("Failed removing pid file '{}': {}", self.path, e);
            }
        }
    }
}

fn run() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let config_path = cli.config;

    let config = SupervisorConfig::load_from_file(&config_path)?;
    init_logger(
        parse_log_level(&config.service.log_level),
        config.service.log_file.as_deref(),
    );

    log::info!("scx-supervisord {} starting", SCX_SUPERVISOR_VERSION);
    log::info!("Using config file: {}", config_path);
    let _pid_guard = PidFileGuard::create(config.service.pid_file.clone())?;

    let shutdown = setup_shutdown_signal()?;
    let socket_path = config.service.socket_path.clone();
    let socket_group = config.service.socket_group.clone();
    let monitor = Arc::new(Mutex::new(PolicyMonitor::new(config)));

    {
        let mut guard = monitor
            .lock()
            .map_err(|_| anyhow::anyhow!("monitor lock poisoned"))?;
        guard.start_initial_policy()?;
    }

    let control_thread = spawn_control_server(
        socket_path.clone(),
        config_path.clone(),
        Arc::clone(&monitor),
        Arc::clone(&shutdown),
        socket_group,
    )
    .map_err(|e| anyhow::anyhow!("failed starting control server: {}", e))?;

    while !shutdown.load(Ordering::Relaxed) {
        {
            let mut guard = monitor
                .lock()
                .map_err(|_| anyhow::anyhow!("monitor lock poisoned"))?;
            guard.tick()?;
            let snapshot = guard.snapshot();
            log::debug!(
                "status: state={:?} policy={:?} pid={:?} uptime_secs={:?} restart_count={} last_failure={:?}",
                snapshot.state,
                snapshot.policy_name,
                snapshot.pid,
                snapshot.uptime_secs,
                snapshot.restart_count,
                snapshot.last_failure,
            );
        }
        thread::sleep(MONITOR_INTERVAL);
    }

    log::info!("Shutdown signal received, stopping current policy");
    let stop_result = {
        let mut guard = monitor
            .lock()
            .map_err(|_| anyhow::anyhow!("monitor lock poisoned"))?;
        guard.shutdown()
    };

    if let Err(e) = control_thread.join() {
        log::warn!("control thread join failed: {:?}", e);
    }

    stop_result?;
    Ok(())
}

fn main() {
    match run() {
        Ok(()) => std::process::exit(0),
        Err(e) => {
            eprintln!("FATAL: {}", e);
            std::process::exit(1);
        }
    }
}

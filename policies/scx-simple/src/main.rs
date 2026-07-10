// SPDX-License-Identifier: MulanPSL-2.0
//! scx_simple — 独立的 Simple FIFO sched_ext 调度器
//!
//! 遵循策略二进制契约：
//!   1. 命令行: --config <path>
//!   2. 信号:   SIGTERM/SIGINT → 优雅退出
//!   3. 退出码: 0=正常, 1=配置错误, 2=BPF加载失败, 3=运行时错误

mod bpf_intf;
mod policy_contract;

include!(concat!(env!("OUT_DIR"), "/simple_skel.rs"));

use std::mem::MaybeUninit;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use clap::Parser;
use serde::Deserialize;

use policy_contract::{setup_shutdown_signal, StatusDocument, StatusReporter, StatusState};
use scx_utils::compat;
use scx_utils::{scx_ops_attach, scx_ops_load, scx_ops_open};
use scx_utils::{uei_exited, uei_report, UserExitInfo};
use serde::Serialize;
use serde_json::json;

const VERSION: &str = "v0.2.0";

#[derive(Serialize)]
struct SimpleStatus {
    version: String,
    slice_us: u64,
    nr_enqueued: u64,
    nr_dispatched: u64,
    nr_running: u64,
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  配置
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
struct SimpleConfig {
    /// 日志级别
    log_level: String,
    /// 日志文件路径；未设置时输出到 stderr
    log_file: Option<String>,
    /// 最大调度时间片（微秒）
    slice_us: u64,
}

impl Default for SimpleConfig {
    fn default() -> Self {
        Self {
            log_level: "info".to_string(),
            log_file: None,
            slice_us: 20000,
        }
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  BPF 调度器
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

struct SimpleBpfScheduler<'a> {
    skel: SimpleSkel<'a>,
    struct_ops: Option<libbpf_rs::Link>,
}

impl<'a> SimpleBpfScheduler<'a> {
    fn init(
        config: &SimpleConfig,
        open_object: &'a mut MaybeUninit<libbpf_rs::OpenObject>,
    ) -> Result<Self> {
        let skel_builder = SimpleSkelBuilder::default();
        let open_opts = None;
        let mut skel = scx_ops_open!(skel_builder, open_object, simple, open_opts)?;

        skel.struct_ops.simple_mut().exit_dump_len = 10240;
        let rodata = skel.maps.rodata_data.as_mut().unwrap();
        rodata.slice_ns = config.slice_us * 1000;

        skel.struct_ops.simple_mut().flags = *compat::SCX_OPS_ENQ_LAST;

        let mut skel = scx_ops_load!(skel, simple, uei)?;
        let struct_ops = scx_ops_attach!(skel, simple)?;

        Ok(Self {
            skel,
            struct_ops: Some(struct_ops),
        })
    }

    fn exited(&mut self) -> bool {
        uei_exited!(&self.skel, uei)
    }

    fn run(
        &mut self,
        shutdown: Arc<std::sync::atomic::AtomicBool>,
        slice_us: u64,
        reporter: &StatusReporter,
    ) -> Result<UserExitInfo> {
        let mut last_status_update = std::time::Instant::now();
        let status_interval = Duration::from_secs(10);

        while !shutdown.load(Ordering::Relaxed) && !self.exited() {
            let bss = self.skel.maps.bss_data.as_ref().unwrap();
            log::debug!(
                "Enqueued: {}, Dispatched: {}, Running: {}",
                bss.nr_enqueued,
                bss.nr_dispatched,
                bss.nr_running
            );

            // 周期性更新 status 文件（原子写入）
            if last_status_update.elapsed() >= status_interval {
                let status = SimpleStatus {
                    version: VERSION.to_string(),
                    slice_us,
                    nr_enqueued: bss.nr_enqueued,
                    nr_dispatched: bss.nr_dispatched,
                    nr_running: bss.nr_running,
                };
                let _ = reporter.write(&status_document(StatusState::Ready, &status));
                last_status_update = std::time::Instant::now();
            }

            thread::sleep(Duration::from_secs(1));
        }

        // detach scheduler
        let _ = self.struct_ops.take();
        uei_report!(&self.skel, uei)
    }
}

fn status_document(state: StatusState, status: &SimpleStatus) -> StatusDocument {
    StatusDocument::new(
        state,
        serde_json::to_value(status).unwrap_or_else(|_| json!({})),
    )
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  命令行解析
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// Simple FIFO sched_ext scheduler
#[derive(Parser, Debug)]
#[command(name = "scx_simple", version = VERSION, about = "Simple FIFO sched_ext scheduler")]
struct Cli {
    /// Path to TOML config file
    #[arg(short = 'c', long = "config", value_name = "FILE")]
    config: Option<String>,
}

fn load_config(path: Option<&str>) -> SimpleConfig {
    match path {
        Some(p) => {
            let content = match std::fs::read_to_string(p) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("FATAL: Cannot read config '{}': {}", p, e);
                    std::process::exit(1); // 退出码 1: 配置错误
                }
            };
            match toml::from_str::<SimpleConfig>(&content) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("FATAL: Cannot parse config '{}': {}", p, e);
                    std::process::exit(1);
                }
            }
        }
        None => {
            log::info!("No config file specified, using defaults");
            SimpleConfig::default()
        }
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  main
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

fn main() {
    // 1. 解析命令行
    let cli = Cli::parse();

    // 2. 加载配置
    let config = load_config(cli.config.as_deref());

    // 3. 初始化日志
    let log_level = match config.log_level.to_lowercase().as_str() {
        "trace" => log::LevelFilter::Trace,
        "debug" => log::LevelFilter::Debug,
        "info" => log::LevelFilter::Info,
        "warn" => log::LevelFilter::Warn,
        "error" => log::LevelFilter::Error,
        _ => log::LevelFilter::Info,
    };
    let mut log_builder = env_logger::Builder::from_default_env();
    log_builder.filter_level(log_level);
    if let Some(ref path) = config.log_file {
        if path.is_empty() {
            log_builder.init();
            run_policy(config);
            return;
        }
        if let Some(parent) = std::path::Path::new(path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            Ok(file) => {
                log_builder.target(env_logger::Target::Pipe(Box::new(file)));
            }
            Err(e) => {
                eprintln!(
                    "WARN: cannot open log file '{}': {}, falling back to stderr",
                    path, e
                );
            }
        }
    }
    log_builder.init();

    run_policy(config);
}

fn run_policy(config: SimpleConfig) {
    log::info!("scx_simple {} starting", VERSION);
    log::info!("Config: {:?}", config);

    let reporter = StatusReporter::from_env();
    let initial_status = SimpleStatus {
        version: VERSION.to_string(),
        slice_us: config.slice_us,
        nr_enqueued: 0,
        nr_dispatched: 0,
        nr_running: 0,
    };
    if let Err(err) = reporter.write(&status_document(StatusState::Starting, &initial_status)) {
        eprintln!("FATAL: Failed to publish starting status: {}", err);
        std::process::exit(3);
    }

    // 4. 设置信号处理
    let shutdown = match setup_shutdown_signal() {
        Ok(s) => s,
        Err(e) => {
            let _ = reporter.write(&StatusDocument::error(format!(
                "failed to setup signal handlers: {}",
                e
            )));
            eprintln!("FATAL: Failed to setup signal handlers: {}", e);
            std::process::exit(3); // 退出码 3: 运行时错误
        }
    };

    // 5. 加载 BPF
    let mut open_object = MaybeUninit::uninit();
    let mut bpf = match SimpleBpfScheduler::init(&config, &mut open_object) {
        Ok(b) => b,
        Err(e) => {
            let _ = reporter.write(&StatusDocument::error(format!("BPF load failed: {}", e)));
            eprintln!("FATAL: BPF load failed: {}", e);
            std::process::exit(2); // 退出码 2: BPF 加载失败
        }
    };

    log::info!("BPF scheduler loaded and attached");
    if let Err(err) = reporter.write(&status_document(StatusState::Ready, &initial_status)) {
        eprintln!("FATAL: Failed to publish ready status: {}", err);
        std::process::exit(3);
    }

    // 6. 运行循环
    let result = bpf.run(shutdown, config.slice_us, &reporter);

    // 7. 处理结果
    let _ = reporter.write(&status_document(StatusState::Stopping, &initial_status));
    match result {
        Ok(exit_info) => {
            log::info!("Scheduler exited: {:?}", exit_info);
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("ERROR: Scheduler runtime error: {}", e);
            std::process::exit(3);
        }
    }
}

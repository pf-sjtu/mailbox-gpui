//! `deid-server` 入口：配置加载、token 解析、NPU 门禁、服务启动。
//! 通用本地脱敏服务，可被任意应用使用（非 mailbox 专有）。

use std::process::ExitCode;
use std::sync::Arc;

use mailbox_deid::Detector;
use mailbox_deid_server::config::{Config, TokenSource};
use mailbox_deid_server::http::AppState;
use mailbox_deid_server::{check_loopback, manifest, token};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let Some(cfg) = parse_args_and_load() else {
        return ExitCode::FAILURE;
    };
    let (cfg, self_test, standalone) = cfg;

    // 仅回环绑定（spec: 非回环拒绝启动）。
    if let Err(e) = check_loopback(&cfg.bind) {
        error!(error = %e, "启动校验失败");
        return ExitCode::FAILURE;
    }

    // NER 加载：模型目录存在 → 校验 manifest → 建会话。
    let detector = match load_detector(&cfg) {
        Ok(d) => d,
        Err(e) => {
            error!(error = %e, "NER 加载失败");
            return ExitCode::FAILURE;
        }
    };

    if self_test {
        return run_self_test(&detector, cfg.require_npu);
    }
    run_server(cfg, detector, standalone)
}

/// 解析 `--config <path> [--self-test]`；无 `--config` 时使用独立运行默认配置
/// （`<exe>/models` + `<exe>/ort/` + keyring token 自动生成），双击即可运行。
/// 返回 `(config, self_test, standalone)`；参数非法打印用法返回 `None`。
fn parse_args_and_load() -> Option<(Config, bool, bool)> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut config_path: Option<String> = None;
    let mut self_test = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--config" => {
                i += 1;
                config_path = args.get(i).cloned();
            }
            "--self-test" => self_test = true,
            other => {
                eprintln!("未知参数: {other}");
                usage();
                return None;
            }
        }
        i += 1;
    }
    let Some(config_path) = config_path else {
        return Some((Config::for_standalone(), self_test, true));
    };
    match Config::load(std::path::Path::new(&config_path)) {
        Ok(c) => Some((c, self_test, false)),
        Err(e) => {
            error!(error = %e, "配置加载失败");
            None
        }
    }
}

fn usage() {
    eprintln!("用法: deid-server [--config <path>] [--self-test]");
}

/// 正常运行路径：解析 token → NPU 门禁 → 绑定并 serve。
fn run_server(cfg: Config, detector: Detector, standalone: bool) -> ExitCode {
    // Bearer token：独立运行时 keyring 缺失则自动生成并写回共享 target；
    // 显式 --config 模式保持严格解析（读不到即拒绝启动，fail-closed）。
    let token = if standalone && cfg.token_source == "keyring" {
        match token::ensure_keyring_token() {
            Ok(t) => t,
            Err(e) => {
                error!(error = %e, "keyring token 获取/生成失败，拒绝启动");
                return ExitCode::FAILURE;
            }
        }
    } else {
        let token_source = match TokenSource::parse(&cfg.token_source) {
            Ok(t) => t,
            Err(e) => {
                error!(error = %e, "token_source 配置无效");
                return ExitCode::FAILURE;
            }
        };
        match token::resolve_token(&token_source) {
            Ok(t) => t,
            Err(e) => {
                error!(error = %e, "token 解析失败，拒绝启动");
                return ExitCode::FAILURE;
            }
        }
    };

    // NPU 门禁：require_npu 且自检存在 CPU 回退/无 NER → 拒绝启动。
    if cfg.require_npu && !detector.npu_active() {
        for report in detector.self_test() {
            error!(
                bucket = report.bucket,
                fallback_nodes = ?report.fallback_nodes,
                error = ?report.error,
                "桶自检未通过"
            );
        }
        error!("require_npu=true 且 npu_active=false，拒绝启动（不以静默 CPU 模式提供服务）");
        return ExitCode::FAILURE;
    }

    let idle_timeout =
        (cfg.idle_timeout_secs > 0).then(|| std::time::Duration::from_secs(cfg.idle_timeout_secs));
    let state = Arc::new(AppState {
        token,
        detector,
        min_score_default: cfg.min_score,
        perf_warning: std::sync::atomic::AtomicBool::new(false),
        recent_latencies: std::sync::Mutex::new(std::collections::VecDeque::new()),
        started_at: std::time::Instant::now(),
        last_activity_ms: std::sync::atomic::AtomicU64::new(0),
        active_detects: std::sync::Mutex::default(),
    });

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            error!(error = %e, "tokio runtime 创建失败");
            return ExitCode::FAILURE;
        }
    };

    runtime.block_on(async move {
        let ip = match check_loopback(&cfg.bind) {
            Ok(ip) => ip,
            Err(e) => {
                error!(error = %e, "启动校验失败");
                return ExitCode::FAILURE;
            }
        };
        let listener = match tokio::net::TcpListener::bind((ip, cfg.port)).await {
            Ok(l) => l,
            Err(e) => {
                error!(error = %e, port = cfg.port, "绑定端口失败");
                return ExitCode::FAILURE;
            }
        };
        info!(
            addr = %listener.local_addr().map(|a| a.to_string()).unwrap_or_default(),
            degraded = !state.detector.has_ner(),
            npu_active = state.detector.npu_active(),
            "deid-server 已启动"
        );
        if let Err(e) = mailbox_deid_server::serve_on_with_idle(listener, state, idle_timeout).await
        {
            error!(error = %e, "服务异常退出");
            return ExitCode::FAILURE;
        }
        ExitCode::SUCCESS
    })
}

/// 加载检测器：有模型目录 → manifest 校验 + NER 会话；无 → 纯规则降级。
fn load_detector(cfg: &Config) -> Result<Detector, String> {
    let Some(model_dir) = &cfg.model_dir else {
        warn!("未配置 model_dir，以纯规则 degraded 模式运行");
        return Ok(Detector::rules_only());
    };
    if !model_dir.is_dir() {
        return Err(format!("model_dir {} 不存在", model_dir.display()));
    }
    let manifest = manifest::verify_manifest(model_dir)?;
    let ner_cfg = mailbox_deid::ner::session::NerConfig {
        model_dir: model_dir.clone(),
        ort_dylib: cfg.ort_dylib(),
        qnn_backend: cfg.qnn_backend(),
        model_version: manifest.model_version.clone(),
        model_suffix: cfg.model_suffix.clone(),
        require_npu: false, // 门禁判定交给调用方，此处宽容建会话以拿到诊断
        buckets: cfg
            .buckets
            .clone()
            .unwrap_or_else(|| mailbox_deid_server::config::DEFAULT_BUCKETS.to_vec()),
    };
    let ner = mailbox_deid::ner::session::load_engine(&ner_cfg).map_err(|e| e.to_string())?;
    Ok(Detector::with_ner(Box::new(
        mailbox_deid_server::heal::SelfHealingNer::new(ner, ner_cfg),
    )))
}

/// `--self-test`：打印每桶 EP 统计与单推理延迟；门禁不过 → 退出码 1。
fn run_self_test(detector: &Detector, require_npu: bool) -> ExitCode {
    let reports = detector.self_test();
    if reports.is_empty() {
        println!(r#"{{"error":"no_ner_engine","detail":"未加载 NER（degraded 模式）"}}"#);
        return ExitCode::FAILURE;
    }
    let mut all_ok = true;
    for r in &reports {
        all_ok &= r.all_on_qnn;
        let line = serde_json::json!({
            "bucket": r.bucket,
            "all_on_qnn": r.all_on_qnn,
            "fallback_nodes": r.fallback_nodes,
            "latency_ms": r.latency_ms,
            "error": r.error,
        });
        println!("{line}");
    }
    info!(all_ok, require_npu, "自检完成");
    if all_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

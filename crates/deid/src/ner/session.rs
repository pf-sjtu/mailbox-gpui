//! ONNX Runtime + QNN EP 推理后端。
//!
//! - `ort::init_from(dylib)` 动态加载 `onnxruntime.dll`（QNN `NuGet` 版自带
//!   `QnnHtp.dll`）；
//! - 三桶（128/256/512）各一个 `Session`，注册 `QNN` EP（HTP backend）；
//! - 门禁：先以 `with_disable_cpu_fallback` 严格提交——图上有任何节点
//!   落不到 QNN 则提交失败，`npu_active=false`；再用宽容模式重建会话
//!   供 `require_npu=false` 的降级路径使用；
//! - 自检日志经 `with_logger` 捕获，尽力解析回退节点名（ort 无公开
//!   逐节点 EP 查询 API，`Node_GetEpName` 仅属模型编辑器 API）。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use ort::ep::QNN;
use ort::logging::LogLevel;
use ort::session::Session;
use ort::value::{Tensor, TensorElementType};
use tokenizers::Tokenizer;

use super::decode::{TokenLabel, argmax_rows, decode_bio, parse_label};
use super::labels::parse_label_names;
use super::{BucketReport, ChunkInfer, ChunkedNer, NerError};
use crate::ner::chunk::{ChunkConfig, resolve_buckets};
use crate::types::{Entity, char_slice};

/// NER 加载配置。
#[derive(Debug, Clone)]
pub struct NerConfig {
    /// 模型目录（含 `model_128/256/512.onnx`、`tokenizer.json`、`labels.json`）。
    pub model_dir: PathBuf,
    /// `onnxruntime.dll` 完整路径。
    pub ort_dylib: PathBuf,
    /// QNN HTP backend DLL（`QnnHtp.dll`）完整路径。
    pub qnn_backend: PathBuf,
    /// 模型版本串（来自 manifest）。
    pub model_version: String,
    /// 模型文件名后缀：`"_int8"` → `model_{bucket}_int8.onnx`，`""` → `model_{bucket}.onnx`。
    pub model_suffix: String,
    /// 严格模式：`true` 时任一桶存在 CPU 回退节点即整体加载失败。
    pub require_npu: bool,
    /// 要加载的桶长集合（升序，如 `[128]` 或 `[128, 256, 512]`）。
    ///
    /// 归一后不足 3 个用末值补齐；空集合回退默认三桶。只加载一个桶可
    /// 显著降低常驻内存（三桶 fp32 BERT-base 实测 ~3.6GB → ~1.3GB）。
    pub buckets: Vec<usize>,
}

/// ort 全局环境只初始化一次；保存首次结果供复用。
static ORT_INIT: OnceLock<Result<(), String>> = OnceLock::new();

fn ensure_ort(dylib: &Path) -> Result<(), NerError> {
    ORT_INIT
        .get_or_init(|| {
            ort::init_from(dylib)
                .map(|env| {
                    env.commit();
                })
                .map_err(|e| format!("加载 onnxruntime dylib 失败: {e}"))?;
            // ORT 1.30+（onnxruntime-qnn Python 包）把 QNN EP 放在独立的
            // `onnxruntime_providers_qnn.dll` 插件里，必须先按名字注册到 Env，
            // 否则 `SessionOptionsAppendExecutionProvider("QNN")` 报
            // "not supported in this build"。NuGet 版为内置 EP，重复注册会报错，
            // 此处忽略错误以兼容两种打包方式。
            let provider_lib = dylib.parent().map_or_else(
                || PathBuf::from("onnxruntime_providers_qnn.dll"),
                |dir| dir.join("onnxruntime_providers_qnn.dll"),
            );
            if provider_lib.exists() {
                match ort::environment::Environment::current() {
                    Ok(env) => {
                        for name in ["QNN", "QNNExecutionProvider"] {
                            match env.register_ep_library(name, &provider_lib) {
                                Ok(_) => {
                                    eprintln!(
                                        "deid: 已注册 {name} provider 库 {}",
                                        provider_lib.display()
                                    );
                                }
                                Err(e) => eprintln!("deid: register_ep_library({name}) 失败: {e}"),
                            }
                        }
                    }
                    Err(e) => eprintln!("deid: Environment::current() 失败: {e}"),
                }
            } else {
                eprintln!(
                    "deid: 未找到 {}（内置 EP 的 NuGet 包可忽略此提示）",
                    provider_lib.display()
                );
            }
            Ok(())
        })
        .clone()
        .map_err(NerError::new)
}

/// 加载 NER 引擎；模型/分词器/标签缺失或会话建立失败返回错误。
///
/// 返回的引擎含每桶自检报告（[`NerDetect::self_test`]）。
///
/// # Errors
///
/// 缺文件、dylib 加载失败、或 `require_npu=true` 时存在 CPU 回退节点。
pub fn load_engine(cfg: &NerConfig) -> Result<ChunkedNer, NerError> {
    ensure_ort(&cfg.ort_dylib)?;

    let tokenizer_path = cfg.model_dir.join("tokenizer.json");
    let mut tokenizer = Tokenizer::from_file(&tokenizer_path)
        .map_err(|e| NerError::new(format!("加载 {} 失败: {e}", tokenizer_path.display())))?;
    // 导出的 tokenizer.json 固化了 `padding: Fixed 512`——必须关掉，否则
    // 计数器把任何输入都算成 512 token（逐字切片灾难），推理输入也被
    // pad token 淹没。
    tokenizer.with_padding(None);
    let labels_text = std::fs::read_to_string(cfg.model_dir.join("labels.json"))
        .map_err(|e| NerError::new(format!("读取 labels.json 失败: {e}")))?;
    let label_names = parse_label_names(&labels_text)?;
    let token_labels: Vec<TokenLabel> = label_names.iter().map(|n| parse_label(n)).collect();
    if token_labels.is_empty() {
        return Err(NerError::new("labels.json 为空或格式不支持"));
    }

    // 建会话用真实桶集合（去重）；切片配置再由它补齐成 3 槽位。
    let buckets = resolve_buckets(&cfg.buckets);
    let mut sessions = Vec::with_capacity(buckets.len());
    let mut reports = Vec::with_capacity(buckets.len());
    for &bucket in &buckets {
        let model_path = cfg
            .model_dir
            .join(format!("model_{bucket}{}.onnx", cfg.model_suffix));
        let report = build_bucket_session(cfg, bucket, &model_path);
        match report.session {
            Some(session) => sessions.push((bucket, Mutex::new(session))),
            None if cfg.require_npu => {
                return Err(NerError::new(format!(
                    "桶 {bucket} 无法全部落到 QNN EP（回退节点: {:?}，错误: {:?}）",
                    report.report.fallback_nodes, report.report.error
                )));
            }
            None => {}
        }
        reports.push(report.report);
    }
    if sessions.is_empty() {
        let detail = reports
            .iter()
            .filter_map(|r| r.error.as_deref().map(|e| format!("桶{}: {e}", r.bucket)))
            .collect::<Vec<_>>()
            .join("；");
        return Err(NerError::new(format!("没有任何桶会话建立成功：{detail}")));
    }
    let npu_active = reports.iter().all(|r| r.all_on_qnn);

    let counter_tok = tokenizer.clone();
    let counter = Box::new(move |s: &str| -> usize {
        // 保守估计：1 char ≈ 2 token
        counter_tok
            .encode(s, false)
            .map_or_else(|_| s.chars().count() * 2, |e| e.get_ids().len())
    });
    Ok(ChunkedNer::new(
        ChunkConfig::with_buckets(&buckets),
        counter,
        Box::new(OrtInfer {
            sessions,
            tokenizer,
            labels: token_labels,
        }),
        cfg.model_version.clone(),
        npu_active,
        reports,
    ))
}

/// 给 `SessionBuilder` 挂 QNN EP。
///
/// 优先走 ORT ≥1.22 的 V2 `OrtEpDevice` 路径（`onnxruntime_providers_qnn.dll`
/// 插件与 `NuGet` 内置 EP 都会枚举出 QNN device）；枚举不到 QNN device 时退回
/// V1 `SessionOptionsAppendExecutionProvider("QNN")`（`NuGet` 内置 EP 的
/// 传统注册方式）。`error_on_failure` 仅对 V1 路径生效（V2 追加失败即返回错误）。
fn with_qnn(
    b: ort::session::builder::SessionBuilder,
    cfg: &NerConfig,
    error_on_failure: bool,
) -> ort::Result<ort::session::builder::SessionBuilder> {
    let backend = cfg.qnn_backend.to_string_lossy().to_string();
    if let Ok(env) = ort::environment::Environment::current() {
        let devices: Vec<_> = env
            .devices()
            .filter(|d| matches!(d.ep(), Ok("QNNExecutionProvider")))
            .collect();
        if !devices.is_empty() {
            let options = [("QNNExecutionProvider.backend_path".to_owned(), backend)];
            return b.with_devices(devices, Some(&options)).map_err(Into::into);
        }
    }
    let ep = QNN::default().with_backend_path(backend).build();
    let ep = if error_on_failure {
        ep.error_on_failure()
    } else {
        ep.fail_silently()
    };
    b.with_execution_providers([ep]).map_err(Into::into)
}

struct BucketBuild {
    session: Option<Session>,
    report: BucketReport,
}

/// 单桶建会话：先严格（禁 CPU 回退）提交做门禁，失败再宽容重建供降级用。
fn build_bucket_session(cfg: &NerConfig, bucket: usize, model_path: &Path) -> BucketBuild {
    if !model_path.exists() {
        return BucketBuild {
            session: None,
            report: BucketReport {
                bucket,
                all_on_qnn: false,
                fallback_nodes: Vec::new(),
                latency_ms: None,
                error: Some(format!("模型文件不存在: {}", model_path.display())),
            },
        };
    }

    // 门禁提交：QNN EP 注册失败即报错 + 禁止 CPU 回退。
    let strict = Session::builder()
        .map_err(|e| e.to_string())
        .and_then(|b| with_qnn(b, cfg, true).map_err(|e| e.to_string()))
        .and_then(|b| b.with_disable_cpu_fallback().map_err(|e| e.to_string()))
        .and_then(|mut b| b.commit_from_file(model_path).map_err(|e| e.to_string()));

    match strict {
        Ok(mut session) => match time_one_inference(&mut session, bucket) {
            Ok(latency) => BucketBuild {
                session: Some(session),
                report: BucketReport {
                    bucket,
                    all_on_qnn: true,
                    fallback_nodes: Vec::new(),
                    latency_ms: Some(latency),
                    error: None,
                },
            },
            // 图注册成功但执行失败（如 QNN_GRAPH_ERROR_GRAPH_DOES_NOT_EXIST）
            // 等同桶不可用：门禁必须判失败，不能留一个跑不动的会话。
            Err(e) => BucketBuild {
                session: None,
                report: BucketReport {
                    bucket,
                    all_on_qnn: false,
                    fallback_nodes: Vec::new(),
                    latency_ms: None,
                    error: Some(format!("首推理自检失败: {e}")),
                },
            },
        },
        Err(strict_err) => {
            // EP 本身未注册成功时宽容重建也是全 CPU，跳过昂贵的诊断编译。
            if strict_err.contains("not supported in this build") {
                return BucketBuild {
                    session: None,
                    report: BucketReport {
                        bucket,
                        all_on_qnn: false,
                        fallback_nodes: Vec::new(),
                        latency_ms: None,
                        error: Some(strict_err),
                    },
                };
            }
            // 宽容重建 + 日志捕获：尽力收集回退节点诊断信息。
            let captured = Arc::new(Mutex::new(Vec::<String>::new()));
            let sink = captured.clone();
            let permissive = Session::builder()
                .map_err(|e| e.to_string())
                .and_then(|b| with_qnn(b, cfg, false).map_err(|e| e.to_string()))
                .and_then(|b| {
                    b.with_log_level(LogLevel::Verbose)
                        .map_err(|e| e.to_string())
                })
                .and_then(|b| {
                    b.with_logger(Arc::new(move |_level, _cat, _id, _loc, msg| {
                        if let Ok(mut buf) = sink.lock() {
                            buf.push(msg.to_owned());
                        }
                    }))
                    .map_err(|e| e.to_string())
                })
                .and_then(|mut b| b.commit_from_file(model_path).map_err(|e| e.to_string()));

            let logs = captured.lock().map(|b| b.clone()).unwrap_or_default();
            let fallback_nodes = extract_fallback_nodes(&logs);
            match permissive {
                Ok(mut s) => {
                    let latency = time_one_inference(&mut s, bucket).ok();
                    BucketBuild {
                        session: Some(s),
                        report: BucketReport {
                            bucket,
                            all_on_qnn: false,
                            fallback_nodes,
                            latency_ms: latency,
                            error: Some(strict_err.clone()),
                        },
                    }
                }
                Err(e) => BucketBuild {
                    session: None,
                    report: BucketReport {
                        bucket,
                        all_on_qnn: false,
                        fallback_nodes,
                        latency_ms: None,
                        error: Some(format!("严格: {strict_err}；宽容: {e}")),
                    },
                },
            }
        }
    }
}

/// 从 ORT 日志行中尽力提取回退/不支持节点描述。
fn extract_fallback_nodes(logs: &[String]) -> Vec<String> {
    let mut nodes: Vec<String> = Vec::new();
    for line in logs {
        let lower = line.to_lowercase();
        if lower.contains("cpu") && (lower.contains("node") || lower.contains("fallback"))
            || lower.contains("not supported")
            || lower.contains("unsupported")
        {
            let trimmed = line.trim().chars().take(200).collect::<String>();
            if !nodes.contains(&trimmed) {
                nodes.push(trimmed);
            }
        }
    }
    nodes
}

/// 单桶单推理延迟（零输入自检）。
///
/// 按会话声明的输入名逐个填充（BERT 有 `token_type_ids`，`OpenMed` 没有），
/// `input_ids` 全 0、`attention_mask` 全 1、其余输入全 0。
fn time_one_inference(session: &mut Session, bucket: usize) -> Result<f64, NerError> {
    let blen = i64::try_from(bucket).unwrap_or(i64::MAX);
    let mut tensors: Vec<(String, ort::value::DynTensor)> = Vec::new();
    for outlet in session.inputs() {
        let name = outlet.name().to_owned();
        let is_i32 = matches!(outlet.dtype().tensor_type(), Some(TensorElementType::Int32));
        let fill = i64::from(name == "attention_mask");
        let tensor = if is_i32 {
            let fill32 = i32::try_from(fill).unwrap_or(0);
            Tensor::from_array((vec![1i64, blen], vec![fill32; bucket]))
                .map_err(|e| NerError::new(e.to_string()))?
                .upcast()
        } else {
            Tensor::from_array((vec![1i64, blen], vec![fill; bucket]))
                .map_err(|e| NerError::new(e.to_string()))?
                .upcast()
        };
        tensors.push((name, tensor));
    }
    let inputs: ort::session::SessionInputs<'_, '_, 0> = ort::session::SessionInputs::from(tensors);
    let started = Instant::now();
    let _ = session
        .run(inputs)
        .map_err(|e| NerError::new(e.to_string()))?;
    Ok(started.elapsed().as_secs_f64() * 1000.0)
}

/// ORT 推理后端：持有三桶会话与分词器。
struct OrtInfer {
    sessions: Vec<(usize, Mutex<Session>)>,
    tokenizer: Tokenizer,
    labels: Vec<TokenLabel>,
}

impl ChunkInfer for OrtInfer {
    fn infer(&self, chunk_text: &str, bucket: usize) -> Result<Vec<Entity>, NerError> {
        let dbg = std::env::var_os("DEID_TIME").is_some();
        let t0 = Instant::now();
        let encoding = self
            .tokenizer
            .encode_char_offsets(chunk_text, true)
            .map_err(|e| NerError::new(format!("分词失败: {e}")))?;
        if dbg {
            eprintln!("deid-time encode: {:?}", t0.elapsed());
        }
        let ids = encoding.get_ids();
        let offsets = encoding.get_offsets();
        let seq = bucket.min(ids.len());

        let session = self
            .sessions
            .iter()
            .find(|(b, _)| *b == bucket)
            .map(|(_, s)| s)
            .ok_or_else(|| NerError::new(format!("无 {bucket} 桶会话")))?;

        // 输入张量按会话声明的输入名与 dtype 填充。
        let mut tensors: Vec<(String, ort::value::DynTensor)> = Vec::new();
        {
            // 单次推理 panic 造成的 mutex poison 不代表 Session 损坏——
            // ort session 逐次 run 无内部可变状态，忽略毒化继续用，
            // 否则一次 panic 会让该桶永久不可用。
            let mut session_guard = session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for outlet in session_guard.inputs() {
                let name = outlet.name().to_owned();
                let is_i32 = matches!(outlet.dtype().tensor_type(), Some(TensorElementType::Int32));
                let data: Vec<i64> = (0..bucket)
                    .map(|i| match name.as_str() {
                        "input_ids" => i64::from(*ids.get(i).unwrap_or(&0)),
                        "attention_mask" => i64::from(i < seq),
                        _ => 0,
                    })
                    .collect();
                let shape = vec![1i64, i64::try_from(bucket).unwrap_or(i64::MAX)];
                let tensor = if is_i32 {
                    let data32: Vec<i32> = data
                        .iter()
                        .map(|v| i32::try_from(*v).unwrap_or(i32::MAX))
                        .collect();
                    Tensor::from_array((shape, data32))
                        .map_err(|e| NerError::new(e.to_string()))?
                        .upcast()
                } else {
                    Tensor::from_array((shape, data))
                        .map_err(|e| NerError::new(e.to_string()))?
                        .upcast()
                };
                tensors.push((name, tensor));
            }

            let inputs: ort::session::SessionInputs<'_, '_, 0> =
                ort::session::SessionInputs::from(tensors);
            if dbg {
                eprintln!("deid-time tensors: {:?}", t0.elapsed());
            }
            let outputs = session_guard
                .run(inputs)
                .map_err(|e| NerError::new(format!("推理失败: {e}")))?;
            if dbg {
                eprintln!("deid-time run: {:?}", t0.elapsed());
            }
            let (shape, logits) = outputs[0]
                .try_extract_tensor::<f32>()
                .map_err(|e| NerError::new(format!("输出非 f32 tensor: {e}")))?;

            let label_count = self.labels.len();
            let (label_ids, probs) = argmax_rows(logits, label_count);
            let _ = shape;
            let mut entities = Vec::new();
            let decoded = decode_bio(
                &label_ids
                    .iter()
                    .map(|id| {
                        self.labels.get(*id).copied().unwrap_or(TokenLabel {
                            bio: super::decode::Bio::O,
                            kind: None,
                        })
                    })
                    .collect::<Vec<_>>(),
                offsets,
                &probs,
            );
            for d in decoded {
                entities.push(Entity::ner(
                    u32::try_from(d.start).unwrap_or(u32::MAX),
                    u32::try_from(d.end).unwrap_or(u32::MAX),
                    d.kind,
                    char_slice(chunk_text, d.start, d.end).to_owned(),
                    d.score,
                ));
            }
            if dbg {
                eprintln!("deid-time decode-done: {:?}", t0.elapsed());
            }
            Ok(entities)
        }
    }
}

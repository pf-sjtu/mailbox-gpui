//! 多级收件箱分类引擎与 OTP 提取模块。

mod engine;
mod otp;
mod types;

#[cfg(test)]
mod tests;

pub use engine::classify_message_l0;
pub use otp::extract_otp_code;
pub use types::{
    CategoryBucket, CategorySource, ClassificationResult, ClassifyInput, L0ClassifyRecord,
    MergedClassification, StoredClassificationState, SubKind, merge_classification,
};

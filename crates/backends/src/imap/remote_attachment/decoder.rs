use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Encoding {
    Direct,
    Base64,
    QuotedPrintable,
}

#[derive(Clone, Copy)]
enum QuotedCarry {
    Plain,
    Equal,
    CarriageReturn,
    High(u8),
}

pub(super) struct AttachmentDecoder {
    encoding: Encoding,
    decoded: u64,
    base64_tail: Vec<u8>,
    base64_ended: bool,
    quoted_carry: QuotedCarry,
}

impl AttachmentDecoder {
    pub(super) const fn new(encoding: Encoding) -> Self {
        Self {
            encoding,
            decoded: 0,
            base64_tail: Vec::new(),
            base64_ended: false,
            quoted_carry: QuotedCarry::Plain,
        }
    }

    pub(super) fn push(&mut self, bytes: &[u8], output: &mut (dyn Write + Send)) -> AppResult<()> {
        let owned;
        let bytes = match self.encoding {
            Encoding::Direct => bytes,
            Encoding::Base64 => {
                owned = self.decode_base64(bytes)?;
                &owned
            }
            Encoding::QuotedPrintable => {
                owned = self.decode_quoted(bytes)?;
                &owned
            }
        };
        output.write_all(bytes).map_err(|_| AppError::Storage {
            code: "IMAP_ATTACHMENT_OUTPUT_FAILED".to_owned(),
            message: "无法写入附件暂存文件。".to_owned(),
            retryable: false,
        })?;
        self.decoded += bytes.len() as u64;
        Ok(())
    }

    pub(super) fn finish(self) -> AppResult<u64> {
        if !self.base64_tail.is_empty() || !matches!(self.quoted_carry, QuotedCarry::Plain) {
            return Err(bad_encoding());
        }
        Ok(self.decoded)
    }

    fn decode_base64(&mut self, bytes: &[u8]) -> AppResult<Vec<u8>> {
        let mut encoded = std::mem::take(&mut self.base64_tail);
        encoded.extend(
            bytes
                .iter()
                .copied()
                .filter(|byte| !matches!(byte, b' ' | b'\t' | b'\r' | b'\n')),
        );
        if self.base64_ended && !encoded.is_empty() {
            return Err(bad_encoding());
        }
        let full = encoded.len() / 4 * 4;
        self.base64_tail = encoded.split_off(full);
        let decoded = STANDARD.decode(&encoded).map_err(|_| bad_encoding())?;
        self.base64_ended |= encoded.ends_with(b"=");
        if self.base64_ended && !self.base64_tail.is_empty() {
            return Err(bad_encoding());
        }
        Ok(decoded)
    }

    fn decode_quoted(&mut self, bytes: &[u8]) -> AppResult<Vec<u8>> {
        let mut decoded = Vec::with_capacity(bytes.len());
        for &byte in bytes {
            self.quoted_carry = match (self.quoted_carry, byte) {
                (QuotedCarry::Plain, b'=') => QuotedCarry::Equal,
                (QuotedCarry::Plain, _) => {
                    decoded.push(byte);
                    QuotedCarry::Plain
                }
                (QuotedCarry::Equal, b'\r') => QuotedCarry::CarriageReturn,
                (QuotedCarry::CarriageReturn, b'\n') => QuotedCarry::Plain,
                (QuotedCarry::Equal, _) => QuotedCarry::High(hex(byte).ok_or_else(bad_encoding)?),
                (QuotedCarry::High(high), _) => {
                    decoded.push(high << 4 | hex(byte).ok_or_else(bad_encoding)?);
                    QuotedCarry::Plain
                }
                _ => return Err(bad_encoding()),
            };
        }
        Ok(decoded)
    }
}

const fn hex(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'A'..=b'F' => Some(value - b'A' + 10),
        b'a'..=b'f' => Some(value - b'a' + 10),
        _ => None,
    }
}

fn bad_encoding() -> AppError {
    AppError::validation(
        "IMAP_ATTACHMENT_ENCODING_INVALID",
        "附件传输编码不完整或无效。",
    )
}

//! MBX1 整段认证成功后，按块核验并重放同一份已认证密文。
use super::blob_fs::{BLOB_MAGIC, BLOB_NONCE_LEN};
use super::io_storage_error;
use mailbox_core::{AppError, AppResult};
use openssl::symm::{Cipher, Crypter, Mode};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;

const CHUNK: usize = 64 * 1024;
const CHECK_CHUNKS: usize = 16;
const HEADER: usize = BLOB_MAGIC.len() + BLOB_NONCE_LEN;
const TAG: usize = 16;
// 保持现有 RustCrypto AES-GCM 的单条消息明文上限。
const MAX_CIPHERTEXT: u64 = (1 << 36) - 32;

pub(super) struct VerifiedBlobReader {
    file: File,
    cipher: Crypter,
    frame: [u8; HEADER],
    tag: [u8; TAG],
    hashes: std::vec::IntoIter<[u8; 32]>,
    remaining: u64,
    input: Vec<u8>,
    output: Vec<u8>,
    pending: Range<usize>,
    finished: bool,
    failed: bool,
}

impl VerifiedBlobReader {
    pub(super) fn open(
        mut file: File,
        key: [u8; 32],
        max_ciphertext_bytes: u64,
        check: &mut dyn FnMut() -> AppResult<()>,
    ) -> AppResult<Self> {
        check()?;
        let file_len = file
            .metadata()
            .map_err(|error| io_storage_error(&error))?
            .len();
        let remaining = file_len.checked_sub((HEADER + TAG) as u64).ok_or_else(|| {
            if file_len < HEADER as u64 {
                AppError::validation("BLOB_CIPHERTEXT_INVALID", "加密正文头不完整")
            } else {
                decrypt_failed()
            }
        })?;
        if remaining > max_ciphertext_bytes.min(MAX_CIPHERTEXT) {
            return Err(AppError::validation(
                "BLOB_READ_LIMIT",
                "正文超过安全解析上限",
            ));
        }
        let mut frame = [0; HEADER];
        rewind_and_read_header(&mut file, &mut frame).map_err(|error| io_storage_error(&error))?;
        if !frame.starts_with(BLOB_MAGIC) {
            return Err(AppError::validation(
                "BLOB_CIPHERTEXT_INVALID",
                "加密正文头无效",
            ));
        }
        let nonce = &frame[BLOB_MAGIC.len()..];
        let mut verify = decryptor(&key, nonce)?;
        let mut hashes = Vec::new();
        let mut input = vec![0; chunk_len(remaining)];
        let mut output = vec![0; input.len() + 16];
        let mut left = remaining;
        while left > 0 {
            if hashes.len().is_multiple_of(CHECK_CHUNKS) {
                check()?;
            }
            let bytes = &mut input[..chunk_len(left)];
            file.read_exact(bytes)
                .map_err(|error| io_storage_error(&error))?;
            // 摘要和 GCM 验证都使用这次读出的同一缓冲区。
            hashes.push(Sha256::digest(&*bytes).into());
            decrypt_chunk(&mut verify, bytes, &mut output).map_err(|_| decrypt_failed())?;
            left -= bytes.len() as u64;
        }
        let tag = read_trailer(&mut file).map_err(|_| decrypt_failed())?;
        finish(&mut verify, &tag, &mut output).map_err(|_| decrypt_failed())?;
        check()?;

        // 从这个时点起，摘要对应的每一块都经过了整段 GCM 认证。
        check_header(&mut file, &frame).map_err(|_| decrypt_failed())?;
        let cipher = decryptor(&key, nonce)?;
        Ok(Self {
            file,
            cipher,
            frame,
            tag,
            hashes: hashes.into_iter(),
            remaining,
            input,
            output,
            pending: 0..0,
            finished: false,
            failed: false,
        })
    }

    fn next_chunk(&mut self) -> io::Result<()> {
        if self.remaining == 0 {
            if read_trailer(&mut self.file)? != self.tag {
                return Err(changed());
            }
            check_header(&mut self.file, &self.frame)?;
            finish(&mut self.cipher, &self.tag, &mut self.output)?;
            self.finished = true;
            return Ok(());
        }
        let input = &mut self.input[..chunk_len(self.remaining)];
        self.file.read_exact(input)?;
        let digest: [u8; 32] = Sha256::digest(&*input).into();
        if self.hashes.next() != Some(digest) {
            return Err(changed());
        }
        decrypt_chunk(&mut self.cipher, input, &mut self.output)?;
        self.remaining -= input.len() as u64;
        self.pending = 0..input.len();
        Ok(())
    }
}

impl Read for VerifiedBlobReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.failed {
            return Err(changed());
        }
        if self.pending.is_empty()
            && !self.finished
            && let Err(error) = self.next_chunk()
        {
            self.failed = true;
            return Err(error);
        }
        let count = self.pending.len().min(out.len());
        out[..count].copy_from_slice(&self.output[self.pending.start..self.pending.start + count]);
        self.pending.start += count;
        Ok(count)
    }
}

fn chunk_len(remaining: u64) -> usize {
    usize::try_from(remaining.min(CHUNK as u64)).expect("bounded chunk length")
}

fn decryptor(key: &[u8; 32], nonce: &[u8]) -> AppResult<Crypter> {
    Crypter::new(Cipher::aes_256_gcm(), Mode::Decrypt, key, Some(nonce))
        .map_err(|_| decrypt_failed())
}

fn decrypt_chunk(cipher: &mut Crypter, input: &[u8], output: &mut [u8]) -> io::Result<()> {
    let count = cipher.update(input, output).map_err(|_| changed())?;
    if count != input.len() {
        return Err(changed());
    }
    Ok(())
}

fn finish(cipher: &mut Crypter, tag: &[u8; TAG], scratch: &mut [u8]) -> io::Result<()> {
    cipher.set_tag(tag).map_err(|_| changed())?;
    if cipher.finalize(scratch).map_err(|_| changed())? != 0 {
        return Err(changed());
    }
    Ok(())
}

fn rewind_and_read_header(file: &mut File, frame: &mut [u8; HEADER]) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(frame)
}

fn check_header(file: &mut File, expected: &[u8; HEADER]) -> io::Result<()> {
    let mut actual = [0; HEADER];
    rewind_and_read_header(file, &mut actual)?;
    if &actual != expected {
        return Err(changed());
    }
    Ok(())
}

fn read_trailer(file: &mut File) -> io::Result<[u8; TAG]> {
    let mut tag = [0; TAG];
    file.read_exact(&mut tag)?;
    if file.read(&mut [0])? != 0 {
        return Err(changed());
    }
    Ok(tag)
}

fn changed() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "MBX1 ciphertext authentication failed or file changed",
    )
}

fn decrypt_failed() -> AppError {
    AppError::Storage {
        code: "BLOB_DECRYPT_FAILED".to_owned(),
        message: "failed to decrypt blob".to_owned(),
        retryable: false,
    }
}

//! 从 Windows ARM64 便携 exe 的 PE 磁盘节之后按需解出脱敏运行时。

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const MAGIC: &[u8; 16] = b"MAILBOX-PORT-v1\0";
const FILES: &str = include_str!("portable_files.txt");
const MAX_INDEX_BYTES: usize = 16_384;
const MAX_PAYLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const SERVER: &str = "deid-server.exe";
const MODEL_MANIFEST: &str = "models/manifest.json";

fn lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(char::from(HEX[usize::from(byte >> 4)]));
        output.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    output
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    format: u32,
    files: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: String,
    size: u64,
    sha256: String,
}

struct Bundle {
    stream: File,
    files: Vec<Entry>,
    id: String,
}

#[cfg(windows)]
pub(super) fn locate(executable: &Path) -> Result<Option<PathBuf>, String> {
    let bundle =
        Bundle::open(executable).map_err(|error| format!("单文件脱敏载荷无效: {error}"))?;
    let Some(bundle) = bundle else {
        return Ok(None);
    };
    let cache = mailbox_core::AppPaths::default_paths()
        .map_err(|error| format!("解析单文件脱敏缓存目录失败: {error}"))?
        .config_dir()
        .join("portable-runtime");
    bundle
        .materialize(&cache)
        .map(Some)
        .map_err(|error| format!("准备单文件脱敏运行时失败: {error}"))
}

#[cfg(windows)]
pub(super) fn model_manifest(executable: &Path) -> io::Result<Option<Vec<u8>>> {
    let Some(mut bundle) = Bundle::open(executable)? else {
        return Ok(None);
    };
    let mut offset = bundle.stream.stream_position()?;
    for entry in &bundle.files {
        if entry.path == MODEL_MANIFEST {
            if entry.size > 64 * 1024 {
                return Err(invalid("单文件模型清单过大"));
            }
            bundle.stream.seek(SeekFrom::Start(offset))?;
            let mut manifest = Vec::new();
            checked_copy(&mut bundle.stream, &mut manifest, entry)?;
            return Ok(Some(manifest));
        }
        offset += entry.size;
    }
    Err(invalid("单文件载荷缺少模型清单"))
}

impl Bundle {
    fn open(executable: &Path) -> io::Result<Option<Self>> {
        let mut stream = File::open(executable)?;
        let Some(image_end) = pe_image_end(&mut stream)? else {
            return Ok(None);
        };
        let length = stream.metadata()?.len();
        if length == image_end {
            return Ok(None);
        }
        stream.seek(SeekFrom::Start(image_end))?;
        if read_fixed::<16>(&mut stream)? != *MAGIC {
            return Err(invalid("单文件载荷标记不符"));
        }
        let index_size = u32::from_le_bytes(read_fixed(&mut stream)?) as usize;
        if index_size == 0 || index_size > MAX_INDEX_BYTES {
            return Err(invalid("单文件索引长度无效"));
        }
        let mut raw_index = vec![0_u8; index_size];
        stream.read_exact(&mut raw_index)?;
        let index: Index = serde_json::from_slice(&raw_index)?;
        let payload_size = index.validate()?;
        if stream.stream_position()?.checked_add(payload_size) != Some(length) {
            return Err(invalid("单文件载荷长度不符"));
        }
        Ok(Some(Self {
            stream,
            files: index.files,
            id: lower_hex(&Sha256::digest(&raw_index)),
        }))
    }

    fn materialize(mut self, cache: &Path) -> io::Result<PathBuf> {
        fs::create_dir_all(cache)?;
        verify_path(cache, true)?;
        let destination = cache.join(&self.id);
        let payload_start = self.stream.stream_position()?;
        if let Some(server) = self.repair_cached_server(&destination)? {
            return Ok(server);
        }

        let temporary = tempfile::Builder::new()
            .prefix("extract-")
            .tempdir_in(cache)?;
        for directory in ["models", "ort"] {
            fs::create_dir(temporary.path().join(directory))?;
        }
        for entry in &self.files {
            let mut output = File::create_new(temporary.path().join(&entry.path))?;
            checked_copy(&mut self.stream, &mut output, entry)?;
            output.sync_all()?;
        }
        match fs::rename(temporary.path(), &destination) {
            Ok(()) => Ok(destination.join(SERVER)),
            Err(error) => {
                self.stream.seek(SeekFrom::Start(payload_start))?;
                self.repair_cached_server(&destination)?.ok_or(error)
            }
        }
    }

    fn repair_cached_server(&mut self, directory: &Path) -> io::Result<Option<PathBuf>> {
        match verify_path(directory, true) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        }
        for subdirectory in ["models", "ort"] {
            let subdirectory = directory.join(subdirectory);
            if verify_path(&subdirectory, true).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            {
                fs::create_dir_all(&subdirectory)?;
            }
            verify_path(&subdirectory, true)?;
        }
        for entry in &self.files {
            let path = directory.join(&entry.path);
            if cached_file_matches(&path, entry)? {
                self.stream
                    .seek_relative(i64::try_from(entry.size).expect("载荷长度已校验"))?;
                continue;
            }
            // 校验内置文件后才替换缓存。保留其他已经通过摘要验证的组件。
            let mut staged =
                tempfile::NamedTempFile::new_in(path.parent().expect("已校验组件路径"))?;
            checked_copy(&mut self.stream, &mut staged, entry)?;
            staged.as_file().sync_all()?;
            staged.persist(path).map_err(|error| error.error)?;
        }
        Ok(Some(directory.join(SERVER)))
    }
}

fn cached_file_matches(path: &Path, entry: &Entry) -> io::Result<bool> {
    match verify_path(path, false) {
        Ok(metadata) if metadata.len() != entry.size => Ok(false),
        Ok(_) => match checked_copy(File::open(path)?, io::sink(), entry) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::InvalidData => Ok(false),
            Err(error) => Err(error),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

impl Index {
    fn validate(&self) -> io::Result<u64> {
        if self.format != 1 || self.files.len() != FILES.lines().count() {
            return Err(invalid("单文件载荷版本未知或组件不完整"));
        }
        let mut total = 0_u64;
        for (entry, expected_path) in self.files.iter().zip(FILES.lines()) {
            if entry.path != expected_path || !(1..=MAX_PAYLOAD_BYTES).contains(&entry.size) {
                return Err(invalid("单文件载荷索引中的路径或长度无效"));
            }
            if entry.sha256.len() != 64
                || !entry
                    .sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return Err(invalid("单文件载荷摘要格式无效"));
            }
            total += entry.size;
        }
        if total > MAX_PAYLOAD_BYTES {
            return Err(invalid("单文件载荷超出长度限制"));
        }
        Ok(total)
    }
}

fn checked_copy(reader: impl Read, mut writer: impl Write, entry: &Entry) -> io::Result<()> {
    let mut input = reader.take(entry.size);
    let mut hash = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    while input.limit() != 0 {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, &*entry.path));
        }
        hash.update(&buffer[..count]);
        writer.write_all(&buffer[..count])?;
    }
    if lower_hex(&hash.finalize()) != entry.sha256 {
        return Err(invalid(format!("组件摘要不符: {}", entry.path)));
    }
    Ok(())
}

fn verify_path(path: &Path, directory: bool) -> io::Result<fs::Metadata> {
    let metadata = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(invalid("便携缓存不能包含重解析点"));
        }
    }
    if (directory && !metadata.is_dir()) || (!directory && !metadata.is_file()) {
        return Err(invalid("便携缓存的文件类型无效"));
    }
    Ok(metadata)
}

fn read_fixed<const N: usize>(reader: &mut impl Read) -> io::Result<[u8; N]> {
    let mut data = [0; N];
    reader.read_exact(&mut data)?;
    Ok(data)
}

fn pe_image_end(stream: &mut File) -> io::Result<Option<u64>> {
    let dos = read_fixed::<64>(stream)?;
    if dos[..2] != *b"MZ" {
        return Ok(None);
    }
    let offset = u64::from(u32::from_le_bytes(dos[60..64].try_into().unwrap()));
    stream.seek(SeekFrom::Start(offset))?;
    let header = read_fixed::<24>(stream)?;
    if header[..4] != *b"PE\0\0" || header[4..6] != 0xAA64_u16.to_le_bytes() {
        return Ok(None);
    }
    let section_count = u16::from_le_bytes(header[6..8].try_into().unwrap());
    let optional_size = u16::from_le_bytes(header[20..22].try_into().unwrap());
    if !(1..=96).contains(&section_count) || optional_size < 70 {
        return Err(invalid("无效 ARM64 PE 节表"));
    }
    let optional = read_fixed::<70>(stream)?;
    if optional[..2] != 0x020B_u16.to_le_bytes() || optional[68..70] != 2_u16.to_le_bytes() {
        return Ok(None);
    }
    let table = offset + 24 + u64::from(optional_size);
    stream.seek(SeekFrom::Start(table))?;
    let mut end = table + 40 * u64::from(section_count);
    for _ in 0..section_count {
        let section = read_fixed::<40>(stream)?;
        let size = u32::from_le_bytes(section[16..20].try_into().unwrap());
        let start = u32::from_le_bytes(section[20..24].try_into().unwrap());
        if size != 0 {
            end = end.max(u64::from(start) + u64::from(size));
        }
    }
    Ok(Some(end))
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
#[path = "portable_tests.rs"]
mod tests;

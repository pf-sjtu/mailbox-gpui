## ADDED Requirements

### Requirement: Blob Zstd 透明压缩与加解密分层

`BlobStore` 写入正文与附件 blob 时，对 `>= 64` 字节且压缩后可缩减体积的载荷 MUST 先使用 5 字节魔数 `b"MBXZ\x01"` 拼接 `zstd::bulk::compress(..., 3)` 压缩载荷（小于 64 字节或不可压缩载荷保持原样写入避免体积膨胀）；当开启加密写入时 MUST **先压缩再执行 AES-256-GCM 加密**（外层仍为 `MBX1` 魔数封装）。读取入口（`read` 与 `read_limited`）MUST 透明兼容 `MBXZ\x01` 压缩块、`MBX1(MBXZ\x01)` 加密压缩块、`MBX1(历史明文)` 历史加密块及历史未压缩明文块。

#### Scenario: 明文与加密 blob 均实现透明压缩与无损往返

- **WHEN** 通过未加密 `BlobStore` 与加密 `BlobStore::open_with_key` 分别写入可压缩正文或附件
- **THEN** 磁盘文件尺寸显著小于原始明文，且未加密磁盘文件以 `MBXZ\x01` 开头、加密磁盘文件以 `MBX1` 开头且内部密文长度体现先压缩收益；`read` 与 `read_limited` 均无损还原原始字节

#### Scenario: 兼容读取历史未压缩明文与历史未压缩密文

- **WHEN** 磁盘上已存在未带 `MBXZ\x01` 头的历史明文 blob 或历史 `MBX1` 未压缩加密 blob
- **THEN** `BlobStore::read` 与 `BlobStore::read_limited` 均正确读取并返回完整或截断后的原始内容，迁移加解密过程不损坏历史数据

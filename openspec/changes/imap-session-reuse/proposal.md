# imap-session-reuse

## 背景

已验证（2026-09-13）：**每个例行文件夹同步最多建立 3 条 TCP+TLS+LOGIN 会话**——信封拉取 1 条、对账 `examine` 1 条、对账 flags 合并会话 1 条；整账户手动同步/多文件夹到期时再按文件夹数倍增。对账的 `examine` 拿到的 UIDVALIDITY/UIDNEXT 与刚刚信封拉取 EXAMINE 的观测完全重复，属于纯浪费。

参照实践：isync/offlineimap/K-9 均在一次运行内复用已认证会话跨 mailbox 操作，不为每个文件夹重连。

## 目标

- 单文件夹例行同步（信封拉取 + flags 对账）MUST 在**一条**已认证会话内完成（现状 3 条）。
- 同账户多文件夹连续同步 SHOULD 复用同一条已认证会话逐夹 EXAMINE；单夹失败 MUST 重连隔离，不得污染后续文件夹。
- 不改变任何同步语义：UIDVALIDITY 重置、删除检测、CONDSTORE 回放、批提交事务边界全部保持。

## 非目标

- 不改 `ImapSource` 既有方法的签名；新能力以带默认回退的新增方法提供，fake source 不受影响。
- IMAP IDLE 推送属于 `imap-idle-inbox`。

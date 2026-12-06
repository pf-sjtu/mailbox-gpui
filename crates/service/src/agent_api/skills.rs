//! 探测、安装及卸载 Mailbox 全局技能。
use mailbox_core::{AppConfig, AppPaths};
use std::{
    collections::HashMap,
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

const SOURCE: &str = include_str!("../../../../skills/mailbox/SKILL.md");
const MARKER: &str = "generated-by: mailbox-app";
const SKILL: &str = "mailbox";
const FILE: &str = "SKILL.md";

#[cfg(test)]
mod tests;

/// 技能目录中 Mailbox 技能的状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SkillStatus {
    /// 目录中没有技能。
    Absent,
    /// 正文与当前应用内置模板一致。
    Installed,
    /// 已安装的技能内容与当前模板不同。
    Update,
    /// 同名路径由其他内容占用。
    Conflict,
}

/// 配置界面可管理的一个技能根目录。
#[derive(Clone, Debug)]
pub struct SkillTarget {
    /// Agent 名称。
    pub name: String,
    /// 面向用户展示的目录。
    pub path: PathBuf,
    /// 是否由用户手动添加。
    pub custom: bool,
    /// 与此前目标共享实际目录。
    pub shared_with: Option<String>,
    /// 当前安装状态。
    pub status: SkillStatus,
}

/// 安装器。路径和可执行文件均可注入，便于隔离测试。
pub struct SkillManager {
    home: PathBuf,
    cli: PathBuf,
    custom: Vec<PathBuf>,
}

impl SkillManager {
    /// 使用指定 home 和 CLI 路径构造安装器。
    #[must_use]
    pub const fn new(home: PathBuf, cli: PathBuf, custom: Vec<PathBuf>) -> Self {
        Self { home, cli, custom }
    }

    /// 读取当前应用的全局技能偏好。
    ///
    /// # Errors
    ///
    /// 当前用户目录或应用配置不可读取时返回错误。
    pub fn current() -> Result<Self, String> {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .ok_or_else(|| "HOME_NOT_FOUND".to_owned())?;
        let config = AppConfig::load_default().map_err(|error| error.to_string())?;
        Ok(Self::new(
            home.into(),
            super::cli_path(),
            config.agent_api.skill_dirs,
        ))
    }

    fn content(&self) -> String {
        SOURCE.replace("{{MAILBOX_AGENT}}", &self.cli.to_string_lossy())
    }

    fn candidates(&self) -> Vec<(String, PathBuf, bool)> {
        let mut targets = Vec::new();
        // Claude 正本只要求 ~/.claude 存在；其余 agent 只在其 skills 目录真实存在时列出，
        // 避免把 agent 不会读取的猜测路径显示成「未安装」。
        let primary = self.home.join(".claude/skills");
        if primary.parent().is_some_and(Path::is_dir) {
            targets.push(("Claude".to_owned(), primary, false));
        }
        let mut add = |name: &str, relative: &str| {
            let path = self.home.join(relative);
            if path.is_dir() {
                targets.push((name.to_owned(), path, false));
            }
        };
        let mut others = fs::read_dir(&self.home)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.starts_with(".claude_"))
            .collect::<Vec<_>>();
        others.sort();
        for name in others {
            add(&name, &format!("{name}/skills"));
        }
        add("Codex", ".codex/skills");
        add("Agents", ".agents/skills");
        add("Pi", ".pi/agent/skills");
        add("Pi", ".pi/skills");
        add("Kiro", ".kiro/skills");
        add("Cursor", ".cursor/skills");
        add("Antigravity", ".gemini/antigravity/skills");
        add("Antigravity CLI", ".gemini/antigravity-cli/skills");
        add("Gemini", ".gemini/config/skills");
        add("Gemini", ".gemini/skills");
        add("OpenCode", ".config/opencode/skills");
        for path in &self.custom {
            if !targets.iter().any(|(_, observed, _)| observed == path) {
                targets.push((String::new(), path.clone(), true));
            }
        }
        targets
    }

    /// 探测已知 Agent，识别共享的真实根目录并比较安装内容。
    #[must_use]
    pub fn targets(&self) -> Vec<SkillTarget> {
        let content = self.content();
        let mut roots = HashMap::<PathBuf, String>::new();
        self.candidates()
            .into_iter()
            .map(|(name, path, custom)| {
                let canonical = canonical_root(&path);
                let shared_with = roots.get(&canonical).cloned();
                roots.entry(canonical).or_insert_with(|| {
                    if custom {
                        path.display().to_string()
                    } else {
                        name.clone()
                    }
                });
                let status = match inspect(&path.join(SKILL)) {
                    Ok(None) => SkillStatus::Absent,
                    Ok(Some(existing)) if existing == content => SkillStatus::Installed,
                    Ok(Some(_)) => SkillStatus::Update,
                    Err(_) => SkillStatus::Conflict,
                };
                SkillTarget {
                    name,
                    path,
                    custom,
                    shared_with,
                    status,
                }
            })
            .collect()
    }

    fn require_target(&self, path: &Path) -> io::Result<()> {
        if self
            .candidates()
            .iter()
            .any(|(_, target, _)| target == path)
        {
            Ok(())
        } else {
            Err(io::ErrorKind::InvalidInput.into())
        }
    }

    /// 安装或更新选中的目标，优先维护 Claude 正本。
    ///
    /// # Errors
    ///
    /// 目标冲突、目录不可用或无法写入模板时返回错误。
    pub fn install(&self, path: &Path) -> io::Result<()> {
        self.install_from(path, path)
    }

    fn install_from(&self, path: &Path, fallback: &Path) -> io::Result<()> {
        self.require_target(path)?;
        let content = self.content();
        let destination = path.join(SKILL);
        inspect(&destination)?;
        let primary = self.home.join(".claude/skills");
        let source_root = if primary.parent().is_some_and(Path::is_dir) {
            &primary
        } else {
            fallback
        };
        let source = source_root.join(SKILL);
        materialize(&source, &content)?;
        if canonical_root(path) == canonical_root(source_root) {
            return Ok(());
        }
        match fs::symlink_metadata(&destination) {
            Ok(metadata) if is_link(&metadata) => {
                if fs::canonicalize(&destination)? == fs::canonicalize(&source)? {
                    Ok(())
                } else {
                    Err(io::ErrorKind::AlreadyExists.into())
                }
            }
            Ok(_) => materialize(&destination, &content),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::create_dir_all(path)?;
                if make_junction(&destination, &source).is_ok() {
                    return Ok(());
                }
                materialize(&destination, &content)
            }
            Err(error) => Err(error),
        }
    }

    /// 安装每个实际目录，保留各目标的独立结果。
    #[must_use]
    pub fn install_all(&self) -> Vec<(PathBuf, io::Result<()>)> {
        let targets = self.targets();
        let Some(source) = targets
            .iter()
            .find(|target| target.shared_with.is_none() && target.status != SkillStatus::Conflict)
        else {
            return Vec::new();
        };
        targets
            .iter()
            .filter(|target| target.shared_with.is_none())
            .map(|target| {
                (
                    target.path.clone(),
                    self.install_from(&target.path, &source.path),
                )
            })
            .collect()
    }

    /// 仅移除安装器管理的技能链接或生成文件。
    ///
    /// # Errors
    ///
    /// 目录中含非生成文件、链接目标未经验证，或文件系统拒绝写入时返回错误。
    pub fn uninstall(&self, path: &Path) -> io::Result<()> {
        self.require_target(path)?;
        let target = path.join(SKILL);
        let metadata = fs::symlink_metadata(&target)?;
        inspect(&target)?;
        if is_link(&metadata) {
            return remove_link(&target);
        }
        let canonical = fs::canonicalize(&target)?;
        for candidate in self.targets() {
            let linked = candidate.path.join(SKILL);
            if fs::symlink_metadata(&linked).is_ok_and(|metadata| is_link(&metadata))
                && fs::canonicalize(&linked).is_ok_and(|path| path == canonical)
            {
                return Err(io::Error::other("SKILL_SHARED_SOURCE"));
            }
        }
        if fs::read_dir(&target)?.any(|entry| !entry.is_ok_and(|entry| entry.file_name() == FILE)) {
            return Err(io::ErrorKind::DirectoryNotEmpty.into());
        }
        fs::remove_file(target.join(FILE))?;
        fs::remove_dir(target)
    }
}

fn canonical_root(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| {
        path.parent()
            .zip(path.file_name())
            .and_then(|(parent, name)| {
                fs::canonicalize(parent)
                    .ok()
                    .map(|parent| parent.join(name))
            })
            .unwrap_or_else(|| path.to_path_buf())
    })
}

fn inspect(target: &Path) -> io::Result<Option<String>> {
    match fs::symlink_metadata(target) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let file = target.join(FILE);
    let metadata = fs::symlink_metadata(&file).map_err(|_| io::ErrorKind::AlreadyExists)?;
    if !metadata.is_file() || is_link(&metadata) || metadata.len() > 256 * 1024 {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let content = fs::read_to_string(file)?;
    let mut lines = content.lines();
    if lines.next() != Some("---")
        || !lines
            .take_while(|line| *line != "---")
            .any(|line| line == MARKER)
    {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    Ok(Some(content))
}

fn materialize(target: &Path, content: &str) -> io::Result<()> {
    let existing = inspect(target)?;
    if fs::symlink_metadata(target).is_ok_and(|metadata| is_link(&metadata)) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if existing.as_deref() == Some(content) {
        return Ok(());
    }
    if existing.is_none() {
        fs::create_dir_all(target.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        fs::create_dir(target)?;
    } else {
        // 用户可能改过带标记的生成文件；更新前留档，卸载时目录非空会拒绝删除。
        fs::copy(target.join(FILE), target.join(format!("{FILE}.bak")))?;
    }
    let result = (|| {
        let mut staged = tempfile::NamedTempFile::new_in(target)?;
        staged.write_all(content.as_bytes())?;
        staged.as_file().sync_all()?;
        if existing.is_some() {
            staged.persist(target.join(FILE))?;
        } else {
            staged.persist_noclobber(target.join(FILE))?;
        }
        Ok(())
    })();
    if result.is_err() && existing.is_none() {
        let _ = fs::remove_dir(target);
    }
    result
}

#[cfg(windows)]
fn is_link(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_link(metadata: &fs::Metadata) -> bool {
    metadata.is_symlink()
}

#[cfg(windows)]
fn make_junction(link: &Path, target: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt as _;
    let link = link.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    let target = target.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    if [link, target]
        .iter()
        .any(|path| path.contains(['%', '!', '"', '\r', '\n']))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let system = std::env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
    let command = PathBuf::from(system).join("System32").join("cmd.exe");
    let result = std::process::Command::new(command)
        .creation_flags(0x0800_0000)
        .raw_arg(format!("/D /V:OFF /C mklink /J \"{link}\" \"{target}\""))
        .output()?;
    if result.status.success() {
        Ok(())
    } else {
        Err(io::Error::other("JUNCTION_FAILED"))
    }
}

#[cfg(not(windows))]
fn make_junction(link: &Path, target: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn remove_link(link: &Path) -> io::Result<()> {
    fs::remove_dir(link)
}

#[cfg(not(windows))]
fn remove_link(link: &Path) -> io::Result<()> {
    fs::remove_file(link)
}

/// 添加或移除用户指定的全局技能目录。
///
/// # Errors
///
/// 目录无效、应用锁定或保存失败时返回错误。
pub fn set_custom(path: &Path, add: bool) -> Result<(), String> {
    crate::require_app_unlocked()?;
    if !path.is_absolute() || (add && !path.is_dir()) {
        return Err("INVALID_SKILL_DIRECTORY".to_owned());
    }
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    AppConfig::update_at_paths(&paths, |config| {
        let dirs = &mut config.agent_api.skill_dirs;
        if add && !dirs.iter().any(|existing| existing == path) {
            dirs.push(path.to_path_buf());
        } else if !add {
            dirs.retain(|existing| existing != path);
        }
    })
    .map_err(|error| error.to_string())?;
    Ok(())
}

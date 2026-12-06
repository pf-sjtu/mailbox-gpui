use super::*;

#[test]
fn shared_directory_and_individual_junction_keep_the_source() {
    let home = tempfile::tempdir().unwrap();
    let source = home.path().join(".claude/skills");
    let alias = home.path().join(".agents/skills");
    let codex = home.path().join(".codex/skills");
    fs::create_dir_all(&source).unwrap();
    fs::create_dir_all(alias.parent().unwrap()).unwrap();
    fs::create_dir_all(&codex).unwrap();
    // 只有 agent 根目录、没有 skills 目录时不应列为目标。
    fs::create_dir_all(home.path().join(".gemini/antigravity")).unwrap();
    make_junction(&alias, &source).unwrap();
    let manager = SkillManager::new(
        home.path().into(),
        home.path().join("邮箱/mailbox-agent.exe"),
        Vec::new(),
    );
    let targets = manager.targets();
    assert_eq!(targets.len(), 3);
    assert_eq!(
        targets
            .iter()
            .find(|target| target.path == alias)
            .unwrap()
            .shared_with
            .as_deref(),
        Some("Claude")
    );
    assert!(
        manager
            .install_all()
            .into_iter()
            .all(|(_, result)| result.is_ok())
    );
    let generated = source.join(SKILL).join(FILE);
    assert!(fs::read_to_string(&generated).unwrap().contains("邮箱"));
    assert!(is_link(&fs::symlink_metadata(codex.join(SKILL)).unwrap()));
    assert!(manager.uninstall(&source).is_err());
    manager.uninstall(&codex).unwrap();
    assert!(generated.is_file());
    assert!(!codex.join(SKILL).exists());
    manager.uninstall(&source).unwrap();
    assert!(!generated.exists());
    assert!(alias.is_dir());
}

#[test]
fn foreign_and_extended_skill_directories_are_preserved() {
    let home = tempfile::tempdir().unwrap();
    let target = home.path().join("custom");
    let skill = target.join(SKILL);
    fs::create_dir_all(&skill).unwrap();
    fs::write(skill.join(FILE), "---\nname: mailbox\n---\nForeign").unwrap();
    let manager = SkillManager::new(
        home.path().into(),
        home.path().join("mailbox-agent.exe"),
        vec![target.clone()],
    );
    assert_eq!(manager.targets()[0].status, SkillStatus::Conflict);
    assert!(manager.install(&target).is_err());
    assert!(manager.uninstall(&target).is_err());
    assert!(
        fs::read_to_string(skill.join(FILE))
            .unwrap()
            .contains("Foreign")
    );
    fs::write(skill.join(FILE), "---\ngenerated-by: mailbox-app\n---\nOld").unwrap();
    fs::write(skill.join("custom.md"), "Keep").unwrap();
    assert_eq!(manager.targets()[0].status, SkillStatus::Update);
    manager.install(&target).unwrap();
    assert_eq!(manager.targets()[0].status, SkillStatus::Installed);
    assert!(
        fs::read_to_string(skill.join("SKILL.md.bak"))
            .unwrap()
            .ends_with("Old")
    );
    assert!(manager.uninstall(&target).is_err());
    assert!(skill.join(FILE).is_file());
    assert_eq!(fs::read_to_string(skill.join("custom.md")).unwrap(), "Keep");
}

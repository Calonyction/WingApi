//! 随应用附带官方 Skill，安装时不联网，也不修改项目或 MCP 授权。
use super::*;
use std::fs;

fn install(parent: &Path) -> std::io::Result<()> {
    let target = parent.join("wingapi");
    if target.try_exists()? || target.is_symlink() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    fs::create_dir_all(parent)?;
    let staging = tempfile::tempdir_in(parent)?;
    for (name, text) in [
        (
            "agents/openai.yaml",
            include_str!("../../../../../skills/wingapi/agents/openai.yaml"),
        ),
        (
            "references/workflows.md",
            include_str!("../../../../../skills/wingapi/references/workflows.md"),
        ),
        (
            "SKILL.md",
            include_str!("../../../../../skills/wingapi/SKILL.md"),
        ),
    ] {
        let file = staging.path().join(name);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(file, text)?;
    }
    fs::rename(staging.path(), target)
}

fn install_for(dir: &str) -> String {
    let Some(home) = std::env::home_dir().filter(|p| p.is_absolute()) else {
        return tr("找不到用户目录").into();
    };
    let parent = home.join(dir);
    let path = parent.join("wingapi");
    match install(&parent) {
        Ok(()) => translated!(
            "已安装，请新建对话 · {}",
            "Installed. Start a new chat · {}",
            path.display()
        ),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            translated!(
                "同名目录已存在，未覆盖 · {}",
                "Existing folder left unchanged · {}",
                path.display()
            )
        }
        Err(e) => translated!("Skill 安装失败 · {e}", "Skill installation failed · {e}"),
    }
}

pub(super) fn show(ui: &mut Ui<'_>, status: &mut String, command: &str) {
    preferences::group(ui, "官方 Skill · 当前用户", |ui| {
        preferences::row(
            ui,
            "WingApi Skill",
            tr("通过 CLI 测试接口，无需配置 MCP。"),
            |ui| {
                if ui.button(tr("安装到 Codex")).small().clicked() {
                    *status = install_for(".agents/skills");
                }
                if ui.button(tr("安装到 Claude Code")).small().clicked() {
                    *status = install_for(".claude/skills");
                }
            },
        );
        line(ui);
        preferences::row(
            ui,
            "使用示例",
            tr("新建对话，粘贴示例，让 AI 预览当前项目的测试用例。"),
            |ui| {
                if ui
                    .button(tr("复制示例"))
                    .small()
                    .disabled(command.is_empty())
                    .clicked()
                {
                    ui.copy_text(&translated!(
                        "使用 WingApi Skill，先运行 {command} ai capabilities_get，再列出当前项目的测试用例和预期结果。只做预览，不发送请求或修改项目。",
                        "Use the WingApi skill. Run {command} ai capabilities_get, then list this project's test cases and expected results. Preview only. Do not send requests or edit the project."
                    ));
                    *status = tr("已复制示例，包含本机 CLI 和项目路径。").into();
                }
            },
        );
        if !status.is_empty() {
            ui.text(status.as_str())
                .text_sm()
                .muted()
                .w_fill()
                .truncate()
                .tooltip(status.as_str());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_bundled_skill_without_overwriting_local_changes() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().join("skills");
        install(&parent).unwrap();
        let skill = parent.join("wingapi");
        assert!(skill.join("agents/openai.yaml").is_file());
        assert!(skill.join("references/workflows.md").is_file());
        let entry = skill.join("SKILL.md");
        assert!(
            fs::read_to_string(&entry)
                .unwrap()
                .contains("name: wingapi")
        );
        fs::write(&entry, "保留本机内容").unwrap();
        assert_eq!(
            install(&parent).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(entry).unwrap(), "保留本机内容");
    }
}

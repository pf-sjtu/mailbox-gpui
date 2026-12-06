use super::{SettingsView, widgets::column};
use gpui_kit::{
    Context, Div, ParentElement, StatefulInteractiveElement, Styled, Window,
    prelude::FluentBuilder as _,
};

use mailbox_service::dtos::LlmConfigStatusDto;

pub(super) enum ModelAccess {
    Disabled,
    ConsentRequired,
    ModelRequired,
    CredentialRequired,
    Allowed,
}

impl From<&LlmConfigStatusDto> for ModelAccess {
    fn from(value: &LlmConfigStatusDto) -> Self {
        if !value.enabled {
            Self::Disabled
        } else if !value.privacy_notice_acknowledged {
            Self::ConsentRequired
        } else if value
            .model
            .as_deref()
            .is_none_or(|model| model.trim().is_empty())
        {
            Self::ModelRequired
        } else if value.requires_api_key && !value.has_api_key {
            Self::CredentialRequired
        } else {
            Self::Allowed
        }
    }
}

pub(super) struct RedactionStatus {
    pub enabled: bool,
    pub reachable: Option<bool>,
}

impl SettingsView {
    pub(super) fn collapsible(
        &self,
        id: &'static str,
        label: &'static str,
        body: Option<Div>,
        cx: &Context<Self>,
    ) -> Div {
        column()
            .child(
                self.button(
                    id,
                    label,
                    false,
                    move |view, _, cx| {
                        if !view.expanded.remove(id) {
                            view.expanded.insert(id);
                        }
                        cx.notify();
                    },
                    cx,
                )
                .aria_expanded(body.is_some())
                .self_start(),
            )
            .when_some(body, ParentElement::child)
    }

    pub(super) fn outbound_block(&self) -> Option<&'static str> {
        Some(match self.form.ai.saved_llm {
            Some(ModelAccess::Allowed) => return None,
            Some(ModelAccess::Disabled) => {
                self.local("AI 外发总开关已关闭", "AI external access is switched off")
            }
            Some(ModelAccess::ConsentRequired) => self.local(
                "尚未保存外发授权",
                "External access has not been authorized",
            ),
            Some(ModelAccess::ModelRequired) => {
                self.local("尚未配置模型", "No model is configured")
            }
            Some(ModelAccess::CredentialRequired) => self.local(
                "模型服务需要 API 密钥",
                "The model provider requires an API key",
            ),
            None => self.local("正在读取外发配置", "Reading external access settings"),
        })
    }

    pub(super) fn outbound_status(&mut self, window: &Window, cx: &Context<Self>) -> Div {
        if !self.jobs.contains_key("deid-load") {
            self.read_deid(window, cx);
        }
        if !self.jobs.contains_key("jev-load") {
            self.read_jev(window, cx);
        }
        let deid = self.form.deid.saved.as_ref();
        let path = match (self.outbound_block(), deid) {
            (Some(reason), _) => format!("{} · {reason}", self.local("常规模型外发暂停", "General model external access paused")),
            (None, Some(status)) if status.enabled && status.reachable == Some(false) => self.local(
                "本机脱敏网关暂不可用。邮件内容会等到脱敏成功后才可外发。",
                "The local redaction gateway is unavailable. Sending is blocked until redaction succeeds.",
            ).to_owned(),
            (None, Some(status)) if status.enabled => self.local(
                "邮件内容 → 本机脱敏网关 → 模型服务。脱敏失败会阻止外发。",
                "Mail content → local redaction gateway → model provider. Failed redaction blocks sending.",
            ).to_owned(),
            (None, Some(_)) => self.local(
                "邮件内容 → 模型服务。当前未启用本机脱敏。",
                "Mail content → model provider. Local redaction is off.",
            ).to_owned(),
            (None, None) => self.local("脱敏状态暂不可核实。", "Redaction status is unavailable.").to_owned(),
        };
        let jev = match self.form.jev.saved_enabled {
            Some(false) => self.local("Jev 外发已关闭", "Jev external access is off"),
            Some(true) if self.form.ai.saved_llm.is_some() && !self.form.ai.saved_consent => self
                .local(
                    "Jev 外发已暂停，等待共享外发授权",
                    "Jev external access is paused pending shared consent",
                ),
            Some(true)
                if deid.is_some_and(|status| status.enabled && status.reachable == Some(false)) =>
            {
                self.local(
                    "Jev 外发等待本机脱敏网关恢复",
                    "Jev waits for the local redaction gateway",
                )
            }
            Some(true) if self.form.ai.saved_consent => self.local(
                "Jev 已获得外发授权，使用下方脱敏策略",
                "Jev is authorized and follows the redaction policy below",
            ),
            _ => self.local("正在核实 Jev 外发状态", "Checking Jev external access"),
        };
        let redaction = match deid {
            Some(status) if status.enabled => self.local("本机脱敏已启用", "Local redaction is on"),
            Some(_) => self.local("本机脱敏已关闭", "Local redaction is off"),
            None => self.local("本机脱敏状态待核实", "Checking local redaction"),
        };
        self.setting_card(
            "ai-outbound",
            self.local("外发状态", "External access"),
            "",
            column()
                .child(self.hint(path))
                .child(self.hint(jev))
                .child(self.hint(redaction))
                .child(
                    self.button(
                        "ai-redaction-link",
                        self.local("在隐私与安全中修改", "Edit in Privacy & security"),
                        false,
                        |this, window, cx| {
                            this.with_shell(window, cx, |shell, window, cx| {
                                shell.open_setting("settings.privacy.redaction", window, cx);
                            });
                        },
                        cx,
                    )
                    .self_start(),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outbound_state_requires_the_saved_switch_consent_and_model_credentials() {
        let mut config = LlmConfigStatusDto {
            enabled: false,
            privacy_notice_acknowledged: false,
            base_url: Some("https://example.invalid".into()),
            model: None,
            max_tokens: 512,
            temperature: "0.3".into(),
            timeout_secs: 30,
            summarize_max_input_chars: 6000,
            has_api_key: false,
            requires_api_key: true,
        };
        assert!(matches!(ModelAccess::from(&config), ModelAccess::Disabled));
        config.enabled = true;
        assert!(matches!(
            ModelAccess::from(&config),
            ModelAccess::ConsentRequired
        ));
        config.privacy_notice_acknowledged = true;
        assert!(matches!(
            ModelAccess::from(&config),
            ModelAccess::ModelRequired
        ));
        config.model = Some("fixture-model".into());
        assert!(matches!(
            ModelAccess::from(&config),
            ModelAccess::CredentialRequired
        ));
        config.has_api_key = true;
        assert!(matches!(ModelAccess::from(&config), ModelAccess::Allowed));
        config.has_api_key = false;
        config.requires_api_key = false;
        assert!(matches!(ModelAccess::from(&config), ModelAccess::Allowed));
    }
}

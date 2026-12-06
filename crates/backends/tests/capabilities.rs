//! 后端能力模型测试。

use mailbox_backends::{
    BackendCapabilities, BackendFeatureSet, FlagCapability, FolderCapability, MoveCapability,
    PushCapability, SendCapability,
};
use mailbox_core::ProtocolKind;

#[test]
fn capabilities_describe_backend_features_without_bool_flags() {
    let capabilities = BackendCapabilities {
        protocol: ProtocolKind::ImapSmtp,
        features: BackendFeatureSet {
            folders: FolderCapability::Server,
            flags: FlagCapability::Server,
            move_messages: MoveCapability::Native,
            push: PushCapability::Realtime,
            send: SendCapability::Smtp,
        },
    };

    assert_eq!(capabilities.protocol, ProtocolKind::ImapSmtp);
    assert_eq!(capabilities.features.move_messages, MoveCapability::Native);
    assert_eq!(capabilities.features.push, PushCapability::Realtime);
}

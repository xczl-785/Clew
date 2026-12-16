use super::*;

#[derive(Clone, Debug)]
pub(crate) enum SessionPreparationError {
    History(Option<clew::ModelErrorReason>),
    ThreadAlreadyActive,
    Other(Text),
}

/// Recovery diagnostics keep their existing localized rendering; startup can
/// also carry the concrete writer-lock reason to its process boundary.
pub(crate) enum ThreadSwitchFailure {
    ThreadAlreadyActive(Text),
    Other(Text),
}
impl ThreadSwitchFailure {
    pub(crate) fn into_message(self) -> Text {
        match self {
            Self::ThreadAlreadyActive(message) | Self::Other(message) => message,
        }
    }
}

impl From<String> for SessionPreparationError {
    fn from(message: String) -> Self {
        Self::Other(message.into())
    }
}

impl From<Text> for SessionPreparationError {
    fn from(message: Text) -> Self {
        Self::Other(message)
    }
}
impl SessionPreparationError {
    pub fn message(&self) -> clew::i18n::Text {
        use clew::i18n::messages;
        match self {
            Self::Other(error) => error.into(),
            Self::ThreadAlreadyActive => self.to_string().into(),
            Self::History(Some(clew::ModelErrorReason::HistoryProjectionInvalid)) => {
                messages::ui_selection_history_invalid().into()
            }
            Self::History(_) => messages::ui_selection_history_replay().into(),
        }
    }
}
impl std::fmt::Display for SessionPreparationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use clew::ModelErrorReason;
        match self {
            Self::Other(Text::Literal(message)) => f.write_str(message),
            Self::Other(Text::Message(message)) => f.write_str(message.key()),
            Self::Other(Text::Lines(_))=> f.write_str("session preparation failed"),
            Self::ThreadAlreadyActive => f.write_str("thread reopen failed: ThreadAlreadyActive"),
            Self::History(reason) => f.write_str(match reason {
                Some(ModelErrorReason::HistoryProjectionInvalid) =>
                    "当前历史无法安全构造目标请求，请检查历史完整性；原始记录未改写，也可新建对话继续",
                _ => "当前历史未通过所选接入的回放校验；请选择兼容模型，或新建对话",
            }),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum ModelSelectionError {
    Rejected(SessionPreparationError),
    Restored(SessionPreparationError),
    RestoreFailed {
        candidate: SessionPreparationError,
        fallback: SessionPreparationError,
        path: PathBuf,
    },
}

impl ModelSelectionError {
    pub fn message(&self) -> clew::i18n::Message {
        use clew::i18n::messages;
        match self {
            Self::Rejected(error) => messages::ui_selection_rejected(error.message()),
            Self::Restored(error) => messages::ui_selection_restored(error.message()),
            Self::RestoreFailed {
                candidate,
                fallback,
                path,
            } => messages::ui_selection_restore_failed(
                candidate.message(),
                fallback.message(),
                path.display().to_string(),
            ),
        }
    }
}
impl std::fmt::Display for ModelSelectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rejected(error) => write!(f, "模型未切换：{error}"),
            Self::Restored(error) => write!(
                f,
                "模型未切换：{error}。已用原配置恢复原模型，原对话记录保留"
            ),
            Self::RestoreFailed {
                candidate,
                fallback,
                path,
            } => write!(
                f,
                "模型未切换：{candidate}。原配置恢复也失败：{fallback}。当前无法继续提问；原对话路径保留：{}。可重新选择模型尝试恢复，或新建对话",
                path.display()
            ),
        }
    }
}

use iv_core::t;
use std::error::Error as StdError;
use std::fmt;

/// 이미지 소스를 열거나 항목을 읽는 중 생긴 오류. `User` 의 메시지는 사용자에게 그대로 보여 준다
/// (C# `ImageSourceException`).
#[derive(Debug)]
pub enum SourceError {
    Cancelled,
    User {
        message: String,
        source: Option<Box<dyn StdError + Send + Sync>>,
    },
}

impl SourceError {
    pub fn user(message: impl Into<String>) -> Self {
        SourceError::User {
            message: message.into(),
            source: None,
        }
    }

    pub fn user_with(
        message: impl Into<String>,
        source: impl Into<Box<dyn StdError + Send + Sync>>,
    ) -> Self {
        SourceError::User {
            message: message.into(),
            source: Some(source.into()),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(self, SourceError::Cancelled)
    }

    /// 사용자에게 보여 줄 메시지.
    pub fn message(&self) -> &str {
        match self {
            SourceError::Cancelled => t!("error.operation_cancelled"),
            SourceError::User { message, .. } => message,
        }
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl StdError for SourceError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            SourceError::User {
                source: Some(s), ..
            } => Some(s.as_ref() as &(dyn StdError + 'static)),
            _ => None,
        }
    }
}

//! 작업 취소 신호 (C# `CancellationToken` 대응).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// 복제해서 여러 작업에 나눠 줄 수 있는 취소 신호. 한 번 취소하면 되돌릴 수 없다.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// 취소되지 않는 신호.
    pub fn none() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

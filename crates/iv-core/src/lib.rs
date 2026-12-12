//! ImageViewer 의 UI 와 무관한 핵심 로직 (C# `Models` · `Helpers` · 일부 `Services` 이식).
//!
//! - [`models`]: 이미지 항목 · 소스 · 열거형
//! - [`settings`]: `settings.json` (C# 판과 같은 파일 · 형식) 읽기 · 보정 · 3방향 병합 저장
//! - [`natural_sort`]: 탐색기와 같은 자연 정렬
//! - [`navigation`] · [`comic`] · [`slideshow`]: 이전/다음 · 2페이지 펼침 · 슬라이드쇼 순서
//! - [`resize`] · [`transform`]: 표시 배율 · 회전/반전
//! - [`lru`]: 개수 · 비용 상한 LRU 캐시
//! - [`format`] · [`file_size`]: 지원 확장자 · 헤더 검사 · 크기 표기

pub mod cancel;
pub mod cmdline;
pub mod comic;
pub mod file_size;
pub mod format;
pub mod i18n;
mod json_lenient;
pub mod logging;
pub mod lru;
pub mod models;
pub mod natural_sort;
pub mod navigation;
pub mod paths;
pub mod resize;
pub mod settings;
pub mod slideshow;
pub mod transform;

pub use cancel::CancelToken;
pub use models::*;

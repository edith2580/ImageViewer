//! 업데이트 확인 · 다운로드 (C# `UpdateService` 의 네트워크 부분).
//!
//! 작업 스레드에서 부르는 동기 API 다. 다운로드는 [`AtomicBool`] 로 취소할 수 있고,
//! 받은 데이터가 [`UpdateClient::stall_timeout`] 동안 없으면(서버 · 연결이 멈춤) 중단한다.
//! 전체 시간은 제한하지 않는다 (느린 연결에서도 계속 받고 있으면 끝까지 받는다).

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::{
    MAX_SMALL_FILE_BYTES, PUBLIC_KEY, REPOSITORY, ReleaseAsset, ReleaseInfo, Sha256Hasher,
    UpdateError, UpdatePackage, Version, is_allowed_download_url, parse_release, plan_package,
    verify_package,
};

/// 릴리스 정보 · 확인값 요청의 연결 · 읽기 제한 시간.
const API_TIMEOUT: Duration = Duration::from_secs(20);

/// 다운로드가 끝나지 못한 이유.
#[derive(Debug)]
pub enum DownloadError {
    /// 사용자가 취소했다 (받다 만 파일은 지웠다).
    Cancelled,
    Failed(UpdateError),
}

impl From<UpdateError> for DownloadError {
    fn from(e: UpdateError) -> Self {
        Self::Failed(e)
    }
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("취소했습니다."),
            Self::Failed(e) => e.fmt(f),
        }
    }
}

/// 릴리스 정보 주소의 기준 (끝이 `/` 인 주소). 최신 릴리스는 이 아래 `releases/latest`.
///
/// 개발 빌드에서만 환경 변수 `IMAGEVIEWER_UPDATE_FEED` 로 로컬 테스트 서버를 가리킬 수 있다 (C# 판과 같음).
pub fn default_feed_base() -> String {
    if cfg!(debug_assertions)
        && let Ok(feed) = std::env::var("IMAGEVIEWER_UPDATE_FEED")
        && !feed.trim().is_empty()
    {
        let feed = feed.trim();
        return if feed.ends_with('/') {
            feed.to_string()
        } else {
            format!("{feed}/")
        };
    }
    format!("https://api.github.com/repos/{REPOSITORY}/")
}

/// GitHub 릴리스로 새 버전을 확인하고 내려받는다.
pub struct UpdateClient {
    feed_base: String,
    public_key: Option<String>,
    pub current: Version,
    /// 다운로드 중 이 시간 동안 받은 데이터가 없으면 중단한다.
    pub stall_timeout: Duration,
}

impl Default for UpdateClient {
    fn default() -> Self {
        Self::new(
            default_feed_base(),
            Some(default_public_key()),
            Version::current(),
        )
    }
}

/// 릴리스 서명 확인용 공개키. 개발 빌드에서만 `IMAGEVIEWER_UPDATE_PUBLIC_KEY` 로 시험용 키를 쓸 수 있다.
fn default_public_key() -> String {
    if cfg!(debug_assertions)
        && let Ok(key) = std::env::var("IMAGEVIEWER_UPDATE_PUBLIC_KEY")
        && !key.trim().is_empty()
    {
        return key.trim().to_string();
    }
    PUBLIC_KEY.to_string()
}

impl UpdateClient {
    pub fn new(feed_base: impl Into<String>, public_key: Option<String>, current: Version) -> Self {
        let mut feed_base = feed_base.into();
        if !feed_base.ends_with('/') {
            feed_base.push('/');
        }
        Self {
            feed_base,
            public_key,
            current,
            stall_timeout: Duration::from_secs(30),
        }
    }

    fn agent(&self, read_timeout: Duration) -> ureq::Agent {
        ureq::AgentBuilder::new()
            .timeout_connect(API_TIMEOUT)
            .timeout_read(read_timeout)
            .user_agent(&format!("ImageViewer-Updater/{}", self.current))
            .build()
    }

    /// 최신 릴리스 (임시 · 사전 릴리스 제외). 릴리스가 하나도 없으면 None.
    pub fn latest_release(&self) -> Result<Option<ReleaseInfo>, UpdateError> {
        let url = format!("{}releases/latest", self.feed_base);
        let response = match self
            .agent(API_TIMEOUT)
            .get(&url)
            .set("Accept", "application/vnd.github+json")
            .call()
        {
            Ok(r) => r,
            // 릴리스 없음 (또는 비공개 저장소)
            Err(ureq::Error::Status(404, _)) => return Ok(None),
            Err(ureq::Error::Status(code, _)) => {
                return Err(UpdateError(format!(
                    "업데이트 정보를 가져오지 못했습니다. (HTTP {code})"
                )));
            }
            Err(ureq::Error::Transport(e)) => {
                log::warn!("업데이트 서버 연결 실패: {e}");
                return Err(UpdateError(
                    "업데이트 서버에 연결하지 못했습니다. 인터넷 연결을 확인해 주세요.".into(),
                ));
            }
        };
        let json = response.into_string().map_err(|e| {
            log::warn!("업데이트 정보 읽기 실패: {e}");
            UpdateError("업데이트 서버에 연결하지 못했습니다. 인터넷 연결을 확인해 주세요.".into())
        })?;
        parse_release(&json)
            .map(Some)
            .ok_or_else(|| UpdateError("업데이트 정보의 형식이 올바르지 않습니다.".into()))
    }

    /// 받을 파일과 그 SHA-256 을 정한다. 서명된 SHA256SUMS.txt 에서만 값을 얻는다.
    pub fn resolve_package(
        &self,
        release: &ReleaseInfo,
        kind: crate::InstallKind,
    ) -> Result<UpdatePackage, UpdateError> {
        let pending = plan_package(release, kind, self.public_key.as_deref())?;
        let sums = self.download_small(&pending.sums_asset, "파일 확인값(SHA256SUMS.txt)")?;
        let signature =
            self.download_small(&pending.signature_asset, "릴리스 서명(SHA256SUMS.txt.sig)")?;
        let key = self.public_key.as_deref().unwrap_or_default();
        verify_package(&pending, &sums, &signature, key).inspect_err(|_| {
            log::warn!("업데이트 서명 · 확인값 확인 실패: {}", release.tag);
        })
    }

    /// 확인값 · 서명처럼 작은 파일을 받는다 ([`MAX_SMALL_FILE_BYTES`] 를 넘으면 거부).
    fn download_small(&self, asset: &ReleaseAsset, what: &str) -> Result<Vec<u8>, UpdateError> {
        require_allowed(&asset.download_url)?;
        let failed = || UpdateError(format!("{what}을(를) 받지 못했습니다."));
        let response = match self.agent(API_TIMEOUT).get(&asset.download_url).call() {
            Ok(r) => r,
            Err(ureq::Error::Status(code, _)) => {
                return Err(UpdateError(format!(
                    "{what}을(를) 받지 못했습니다. (HTTP {code})"
                )));
            }
            Err(e) => {
                log::warn!("{what} 받기 실패: {e}");
                return Err(failed());
            }
        };
        let mut data = Vec::new();
        response
            .into_reader()
            .take(MAX_SMALL_FILE_BYTES as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| failed())?;
        if data.len() > MAX_SMALL_FILE_BYTES {
            return Err(UpdateError(format!("{what}이(가) 너무 큽니다.")));
        }
        Ok(data)
    }

    /// `target` 으로 내려받는다. 먼저 `.part` 에 받고, SHA-256 이 맞을 때만 최종 이름으로 바꾼다.
    /// 값이 다르면 받은 파일을 지우고 오류. `progress` 는 0..=1.
    pub fn download(
        &self,
        package: &UpdatePackage,
        target: &Path,
        progress: &mut dyn FnMut(f64),
        cancel: &AtomicBool,
    ) -> Result<(), DownloadError> {
        require_allowed(&package.asset.download_url)?;
        let part = part_path(target);
        let result = self.download_to(package, &part, progress, cancel);
        let result = result.and_then(|()| {
            replace_file(&part, target).map_err(|e| {
                DownloadError::Failed(UpdateError(format!(
                    "업데이트 파일을 저장하지 못했습니다.\n{e}"
                )))
            })
        });
        let _ = std::fs::remove_file(&part);
        if result.is_ok() {
            log::info!(
                "업데이트 파일을 받았습니다: {}",
                target.file_name().unwrap_or_default().to_string_lossy()
            );
        }
        result
    }

    fn download_to(
        &self,
        package: &UpdatePackage,
        part: &Path,
        progress: &mut dyn FnMut(f64),
        cancel: &AtomicBool,
    ) -> Result<(), DownloadError> {
        let stalled = || {
            DownloadError::Failed(UpdateError(
                "업데이트 서버가 응답하지 않아 다운로드를 중단했습니다. 잠시 뒤 다시 시도해 주세요."
                    .into(),
            ))
        };
        let response = match self
            .agent(self.stall_timeout)
            .get(&package.asset.download_url)
            .call()
        {
            Ok(r) => r,
            Err(ureq::Error::Status(code, _)) => {
                return Err(
                    UpdateError(format!("업데이트 파일을 받지 못했습니다. (HTTP {code})")).into(),
                );
            }
            Err(ureq::Error::Transport(e)) => {
                log::warn!("업데이트 파일 받기 실패: {e}");
                return Err(if is_timeout_message(&e.to_string()) {
                    stalled()
                } else {
                    UpdateError("업데이트 파일을 받는 중 연결이 끊겼습니다.".into()).into()
                });
            }
        };
        if cancel.load(Ordering::Relaxed) {
            return Err(DownloadError::Cancelled);
        }

        let total = response
            .header("Content-Length")
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(package.asset.size);
        let mut input = response.into_reader();
        let mut output = File::create(part).map_err(|e| {
            DownloadError::Failed(UpdateError(format!(
                "업데이트 파일을 저장하지 못했습니다.\n{e}"
            )))
        })?;
        let mut hash = Sha256Hasher::new();
        let mut buffer = vec![0u8; 1 << 16];
        let mut done = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(DownloadError::Cancelled);
            }
            let read = match input.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    log::warn!(
                        "업데이트 파일 다운로드가 {}초 동안 멈춰 중단했습니다: {}",
                        self.stall_timeout.as_secs(),
                        package.asset.name
                    );
                    return Err(stalled());
                }
                Err(e) => {
                    log::warn!("업데이트 파일 받기 실패: {e}");
                    return Err(
                        UpdateError("업데이트 파일을 받는 중 연결이 끊겼습니다.".into()).into(),
                    );
                }
            };
            hash.update(&buffer[..read]);
            output.write_all(&buffer[..read]).map_err(|e| {
                DownloadError::Failed(UpdateError(format!(
                    "업데이트 파일을 저장하지 못했습니다.\n{e}"
                )))
            })?;
            done += read as u64;
            if total > 0 {
                progress((done as f64 / total as f64).min(1.0));
            }
        }
        output.flush().ok();
        drop(output);

        let actual = hash.finish_hex();
        if !actual.eq_ignore_ascii_case(&package.sha256) {
            log::warn!(
                "업데이트 파일 SHA-256 불일치: {} 예상 {}, 실제 {actual}",
                package.asset.name,
                package.sha256
            );
            return Err(UpdateError(
                "받은 파일의 확인값(SHA-256)이 맞지 않아 설치하지 않았습니다. 잠시 뒤 다시 시도해 주세요."
                    .into(),
            )
            .into());
        }
        Ok(())
    }
}

fn require_allowed(url: &str) -> Result<(), UpdateError> {
    if is_allowed_download_url(url) {
        Ok(())
    } else {
        Err(UpdateError(
            "업데이트 파일 주소가 HTTPS 가 아닙니다.".into(),
        ))
    }
}

fn is_timeout_message(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    t.contains("timed out") || t.contains("timeout")
}

/// `target` 옆의 받는 중 파일 (`이름.part`).
pub fn part_path(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

/// `from` 을 `to` 로 옮긴다 (있으면 덮어쓴다).
fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        std::fs::remove_file(to)?;
    }
    std::fs::rename(from, to)
}

//! 자동 업데이트의 확인 · 검증 로직 (C# `Services/Updates/UpdateService.cs` 의 네트워크 밖 부분).
//!
//! - 최신 릴리스: `GET https://api.github.com/repos/{저장소}/releases/latest` 의 JSON 을 [`parse_release`] 로 읽는다.
//! - 설치 버전은 `ImageViewer-x.y.z-setup.exe`, 포터블은 `ImageViewer-x.y.z-portable.exe` 를 받는다.
//! - 받을 파일의 SHA-256 은 릴리스의 `SHA256SUMS.txt` 에서만 얻고, 그 파일은 `SHA256SUMS.txt.sig`
//!   (ECDSA P-256 / SHA-256, Base64 로 적은 DER 서명)을 앱에 들어 있는 공개키로 확인한 뒤에만 믿는다.
//!   GitHub 가 계산한 digest 는 같은 릴리스에서 오므로 진위 확인에는 쓰지 않고, 있으면 값이 같은지만 본다.
//!
//! 서명 형식 · 공개키 · 파일 이름이 C# 판과 같으므로, 같은 릴리스 워크플로(`openssl dgst -sha256 -sign`)로 서명한
//! 릴리스를 C# 판과 Rust 판이 모두 받아들인다.
//!
//! 다운로드(HTTP)는 [`net`], 받은 업데이트 적용(설치 프로그램 실행 · 포터블 교체)은 [`install`] 에 있다.

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePublicKey;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// 업데이트를 확인할 GitHub 저장소 (C# csproj 의 `UpdateRepository`).
pub const REPOSITORY: &str = "edith2580/ImageViewer";

/// 릴리스 서명(SHA256SUMS.txt.sig) 확인용 ECDSA P-256 공개키 (SubjectPublicKeyInfo, Base64).
/// C# csproj 의 `UpdatePublicKey` 와 같아야 한다 (테스트가 확인한다). 비밀키는 GitHub 의 release-signing 환경에만 있다.
pub const PUBLIC_KEY: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE8IkVfAPLtZzC3+VX8UZdqxWic7b0Z21tSsG2aBWpghHItSx8oPrsLUZqFpaQpzBj9eGif5RLbefQA6oyeEt3bg==";

pub const SUMS_FILE_NAME: &str = "SHA256SUMS.txt";
pub const SIGNATURE_FILE_NAME: &str = "SHA256SUMS.txt.sig";
pub const SETUP_SUFFIX: &str = "-setup.exe";
pub const PORTABLE_SUFFIX: &str = "-portable.exe";

/// 확인값 · 서명 파일의 최대 크기 (이보다 크면 받지 않는다).
pub const MAX_SMALL_FILE_BYTES: usize = 64 * 1024;

/// 최신 릴리스 정보 주소.
pub fn latest_release_url(repository: &str) -> String {
    format!("https://api.github.com/repos/{repository}/releases/latest")
}

/// 사용자에게 그대로 보여 줄 업데이트 오류 메시지.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateError(pub String);

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UpdateError {}

fn err<T>(message: impl Into<String>) -> Result<T, UpdateError> {
    Err(UpdateError(message.into()))
}

/// 세 자리 버전 (C# `Version(major, minor, build)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// 이 빌드의 버전 (워크스페이스 `version`).
    /// 사전 릴리스 빌드(`1.2.0-beta.1`)는 꼬리표를 뗀 `1.2.0` 으로 본다 (같은 번호의 정식 판으로 되돌아가지 않게).
    pub fn current() -> Self {
        Self::from_package_version(env!("CARGO_PKG_VERSION"))
    }

    /// Cargo 버전 문자열 → 세 자리 버전 (`-` · `+` 꼬리표는 무시).
    pub fn from_package_version(text: &str) -> Self {
        let core = text.split(['-', '+']).next().unwrap_or(text);
        parse_version(core).unwrap_or(Self::new(0, 0, 0))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// "v1.2.3" · "1.2.3" → 1.2.3, "1.2" → 1.2.0. "-beta" 같은 꼬리표가 붙은 사전 버전이나 형식이 다르면 None.
pub fn parse_version(text: &str) -> Option<Version> {
    let t = text.trim();
    let t = t.strip_prefix(['v', 'V']).unwrap_or(t);
    let parts: Vec<&str> = t.split('.').collect();
    if !(2..=4).contains(&parts.len()) {
        return None;
    }
    let mut numbers = Vec::with_capacity(parts.len());
    for p in &parts {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        numbers.push(p.parse::<u32>().ok().filter(|&n| n <= i32::MAX as u32)?);
    }
    Some(Version::new(
        numbers[0],
        numbers[1],
        numbers.get(2).copied().unwrap_or(0),
    ))
}

/// 릴리스에 올라간 파일 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
    /// GitHub 가 계산한 SHA-256 (소문자 16진수). 진위 확인에는 쓰지 않는다.
    pub sha256: Option<String>,
}

/// GitHub 의 최신 릴리스.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: Version,
    pub tag: String,
    pub page_url: String,
    pub notes: String,
    pub assets: Vec<ReleaseAsset>,
}

impl ReleaseInfo {
    fn find_asset(&self, name: &str) -> Option<&ReleaseAsset> {
        self.assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
    }
}

/// 절대 주소인지 (scheme://...).
fn is_absolute_url(text: &str) -> bool {
    match text.split_once("://") {
        Some((scheme, rest)) => {
            !scheme.is_empty()
                && scheme
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
                && !rest.is_empty()
        }
        None => false,
    }
}

/// GitHub 릴리스 JSON 을 읽는다. 버전 태그가 아니거나 임시 · 사전 릴리스면 None.
pub fn parse_release(json: &str) -> Option<ReleaseInfo> {
    let root: Value = serde_json::from_str(json).ok()?;
    if root.get("draft") == Some(&Value::Bool(true))
        || root.get("prerelease") == Some(&Value::Bool(true))
    {
        return None;
    }
    let str_of = |v: &Value, name: &str| v.get(name).and_then(Value::as_str).map(str::to_owned);

    let tag = str_of(&root, "tag_name")?;
    let version = parse_version(&tag)?;
    let page_url = str_of(&root, "html_url").filter(|u| is_absolute_url(u))?;

    let assets = root
        .get("assets")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    let name = str_of(a, "name")?;
                    let download_url =
                        str_of(a, "browser_download_url").filter(|u| is_absolute_url(u))?;
                    let size = a.get("size").and_then(Value::as_u64).unwrap_or(0);
                    let sha256 = str_of(a, "digest").and_then(|d| parse_digest(&d));
                    Some(ReleaseAsset {
                        name,
                        download_url,
                        size,
                        sha256,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Some(ReleaseInfo {
        version,
        tag,
        page_url,
        notes: str_of(&root, "body").unwrap_or_default(),
        assets,
    })
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// GitHub asset digest "sha256:abcd..." → 소문자 16진수.
pub fn parse_digest(digest: &str) -> Option<String> {
    const PREFIX: &str = "sha256:";
    if digest.len() < PREFIX.len() || !digest[..PREFIX.len()].eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let hex = digest[PREFIX.len()..].trim().to_ascii_lowercase();
    is_sha256_hex(&hex).then_some(hex)
}

/// sha256sum 형식("hash  파일명" 또는 "hash *파일명")에서 파일 하나의 값을 찾는다 (파일명은 대소문자 무시).
pub fn find_in_sums(sums: &str, file_name: &str) -> Option<String> {
    sums.split('\n').find_map(|raw| {
        let line = raw.trim();
        let (hash, rest) = line.split_once(' ')?;
        let hash = hash.to_ascii_lowercase();
        let name = rest.trim_start_matches([' ', '*']);
        (is_sha256_hex(&hash) && name.eq_ignore_ascii_case(file_name)).then_some(hash)
    })
}

/// 앱이 설치된 방식.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallKind {
    /// 설치 프로그램으로 설치: 새 설치 파일을 조용히 실행해 업데이트.
    Installed,
    /// 단일 실행 파일(포터블): 같은 폴더에 새 exe 를 받아 바꿔 끼운다.
    Portable,
    /// 개발 빌드 등: 자동 설치하지 않고 다운로드 페이지만 연다.
    Unsupported,
}

/// 설치 방식에 맞는 파일 (설치 버전 = -setup.exe, 포터블 = -portable.exe).
pub fn select_asset(release: &ReleaseInfo, kind: InstallKind) -> Option<&ReleaseAsset> {
    let suffix = match kind {
        InstallKind::Installed => SETUP_SUFFIX,
        InstallKind::Portable => PORTABLE_SUFFIX,
        InstallKind::Unsupported => return None,
    };
    release.assets.iter().find(|a| {
        a.name.len() >= suffix.len()
            && a.name[a.name.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
    })
}

/// `data` 에 대한 ECDSA P-256 / SHA-256 서명(Base64, DER 또는 r||s)을 공개키(SubjectPublicKeyInfo, Base64)로 확인한다.
pub fn verify_signature(data: &[u8], signature_base64: &str, public_key_base64: &str) -> bool {
    let decode = |text: &str| {
        let compact: String = text.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        BASE64.decode(compact).ok()
    };
    let (Some(signature), Some(key)) = (decode(signature_base64), decode(public_key_base64)) else {
        return false;
    };
    let Ok(key) = VerifyingKey::from_public_key_der(&key) else {
        return false; // P-256 이 아닌 키 포함
    };

    let der = Signature::from_der(&signature).ok();
    let fixed = Signature::from_slice(&signature).ok();
    [der, fixed]
        .into_iter()
        .flatten()
        .any(|sig| key.verify(data, &sig).is_ok())
}

/// 서명 확인 전에 정한 것: 받을 파일과, 함께 받아야 할 확인값 · 서명 파일.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingPackage {
    pub asset: ReleaseAsset,
    pub sums_asset: ReleaseAsset,
    pub signature_asset: ReleaseAsset,
}

/// 확인을 마친 업데이트 파일과 그 SHA-256.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdatePackage {
    pub asset: ReleaseAsset,
    pub sha256: String,
}

/// 받을 파일을 고른다. 파일 · 확인값 · 서명 중 하나라도 없거나 공개키가 없으면 오류.
pub fn plan_package(
    release: &ReleaseInfo,
    kind: InstallKind,
    public_key: Option<&str>,
) -> Result<PendingPackage, UpdateError> {
    let Some(asset) = select_asset(release, kind) else {
        let what = if kind == InstallKind::Installed {
            "설치 파일"
        } else {
            "포터블 실행 파일"
        };
        return err(format!("이 릴리스({})에는 {what}이 없습니다.", release.tag));
    };
    if public_key.is_none() {
        return err("이 빌드에는 업데이트 서명을 확인할 키가 없어 자동으로 설치할 수 없습니다.");
    }
    let (Some(sums_asset), Some(signature_asset)) = (
        release.find_asset(SUMS_FILE_NAME),
        release.find_asset(SIGNATURE_FILE_NAME),
    ) else {
        return err(
            "이 릴리스에는 서명된 파일 확인값(SHA256SUMS.txt.sig)이 없어 안전하게 설치할 수 없습니다.",
        );
    };
    Ok(PendingPackage {
        asset: asset.clone(),
        sums_asset: sums_asset.clone(),
        signature_asset: signature_asset.clone(),
    })
}

/// 받은 확인값(`sums`)과 서명(`signature`)을 확인하고, 받을 파일의 SHA-256 을 정한다.
pub fn verify_package(
    pending: &PendingPackage,
    sums: &[u8],
    signature: &[u8],
    public_key: &str,
) -> Result<UpdatePackage, UpdateError> {
    if sums.len() > MAX_SMALL_FILE_BYTES || signature.len() > MAX_SMALL_FILE_BYTES {
        return err("파일 확인값 또는 릴리스 서명이 너무 큽니다.");
    }
    let signature_text = String::from_utf8_lossy(signature);
    if !verify_signature(sums, &signature_text, public_key) {
        return err(
            "릴리스 서명이 올바르지 않아 설치하지 않았습니다. 다운로드 페이지에서 직접 받아 주세요.",
        );
    }

    let name = &pending.asset.name;
    let Some(sha) = find_in_sums(&String::from_utf8_lossy(sums), name) else {
        return err(format!(
            "서명된 파일 확인값에 {name} 이(가) 없어 안전하게 설치할 수 없습니다."
        ));
    };

    // GitHub digest 는 같은 릴리스에서 오므로 서명을 대신하지 못한다. 있으면 같은 값인지만 본다.
    if pending
        .asset
        .sha256
        .as_deref()
        .is_some_and(|d| !d.eq_ignore_ascii_case(&sha))
    {
        return err("릴리스 파일의 확인값이 서명된 값과 달라 설치하지 않았습니다.");
    }
    Ok(UpdatePackage {
        asset: pending.asset.clone(),
        sha256: sha,
    })
}

/// 받으면서 SHA-256 을 계산한다.
#[derive(Clone, Default)]
pub struct Sha256Hasher(Sha256);

impl Sha256Hasher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    /// 소문자 16진수.
    pub fn finish_hex(self) -> String {
        self.0
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// 계산한 값이 기대한 값과 같은지 (대소문자 무시).
    pub fn matches(self, expected_hex: &str) -> bool {
        self.finish_hex().eq_ignore_ascii_case(expected_hex)
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256Hasher::new();
    h.update(data);
    h.finish_hex()
}

/// 다운로드 · 서명 파일 주소는 HTTPS 여야 한다 (개발 빌드는 로컬 테스트 서버를 위해 허용).
pub fn is_allowed_download_url(url: &str) -> bool {
    url.get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
        || cfg!(debug_assertions)
}

pub mod install;
pub mod net;

#[cfg(test)]
mod tests;

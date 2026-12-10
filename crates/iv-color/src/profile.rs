//! 화면에 내보낼 색 공간 (C# `OutputColorProfile`).
//!
//! 앱이 그리는 픽셀 값은 운영체제가 색을 맞추지 않고 모니터에 그대로 전달되므로,
//! 모니터의 색역에 맞는 프로필로 변환해야 sRGB 이미지가 과포화되지 않고 광색역 사진(Display P3 등)이 제 색으로 보인다.

use std::fmt;
use std::sync::{Arc, OnceLock};

use lcms2::{
    CIExyY, CIExyYTRIPLE, ColorSpaceSignature, InfoType, Locale, MLU, Profile, Tag, TagSignature,
    ToneCurve,
};
use sha2::{Digest, Sha256};

/// 출력 색 공간. sRGB 는 ICC 가 없다 (변환하지 않는 기본값).
#[derive(Clone)]
pub struct OutputColorProfile {
    name: String,
    icc: Option<Arc<[u8]>>,
    key: String,
}

impl PartialEq for OutputColorProfile {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for OutputColorProfile {}

impl fmt::Debug for OutputColorProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OutputColorProfile")
            .field("name", &self.name)
            .field("key", &self.key)
            .finish()
    }
}

impl fmt::Display for OutputColorProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

const D65: CIExyY = CIExyY {
    x: 0.3127,
    y: 0.3290,
    Y: 1.0,
};

fn xy(x: f64, y: f64) -> CIExyY {
    CIExyY { x, y, Y: 1.0 }
}

/// sRGB 전달 곡선 (IEC 61966-2-1, ICC 매개 곡선 유형 4).
fn srgb_curve() -> ToneCurve {
    ToneCurve::new_parametric(4, &[2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045])
        .expect("valid sRGB parametric curve")
}

/// 원색 · 곡선으로 RGB 디스플레이 프로필 ICC 를 만든다.
fn build_rgb_icc(description: &str, primaries: CIExyYTRIPLE, curve: &ToneCurve) -> Vec<u8> {
    let mut profile =
        Profile::new_rgb(&D65, &primaries, &[curve, curve, curve]).expect("valid RGB primaries");
    let mut mlu = MLU::new(1);
    mlu.set_text_ascii(description, Locale::new("en_US"));
    profile.write_tag(TagSignature::ProfileDescriptionTag, Tag::MLU(&mlu));
    profile.icc().expect("serializable ICC profile")
}

impl OutputColorProfile {
    /// sRGB (변환하지 않는다).
    pub fn srgb() -> Self {
        static SRGB: OnceLock<OutputColorProfile> = OnceLock::new();
        SRGB.get_or_init(|| Self {
            name: "sRGB".into(),
            icc: None,
            key: "srgb".into(),
        })
        .clone()
    }

    /// Display P3 (Apple 기기 · 최신 노트북의 광색역, sRGB 곡선).
    pub fn display_p3() -> Self {
        static P3: OnceLock<OutputColorProfile> = OnceLock::new();
        P3.get_or_init(|| {
            let primaries = CIExyYTRIPLE {
                Red: xy(0.680, 0.320),
                Green: xy(0.265, 0.690),
                Blue: xy(0.150, 0.060),
            };
            Self {
                name: "Display P3".into(),
                icc: Some(build_rgb_icc("Display P3", primaries, &srgb_curve()).into()),
                key: "display-p3".into(),
            }
        })
        .clone()
    }

    /// Adobe RGB (1998): 감마 563/256.
    pub fn adobe_rgb() -> Self {
        static ADOBE: OnceLock<OutputColorProfile> = OnceLock::new();
        ADOBE
            .get_or_init(|| {
                let primaries = CIExyYTRIPLE {
                    Red: xy(0.640, 0.330),
                    Green: xy(0.210, 0.710),
                    Blue: xy(0.150, 0.060),
                };
                let curve = ToneCurve::new(563.0 / 256.0);
                Self {
                    name: "Adobe RGB (1998)".into(),
                    icc: Some(build_rgb_icc("Adobe RGB (1998)", primaries, &curve).into()),
                    key: "adobe-rgb".into(),
                }
            })
            .clone()
    }

    /// 모니터 ICC 프로필. RGB 프로필이 아니거나 읽을 수 없으면 None.
    pub fn from_icc(icc: &[u8], fallback_name: &str) -> Option<Self> {
        let profile = Profile::new_icc(icc).ok()?;
        if profile.color_space() != ColorSpaceSignature::RgbData {
            return None;
        }
        let name = describe(&profile)
            .filter(|d| !d.trim().is_empty())
            .map(|d| d.trim().to_owned())
            .unwrap_or_else(|| fallback_name.to_owned());
        let hash = Sha256::digest(icc);
        let hex: String = hash[..8].iter().map(|b| format!("{b:02x}")).collect();
        Some(Self {
            name,
            icc: Some(icc.into()),
            key: format!("icc:{hex}"),
        })
    }

    /// 표시 이름 (예: "sRGB", "Display P3", 모니터 프로필 설명).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// ICC 프로필 데이터. sRGB 는 None.
    pub fn icc(&self) -> Option<&Arc<[u8]>> {
        self.icc.as_ref()
    }

    /// 캐시 키 (프로필이 같으면 같다).
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn is_srgb(&self) -> bool {
        self.icc.is_none()
    }

    /// 변환용 lcms2 프로필.
    pub(crate) fn lcms_profile(&self) -> Profile {
        match &self.icc {
            None => Profile::new_srgb(),
            Some(icc) => Profile::new_icc(icc).unwrap_or_else(|_| Profile::new_srgb()),
        }
    }
}

/// ICC 프로필의 설명 (desc 태그).
pub(crate) fn describe(profile: &Profile) -> Option<String> {
    profile
        .info(InfoType::Description, Locale::new("en_US"))
        .or_else(|| profile.info(InfoType::Description, Locale::none()))
}

/// ICC 데이터의 설명. 읽을 수 없으면 None.
pub fn icc_description(icc: &[u8]) -> Option<String> {
    let profile = Profile::new_icc(icc).ok()?;
    describe(&profile).map(|d| d.trim().to_owned())
}

/// sRGB 와 사실상 같은 프로필인지 (Windows 기본 "sRGB IEC61966-2.1" 등). 이런 모니터 프로필로는 변환할 필요가 없다.
pub fn looks_like_srgb(description: Option<&str>, file_name: Option<&str>) -> bool {
    let has = |s: &str| s.to_ascii_lowercase().contains("srgb");
    description.is_some_and(has)
        || file_name
            .map(|f| f.rsplit(['/', '\\']).next().unwrap_or(f))
            .is_some_and(|f| f.to_ascii_lowercase().starts_with("srgb"))
}

//! 다국어: 언어 폴더의 `<코드>.json` 을 읽어 화면에 쓰는 문구를 고른다.
//!
//! 언어 파일 형식:
//!
//! ```json
//! {
//!   "meta": { "code": "ko", "name": "Korean (한국어)", "author": "작성자", "appVersion": "2.2.0" },
//!   "strings": { "menu": { "file": "파일" }, "osd.slideshow_started": "슬라이드쇼 시작 ({seconds}초 · {mode})" }
//! }
//! ```
//!
//! - `strings` 는 중첩 객체와 점(`.`)으로 이은 키를 함께 쓸 수 있다 (`{"menu": {"file": …}}` = `"menu.file"`).
//! - `{이름}` 자리에는 [`tf!`] 로 넘긴 값이 들어간다.
//! - 언어 파일에 없는 키는 영어 → 키 이름 순서로 대신 보여 준다. 그래서 일부만 번역한 파일도 쓸 수 있다.
//! - 한국어 · 영어는 실행 파일에도 들어 있어 언어 폴더가 없어도 동작한다. 같은 코드의 파일이 폴더에 있으면 그 파일이 우선한다.
//!
//! 화면 문구는 [`t!`] · [`tf!`] 로 가져온다. 언어를 고르기 전([`set_language`] 이전)에는 한국어를 쓴다.

use std::collections::HashMap;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use serde_json::Value;

/// 실행 파일에 넣어 둔 언어 파일. 저장소의 `lang/` 폴더와 같은 내용이다.
const BUILTIN: [&str; 2] = [
    include_str!("../../../lang/ko.json"),
    include_str!("../../../lang/en.json"),
];

/// 찾는 언어가 없을 때 쓰는 언어.
pub const FALLBACK_CODE: &str = "en";

/// 언어 파일의 `meta`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageMeta {
    /// 언어 코드 (`ko`, `en`, `pt-BR` 등). 설정에 저장하는 값.
    pub code: String,
    /// 언어 목록에 보이는 이름.
    pub name: String,
    pub author: String,
    /// 이 번역이 기준으로 삼은 앱 버전.
    pub app_version: String,
}

/// 읽어 들인 언어 하나.
#[derive(Clone, Debug)]
pub struct LanguagePack {
    pub meta: LanguageMeta,
    pub strings: HashMap<String, String>,
    /// 읽은 파일 (실행 파일에 들어 있는 언어면 None).
    pub path: Option<PathBuf>,
}

impl LanguagePack {
    /// 언어 파일 내용을 읽는다. `meta.code` 가 없거나 JSON 이 아니면 Err.
    pub fn parse(text: &str, path: Option<PathBuf>) -> Result<Self, String> {
        let text = text.trim_start_matches('\u{feff}');
        let root: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let meta = root.get("meta").ok_or("meta 가 없습니다")?;
        let field = |name: &str| {
            meta.get(name)
                .and_then(Value::as_str)
                .map(|s| s.trim().to_owned())
                .unwrap_or_default()
        };
        let code = field("code");
        if code.is_empty() {
            return Err("meta.code 가 없습니다".into());
        }
        let name = field("name");
        let meta = LanguageMeta {
            name: if name.is_empty() { code.clone() } else { name },
            code,
            author: field("author"),
            app_version: field("appVersion"),
        };
        let mut strings = HashMap::new();
        if let Some(value) = root.get("strings") {
            flatten("", value, &mut strings);
        }
        Ok(Self {
            meta,
            strings,
            path,
        })
    }

    /// 같은 언어인지 (대소문자 · `_` / `-` 무시).
    pub fn is(&self, code: &str) -> bool {
        normalize(&self.meta.code) == normalize(code)
    }
}

/// 중첩 객체를 점으로 이은 키로 편다. 문자열이 아닌 값은 버린다.
fn flatten(prefix: &str, value: &Value, out: &mut HashMap<String, String>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten(&key, v, out);
            }
        }
        Value::String(s) if !prefix.is_empty() => {
            out.insert(prefix.to_owned(), s.clone());
        }
        _ => {}
    }
}

/// 언어 코드 비교용: 소문자, `_` → `-`.
fn normalize(code: &str) -> String {
    code.trim().replace('_', "-").to_ascii_lowercase()
}

/// 실행 파일에 들어 있는 언어들.
pub fn builtin_packs() -> Vec<LanguagePack> {
    BUILTIN
        .iter()
        .map(|text| LanguagePack::parse(text, None).expect("내장 언어 파일"))
        .collect()
}

fn builtin(code: &str) -> Option<&'static LanguagePack> {
    static PACKS: OnceLock<Vec<LanguagePack>> = OnceLock::new();
    PACKS.get_or_init(builtin_packs).iter().find(|p| p.is(code))
}

/// 폴더 안의 `*.json` 언어 파일을 모두 읽는다. 읽지 못한 파일은 로그만 남기고 건너뛴다.
pub fn load_directory(dir: &Path) -> Vec<LanguagePack> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        })
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|path| {
            let result = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| LanguagePack::parse(&text, Some(path.clone())));
            match result {
                Ok(pack) => Some(pack),
                Err(e) => {
                    log::warn!("언어 파일을 읽지 못했습니다: {}: {e}", path.display());
                    None
                }
            }
        })
        .collect()
}

/// 내장 언어와 폴더들의 언어 파일을 모은다. 같은 코드면 뒤에 읽은 것이 앞의 것을 대신한다.
/// 결과는 이름 순서 (언어 목록에 그대로 쓴다).
pub fn discover(dirs: &[PathBuf]) -> Vec<LanguagePack> {
    let mut packs = builtin_packs();
    for dir in dirs {
        for pack in load_directory(dir) {
            match packs.iter_mut().find(|p| p.is(&pack.meta.code)) {
                Some(existing) => *existing = pack,
                None => packs.push(pack),
            }
        }
    }
    packs.sort_by_key(|p| p.meta.name.to_lowercase());
    packs
}

/// 언어 파일을 찾는 폴더 (뒤의 것이 우선).
/// 실행 파일 옆 `lang` (설치 · 포터블), macOS 앱 묶음의 `Resources/lang`,
/// 사용자 데이터 폴더의 `lang` (설치 폴더에 쓸 수 없을 때 언어 파일을 넣는 곳).
pub fn language_directories() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        dirs.push(exe_dir.join("lang"));
        if cfg!(target_os = "macos") {
            dirs.push(exe_dir.join("..").join("Resources").join("lang"));
        }
    }
    dirs.push(user_language_directory());
    dirs
}

/// 사용자 데이터 폴더의 언어 폴더.
pub fn user_language_directory() -> PathBuf {
    crate::paths::data_directory().join("lang")
}

/// 운영체제의 선호 언어 목록 (`ko-KR`, `en-US` …).
pub fn system_locales() -> Vec<String> {
    sys_locale::get_locales().collect()
}

/// 언어 파일을 모두 읽고 설정값(`""` = 시스템 언어)에 맞는 언어로 정한다. 읽은 언어 목록을 돌려준다.
pub fn init(setting: &str) -> Vec<LanguagePack> {
    let packs = discover(&language_directories());
    let pack = resolve(setting, &packs, system_locales());
    log::info!(
        "언어: {} ({}개 중, 설정 \"{setting}\")",
        pack.meta.code,
        packs.len()
    );
    set_language(pack);
    packs
}

/// 설정값(`""` = 시스템 언어)과 시스템 언어 목록(선호 순)으로 쓸 언어 코드를 고른다.
/// 설정한 언어가 없으면 시스템 언어, 시스템 언어도 없으면 영어.
/// 시스템 언어는 `pt-BR` 처럼 지역까지 같은 언어를 먼저, 없으면 `pt` 처럼 언어만 같은 것을 고른다.
pub fn resolve<'a>(
    setting: &str,
    available: &'a [LanguagePack],
    system: impl IntoIterator<Item = String>,
) -> &'a LanguagePack {
    if !setting.trim().is_empty()
        && let Some(p) = available.iter().find(|p| p.is(setting))
    {
        return p;
    }
    for locale in system {
        let locale = normalize(&locale);
        // `zh-Hans-CN.UTF-8` 같은 값의 인코딩 부분은 버린다.
        let locale = locale.split(['.', '@']).next().unwrap_or_default();
        if let Some(p) = available.iter().find(|p| p.is(locale)) {
            return p;
        }
        let primary = locale.split('-').next().unwrap_or_default();
        if let Some(p) = available.iter().find(|p| p.is(primary)) {
            return p;
        }
    }
    available
        .iter()
        .find(|p| p.is(FALLBACK_CODE))
        .or_else(|| available.first())
        .expect("언어가 하나 이상 있어야 한다")
}

// ----------------------------------------------------------------------
// 지금 쓰는 언어

type Table = HashMap<String, String>;

static CURRENT: RwLock<Option<&'static Table>> = RwLock::new(None);
static CURRENT_CODE: RwLock<String> = RwLock::new(String::new());

/// `pack` 을 지금 언어로 정한다. 빠진 키는 같은 코드의 내장 언어 → 영어 순서로 채운다.
pub fn set_language(pack: &LanguagePack) {
    let mut table = Table::new();
    if let Some(en) = builtin(FALLBACK_CODE) {
        table.extend(en.strings.clone());
    }
    if let Some(same) = builtin(&pack.meta.code) {
        table.extend(same.strings.clone());
    }
    table.extend(pack.strings.clone());
    // 화면 문구를 `&'static str` 로 돌려주려고 표를 놓아주지 않는다.
    // 언어를 바꿀 때만 새로 만들므로 늘어나는 메모리는 무시할 만하다.
    let table: &'static Table = Box::leak(Box::new(table));
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(table);
    *CURRENT_CODE.write().unwrap_or_else(|e| e.into_inner()) = pack.meta.code.clone();
}

/// 지금 언어 코드 (정하기 전이면 `ko`).
pub fn current_code() -> String {
    let code = CURRENT_CODE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if code.is_empty() { "ko".into() } else { code }
}

fn table() -> &'static Table {
    if let Some(t) = *CURRENT.read().unwrap_or_else(|e| e.into_inner()) {
        return t;
    }
    static DEFAULT: OnceLock<Table> = OnceLock::new();
    DEFAULT.get_or_init(|| {
        let mut table = Table::new();
        if let Some(en) = builtin(FALLBACK_CODE) {
            table.extend(en.strings.clone());
        }
        if let Some(ko) = builtin("ko") {
            table.extend(ko.strings.clone());
        }
        table
    })
}

/// 키에 해당하는 지금 언어의 문구. 없으면 키 그대로.
pub fn tr(key: &'static str) -> &'static str {
    table().get(key).map_or(key, String::as_str)
}

/// 문구의 `{이름}` 자리에 값을 넣는다. 없는 이름은 그대로 둔다.
pub fn fill(template: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => {
                let name = &after[..end];
                match args.iter().find(|(n, _)| *n == name) {
                    Some((_, value)) => out.push_str(&value.to_string()),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// 화면 문구: `t!("menu.file")`.
#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::i18n::tr($key)
    };
}

/// 값이 들어가는 화면 문구: `tf!("osd.slideshow_started", seconds = 5, mode = name)`.
#[macro_export]
macro_rules! tf {
    ($key:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::i18n::fill(
            $crate::i18n::tr($key),
            &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),*],
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(code: &str, strings: &str) -> LanguagePack {
        LanguagePack::parse(
            &format!(r#"{{"meta": {{"code": "{code}", "name": "{code}"}}, "strings": {strings}}}"#),
            None,
        )
        .unwrap()
    }

    #[test]
    fn parses_meta_and_flattens_nested_strings() {
        let p = LanguagePack::parse(
            "\u{feff}{\"meta\": {\"code\": \"ko\", \"name\": \"Korean (한국어)\", \"author\": \"작성자\", \"appVersion\": \"0.1.9\"},
              \"strings\": {\"menu\": {\"file\": \"파일\", \"view\": {\"zoom\": \"확대\"}}, \"osd.done\": \"끝\", \"skip\": 3}}",
            None,
        )
        .unwrap();
        assert_eq!(
            p.meta,
            LanguageMeta {
                code: "ko".into(),
                name: "Korean (한국어)".into(),
                author: "작성자".into(),
                app_version: "0.1.9".into(),
            }
        );
        assert_eq!(p.strings["menu.file"], "파일");
        assert_eq!(p.strings["menu.view.zoom"], "확대");
        assert_eq!(p.strings["osd.done"], "끝");
        assert!(!p.strings.contains_key("skip"));
    }

    #[test]
    fn rejects_files_without_a_code() {
        assert!(LanguagePack::parse(r#"{"meta": {"name": "x"}}"#, None).is_err());
        assert!(LanguagePack::parse(r#"{"strings": {}}"#, None).is_err());
        assert!(LanguagePack::parse("not json", None).is_err());
        // 이름이 없으면 코드를 이름으로 쓴다.
        let p = LanguagePack::parse(r#"{"meta": {"code": "fr"}}"#, None).unwrap();
        assert_eq!(p.meta.name, "fr");
    }

    #[test]
    fn builtin_languages_have_the_same_keys() {
        let packs = builtin_packs();
        let ko = packs.iter().find(|p| p.is("ko")).unwrap();
        let en = packs.iter().find(|p| p.is("en")).unwrap();
        let mut missing: Vec<&String> = ko
            .strings
            .keys()
            .filter(|k| !en.strings.contains_key(*k))
            .chain(en.strings.keys().filter(|k| !ko.strings.contains_key(*k)))
            .collect();
        missing.sort();
        assert!(missing.is_empty(), "한쪽에만 있는 키: {missing:?}");
        // 같은 키의 자리 표시({이름})도 같아야 한다.
        let names = |s: &str| {
            let mut v: Vec<String> = s
                .split('{')
                .skip(1)
                .filter_map(|p| p.split_once('}').map(|(n, _)| n.to_owned()))
                .collect();
            v.sort();
            v
        };
        for (k, v) in &ko.strings {
            assert_eq!(names(v), names(&en.strings[k]), "{k}");
        }
        assert_eq!(ko.meta.name, "Korean (한국어)");
        assert_eq!(en.meta.name, "English");
    }

    #[test]
    fn resolves_setting_then_system_language_then_english() {
        let packs = vec![pack("en", "{}"), pack("ko", "{}"), pack("pt-BR", "{}")];
        let sys = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(resolve("ko", &packs, sys(&["en-US"])).meta.code, "ko");
        // 설정한 언어 파일이 없어지면 시스템 언어로.
        assert_eq!(resolve("fr", &packs, sys(&["ko-KR"])).meta.code, "ko");
        assert_eq!(resolve("", &packs, sys(&["ko-KR"])).meta.code, "ko");
        assert_eq!(resolve("", &packs, sys(&["ko_KR.UTF-8"])).meta.code, "ko");
        assert_eq!(resolve("", &packs, sys(&["pt-BR"])).meta.code, "pt-BR");
        // 선호 순서대로: 첫 언어가 없으면 다음 언어.
        assert_eq!(
            resolve("", &packs, sys(&["ja-JP", "ko-KR"])).meta.code,
            "ko"
        );
        // 시스템 언어가 en · ko 등 어디에도 없으면 영어.
        assert_eq!(resolve("", &packs, sys(&["ja-JP"])).meta.code, "en");
        assert_eq!(resolve("", &packs, sys(&[])).meta.code, "en");
    }

    #[test]
    fn folder_files_override_builtin_languages() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("ko.json"),
            r#"{"meta": {"code": "ko", "name": "한국어 (수정판)"}, "strings": {}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("ja.json"),
            r#"{"meta": {"code": "ja", "name": "Japanese (日本語)"}, "strings": {}}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("broken.json"), "{").unwrap();
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
        let packs = discover(&[dir.path().to_path_buf(), dir.path().join("없는 폴더")]);
        let names: Vec<&str> = packs.iter().map(|p| p.meta.name.as_str()).collect();
        assert_eq!(names, ["English", "Japanese (日本語)", "한국어 (수정판)"]);
        assert!(packs.iter().find(|p| p.is("ja")).unwrap().path.is_some());
    }

    #[test]
    fn fills_named_placeholders() {
        let a: &dyn Display = &5;
        let b: &dyn Display = &"랜덤";
        assert_eq!(
            fill(
                "시작 ({seconds}초 · {mode})",
                &[("seconds", a), ("mode", b)]
            ),
            "시작 (5초 · 랜덤)"
        );
        assert_eq!(
            fill("{missing} {seconds", &[("seconds", a)]),
            "{missing} {seconds"
        );
        assert_eq!(fill("no args", &[]), "no args");
    }
}

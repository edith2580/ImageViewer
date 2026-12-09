use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::EncodePublicKey;

use super::*;

fn key(seed: u8) -> SigningKey {
    let mut bytes = [0u8; 32];
    bytes[31] = seed;
    bytes[0] = 0x11;
    SigningKey::from_slice(&bytes).unwrap()
}

fn public_key_b64(key: &SigningKey) -> String {
    BASE64.encode(key.verifying_key().to_public_key_der().unwrap().as_bytes())
}

/// 릴리스 워크플로처럼 DER 서명을 Base64 로 적는다.
fn sign_der(data: &[u8], key: &SigningKey) -> String {
    let sig: Signature = key.sign(data);
    BASE64.encode(sig.to_der().as_bytes())
}

fn asset_json(name: &str, digest: Option<&str>, size: u64) -> String {
    let digest = digest
        .map(|d| format!(", \"digest\": \"sha256:{d}\""))
        .unwrap_or_default();
    format!(
        r#"{{ "name": "{name}", "size": {size}, "browser_download_url": "https://example.test/dl/{name}"{digest} }}"#
    )
}

fn release_json(tag: &str, assets: &[String], prerelease: bool) -> String {
    format!(
        r#"{{ "tag_name": "{tag}", "html_url": "https://github.com/o/r/releases/tag/{tag}", "body": "변경 내용",
             "draft": false, "prerelease": {prerelease}, "assets": [{}] }}"#,
        assets.join(",")
    )
}

#[test]
fn tags_are_parsed_as_versions() {
    for (tag, expected) in [
        ("v1.2.3", Some(Version::new(1, 2, 3))),
        ("1.2.3", Some(Version::new(1, 2, 3))),
        ("V2.0", Some(Version::new(2, 0, 0))),
        ("1.2.3.4", Some(Version::new(1, 2, 3))),
        ("v1.0.6-beta", None),
        ("release", None),
        ("", None),
        ("1", None),
        ("1..2", None),
    ] {
        assert_eq!(parse_version(tag), expected, "{tag}");
    }
    assert!(Version::new(1, 1, 10) > Version::new(1, 1, 9));
    assert_eq!(Version::current().to_string(), env!("CARGO_PKG_VERSION"));
}

#[test]
fn release_json_is_parsed_and_prereleases_are_ignored() {
    let hash = "a".repeat(64);
    let json = release_json(
        "v1.0.6",
        &[
            asset_json("ImageViewer-1.0.6-setup.exe", Some(&hash), 100),
            asset_json("ImageViewer-1.0.6-portable.exe", None, 0),
        ],
        false,
    );
    let release = parse_release(&json).unwrap();
    assert_eq!(release.version, Version::new(1, 0, 6));
    assert_eq!(
        release.page_url,
        "https://github.com/o/r/releases/tag/v1.0.6"
    );
    assert_eq!(release.notes, "변경 내용");
    assert_eq!(release.assets.len(), 2);
    assert_eq!(release.assets[0].sha256.as_deref(), Some(hash.as_str()));
    assert_eq!(release.assets[0].size, 100);
    assert_eq!(release.assets[1].sha256, None);

    assert!(parse_release(&release_json("v1.0.7", &[], true)).is_none());
    assert!(parse_release(&release_json("nightly", &[], false)).is_none());
    assert!(parse_release("{ not json").is_none());
}

#[test]
fn asset_matches_install_kind() {
    let json = release_json(
        "v1.0.6",
        &[
            asset_json("ImageViewer-1.0.6-setup.exe", None, 0),
            asset_json("ImageViewer-1.0.6-portable.exe", None, 0),
            asset_json("SHA256SUMS.txt", None, 0),
        ],
        false,
    );
    let release = parse_release(&json).unwrap();
    assert_eq!(
        select_asset(&release, InstallKind::Installed).unwrap().name,
        "ImageViewer-1.0.6-setup.exe"
    );
    assert_eq!(
        select_asset(&release, InstallKind::Portable).unwrap().name,
        "ImageViewer-1.0.6-portable.exe"
    );
    assert!(select_asset(&release, InstallKind::Unsupported).is_none());
}

#[test]
fn sums_file_lookup_accepts_sha256sum_formats() {
    let a = "a".repeat(64);
    let b = "B".repeat(64);
    let sums = format!("{a}  ImageViewer-1.0.6-setup.exe\r\n{b} *ImageViewer-1.0.6-portable.exe\n");
    assert_eq!(find_in_sums(&sums, "ImageViewer-1.0.6-setup.exe"), Some(a));
    assert_eq!(
        find_in_sums(&sums, "imageviewer-1.0.6-PORTABLE.exe"),
        Some(b.to_ascii_lowercase())
    );
    assert_eq!(find_in_sums(&sums, "other.exe"), None);
    assert_eq!(
        find_in_sums(
            "xyz  ImageViewer-1.0.6-setup.exe",
            "ImageViewer-1.0.6-setup.exe"
        ),
        None
    );
}

#[test]
fn digests_are_parsed() {
    let h = "AB".repeat(32);
    assert_eq!(
        parse_digest(&format!("sha256:{h}")),
        Some(h.to_ascii_lowercase())
    );
    assert_eq!(
        parse_digest(&format!("SHA256:{h}")),
        Some(h.to_ascii_lowercase())
    );
    assert_eq!(parse_digest("sha1:abc"), None);
    assert_eq!(parse_digest("sha256:xyz"), None);
}

/// C# 테스트와 같은 값: 릴리스 워크플로와 같은 방식(openssl dgst -sha256 -sign, DER 를 Base64 로)으로 일회용 키로 만든 서명.
#[test]
fn openssl_signature_used_by_the_release_workflow_is_accepted() {
    const KEY: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEKRg9MOLg/TDtfjm7E0HAFg0HkqYa331AsDlcICDZspMs/Jq/rUQXbPeNr3PevKeCL6XYUeQRNLxOjCfL3tW1tQ==";
    const SIG: &str = "MEUCIQDJPc6G/NcRdhld8F6U7v6ga1Xe5bc2q/exT3UXuy7SSQIgINfthAL/ec87UirPkbGGbPjddMST+AFvudxzzXRmF+I=";
    let sums = format!("{}  ImageViewer-9.9.9-setup.exe\n", "a".repeat(64)).into_bytes();

    assert!(verify_signature(&sums, &format!("{SIG}\n"), KEY));
    let mut tampered = sums.clone();
    tampered.push(b' ');
    assert!(!verify_signature(&tampered, SIG, KEY));
    assert!(!verify_signature(&sums, "not base64!", KEY));
    assert!(!verify_signature(&sums, SIG, "bad key"));
}

#[test]
fn embedded_public_key_is_a_p256_key() {
    let der = BASE64.decode(PUBLIC_KEY).unwrap();
    assert!(VerifyingKey::from_public_key_der(&der).is_ok());
}

/// 공개키 · 저장소가 C# 판 csproj 의 값과 같아야 기존 사용자가 Rust 판으로 자동 업데이트된다.
#[test]
fn embedded_values_match_the_csharp_project() {
    let csproj = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../src/ImageViewer/ImageViewer.csproj");
    let Ok(text) = std::fs::read_to_string(&csproj) else {
        return; // C# 프로젝트가 없는 체크아웃
    };
    assert!(
        text.contains(&format!(
            r#"Include="UpdatePublicKey" Value="{PUBLIC_KEY}""#
        )),
        "UpdatePublicKey 가 다릅니다"
    );
    assert!(
        text.contains(&format!(
            r#"Include="UpdateRepository" Value="{REPOSITORY}""#
        )),
        "UpdateRepository 가 다릅니다"
    );
}

#[test]
fn der_and_fixed_size_signatures_are_both_accepted() {
    let k = key(1);
    let data = b"hello";
    let sig: Signature = k.sign(data);
    let pk = public_key_b64(&k);
    assert!(verify_signature(
        data,
        &BASE64.encode(sig.to_der().as_bytes()),
        &pk
    ));
    assert!(verify_signature(data, &BASE64.encode(sig.to_bytes()), &pk));
    assert!(!verify_signature(
        data,
        &BASE64.encode(sig.to_bytes()),
        &public_key_b64(&key(2))
    ));
}

/// 릴리스 하나를 꾸민다: 파일들의 SHA256SUMS.txt 와 (원하면) 서명.
struct FakeRelease {
    release: ReleaseInfo,
    sums: Vec<u8>,
    signature: Vec<u8>,
}

fn fake_release(
    files: &[(&str, &[u8])],
    signer: &SigningKey,
    with_signature: bool,
    digests: &[(&str, String)],
    extra_assets: &[&str],
) -> FakeRelease {
    let sums: String = files
        .iter()
        .map(|(n, d)| format!("{}  {n}\n", sha256_hex(d)))
        .collect();
    let mut assets: Vec<String> = files
        .iter()
        .map(|(n, d)| {
            asset_json(
                n,
                digests
                    .iter()
                    .find(|(dn, _)| dn == n)
                    .map(|(_, v)| v.as_str()),
                d.len() as u64,
            )
        })
        .collect();
    assets.extend(extra_assets.iter().map(|n| asset_json(n, None, 0)));
    assets.push(asset_json(SUMS_FILE_NAME, None, sums.len() as u64));
    if with_signature {
        assets.push(asset_json(SIGNATURE_FILE_NAME, None, 0));
    }
    FakeRelease {
        release: parse_release(&release_json("v1.0.6", &assets, false)).unwrap(),
        signature: sign_der(sums.as_bytes(), signer).into_bytes(),
        sums: sums.into_bytes(),
    }
}

fn resolve(
    r: &FakeRelease,
    kind: InstallKind,
    trusted: &str,
) -> Result<UpdatePackage, UpdateError> {
    let pending = plan_package(&r.release, kind, Some(trusted))?;
    verify_package(&pending, &r.sums, &r.signature, trusted)
}

#[test]
fn hash_comes_only_from_a_correctly_signed_sums_file() {
    let setup: &[u8] = &[1u8; 1000];
    let portable: &[u8] = &[2u8; 1000];
    let files = [
        ("ImageViewer-1.0.6-setup.exe", setup),
        ("ImageViewer-1.0.6-portable.exe", portable),
    ];
    let release_key = key(7);
    let trusted = public_key_b64(&release_key);

    // 올바르게 서명된 확인값
    let good = fake_release(&files, &release_key, true, &[], &[]);
    assert_eq!(
        resolve(&good, InstallKind::Installed, &trusted)
            .unwrap()
            .sha256,
        sha256_hex(setup)
    );
    assert_eq!(
        resolve(&good, InstallKind::Portable, &trusted)
            .unwrap()
            .sha256,
        sha256_hex(portable)
    );

    // 서명 파일이 없는 릴리스: GitHub digest 가 있어도 설치하지 않는다
    let unsigned = fake_release(
        &files,
        &release_key,
        false,
        &[("ImageViewer-1.0.6-setup.exe", sha256_hex(setup))],
        &[],
    );
    assert!(
        resolve(&unsigned, InstallKind::Installed, &trusted)
            .unwrap_err()
            .0
            .contains("SHA256SUMS.txt.sig")
    );

    // 서명한 뒤 확인값을 바꿔치기한 릴리스
    let mut swapped = fake_release(&files, &release_key, true, &[], &[]);
    swapped.sums = format!("{}  ImageViewer-1.0.6-setup.exe\n", "0".repeat(64)).into_bytes();
    assert!(
        resolve(&swapped, InstallKind::Installed, &trusted)
            .unwrap_err()
            .0
            .contains("서명이 올바르지 않아")
    );

    // 다른 키로 서명한 릴리스 (파일 · 확인값 · 서명을 함께 만든 공격자)
    let forged = fake_release(&files, &key(9), true, &[], &[]);
    assert!(
        resolve(&forged, InstallKind::Installed, &trusted)
            .unwrap_err()
            .0
            .contains("서명이 올바르지 않아")
    );

    // 서명된 확인값에 없는 파일
    let partial = fake_release(
        &files[..1],
        &release_key,
        true,
        &[],
        &["ImageViewer-1.0.6-portable.exe"],
    );
    assert!(
        resolve(&partial, InstallKind::Portable, &trusted)
            .unwrap_err()
            .0
            .contains("없어 안전하게")
    );

    // GitHub digest 가 서명된 값과 다르면 설치하지 않는다
    let mismatch = fake_release(
        &files,
        &release_key,
        true,
        &[("ImageViewer-1.0.6-setup.exe", "9".repeat(64))],
        &[],
    );
    assert!(
        resolve(&mismatch, InstallKind::Installed, &trusted)
            .unwrap_err()
            .0
            .contains("서명된 값과 달라")
    );

    // 포터블 파일이 없는 릴리스
    let setup_only = fake_release(&files[..1], &release_key, true, &[], &[]);
    assert!(
        resolve(&setup_only, InstallKind::Portable, &trusted)
            .unwrap_err()
            .0
            .contains("포터블 실행 파일")
    );

    // 공개키가 없는 빌드
    assert!(
        plan_package(&good.release, InstallKind::Installed, None)
            .unwrap_err()
            .0
            .contains("키가 없어")
    );
}

#[test]
fn incremental_hash_matches_one_shot_hash() {
    let data: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    let mut h = Sha256Hasher::new();
    for chunk in data.chunks(4096) {
        h.update(chunk);
    }
    let expected = sha256_hex(&data);
    assert!(h.clone().matches(&expected.to_ascii_uppercase()));
    assert_eq!(h.finish_hex(), expected);
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn download_urls_must_be_https_in_release_builds() {
    assert!(is_allowed_download_url("https://github.com/x"));
    assert_eq!(
        is_allowed_download_url("http://127.0.0.1:8765/x"),
        cfg!(debug_assertions)
    );
    assert_eq!(
        latest_release_url(REPOSITORY),
        "https://api.github.com/repos/edith2580/ImageViewer/releases/latest"
    );
}

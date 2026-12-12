use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use iv_core::{CancelToken, ImageInfo};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader};

use super::*;
use crate::ImageSource;

const MB: u64 = 1024 * 1024;

/// 항목마다 다른 내용 (번호와 크기로 구분).
fn content(i: usize, len: usize) -> Vec<u8> {
    (0..len).map(|j| ((i * 31 + j * 7) % 251) as u8).collect()
}

fn read(source: &ArchiveSource, image: &ImageInfo) -> Vec<u8> {
    source
        .open_image(image, &CancelToken::none())
        .unwrap()
        .into_bytes()
        .unwrap()
        .to_vec()
}

fn find<'a>(list: &'a [ImageInfo], path: &str) -> &'a ImageInfo {
    list.iter()
        .find(|i| i.entry_path.as_deref() == Some(path))
        .unwrap_or_else(|| panic!("{path} not listed"))
}

fn write_zip(path: &Path, files: &[(&str, Vec<u8>)]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in files {
        if name.ends_with('/') {
            zip.add_directory(name.trim_end_matches('/'), options)
                .unwrap();
        } else {
            zip.start_file(*name, options).unwrap();
            zip.write_all(data).unwrap();
        }
    }
    zip.finish().unwrap();
}

fn write_7z(path: &Path, files: &[(String, Vec<u8>)], solid: bool) {
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    if solid {
        let entries = files
            .iter()
            .map(|(n, _)| ArchiveEntry::new_file(n))
            .collect();
        let readers = files
            .iter()
            .map(|(_, d)| SourceReader::new(Cursor::new(d.clone())))
            .collect();
        writer.push_archive_entries(entries, readers).unwrap();
    } else {
        for (name, data) in files {
            writer
                .push_archive_entry(
                    ArchiveEntry::new_file(name),
                    Some(Cursor::new(data.clone())),
                )
                .unwrap();
        }
    }
    std::fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
}

fn pages(count: usize, len: usize) -> Vec<(String, Vec<u8>)> {
    (0..count)
        .map(|i| (format!("book/p{}.jpg", i + 1), content(i, len + i)))
        .collect()
}

#[test]
fn initial_buffer_does_not_trust_the_declared_size() {
    assert_eq!(initial_capacity(1000, 512 * MB), 1000);
    assert_eq!(
        initial_capacity(500 * MB as i64, 512 * MB),
        MAX_INITIAL_CAPACITY
    );
    assert_eq!(
        initial_capacity(3 * 1024 * MB as i64, 4 * 1024 * MB),
        MAX_INITIAL_CAPACITY
    );
    assert_eq!(initial_capacity(-1, 512 * MB), 0);
    assert_eq!(initial_capacity(5000, 4000), 4000);
}

#[test]
fn zip_entry_limit_stays_below_the_memory_limit() {
    let max = iv_core::settings::LimitSettings::MAX_ZIP_ENTRY_MEGABYTES_LIMIT as u64 * MB;
    assert!(max <= MAX_ENTRY_BYTES_LIMIT);
}

#[test]
fn detects_formats_by_content() {
    assert_eq!(
        detect_kind(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C, 0, 4]),
        Some(ArchiveKind::SevenZip)
    );
    assert_eq!(detect_kind(b"Rar!\x1A\x07\x01\x00"), Some(ArchiveKind::Rar));
    assert_eq!(detect_kind(b"PK\x03\x04rest"), Some(ArchiveKind::Zip));
    assert_eq!(detect_kind(b"\x89PNG\r\n\x1a\n"), None);
}

#[test]
fn zip_lists_sorted_images_and_skips_hidden_entries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.cbz");
    write_zip(
        &path,
        &[
            ("p10.jpg", content(10, 100)),
            ("p2.jpg", content(2, 100)),
            ("sub/", vec![]),
            ("sub/p1.png", content(1, 50)),
            ("__MACOSX/._p2.jpg", content(0, 10)),
            ("._p3.jpg", content(0, 10)),
            ("readme.txt", content(0, 10)),
            ("표지.webp", content(7, 70)),
        ],
    );

    let source = ArchiveSource::new(&path, 512 * MB);
    let list = source.list_images(&CancelToken::none()).unwrap();
    let names: Vec<_> = list.iter().map(|i| i.display_path().to_owned()).collect();
    #[cfg(windows)]
    assert_eq!(names, ["p2.jpg", "p10.jpg", "sub/p1.png", "표지.webp"]);
    #[cfg(not(windows))]
    assert_eq!(names.len(), 4);

    assert_eq!(source.archive_kind(), Some((ArchiveKind::Zip, false)));
    assert_eq!(read(&source, find(&list, "p10.jpg")), content(10, 100));
    assert_eq!(read(&source, find(&list, "표지.webp")), content(7, 70));
    assert_eq!(find(&list, "sub/p1.png").name, "p1.png");
    assert_eq!(find(&list, "sub/p1.png").size, 50);
    assert!(find(&list, "p2.jpg").modified_at.is_some());

    // 한 번 푼 항목은 캐시에서 바로 나온다
    assert_eq!(source.cached_entries(), 2);
    assert_eq!(read(&source, find(&list, "p10.jpg")), content(10, 100));
}

#[test]
fn entries_over_the_size_limit_are_listed_but_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big.zip");
    write_zip(
        &path,
        &[
            ("small.png", content(1, 100)),
            ("big.png", content(2, 5000)),
        ],
    );

    let source = ArchiveSource::new(&path, 4000);
    let list = source.list_images(&CancelToken::none()).unwrap();
    let big = find(&list, "big.png");
    assert!(!big.is_supported);
    assert!(
        big.unsupported_reason
            .as_deref()
            .unwrap()
            .contains("너무 큽니다")
    );
    let err = source.open_image(big, &CancelToken::none()).err().unwrap();
    assert!(err.message().contains("너무 큽니다"));
    assert_eq!(read(&source, find(&list, "small.png")), content(1, 100));
}

#[test]
fn tar_entries_are_read_by_offset() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.cbt");
    {
        let mut builder = tar::Builder::new(std::fs::File::create(&path).unwrap());
        let long_name = format!("{}/p01.jpg", "아주-긴-폴더-이름".repeat(12));
        for (name, data) in [
            ("p02.jpg".to_owned(), content(2, 3000)),
            (long_name, content(1, 700)),
            ("notes.txt".to_owned(), content(0, 5)),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_mtime(1_700_000_000);
            header.set_cksum();
            builder
                .append_data(&mut header, &name, data.as_slice())
                .unwrap();
        }
        builder.finish().unwrap();
    }

    let source = ArchiveSource::new(&path, 512 * MB);
    let list = source.list_images(&CancelToken::none()).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(source.archive_kind(), Some((ArchiveKind::Tar, false)));
    assert_eq!(read(&source, find(&list, "p02.jpg")), content(2, 3000));
    let long = list.iter().find(|i| i.name == "p01.jpg").unwrap();
    assert!(long.entry_path.as_deref().unwrap().len() > 100);
    assert_eq!(read(&source, long), content(1, 700));
}

#[test]
fn solid_7z_is_decoded_once_when_reading_forward() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.cb7");
    let files = pages(30, 20_000);
    write_7z(&path, &files, true);

    let source = ArchiveSource::new(&path, 512 * MB);
    let list = source.list_images(&CancelToken::none()).unwrap();
    assert_eq!(list.len(), 30);
    assert_eq!(source.archive_kind(), Some((ArchiveKind::SevenZip, true)));

    for (name, data) in &files {
        assert_eq!(&read(&source, find(&list, name)), data, "{name}");
    }
    // 앞으로 넘겨 보면 블록을 한 번만 연다
    assert_eq!(source.restarts(), 1);
    assert_eq!(source.cached_entries(), 30);

    // 뒤로 가도 캐시에 있으면 다시 풀지 않는다
    assert_eq!(read(&source, find(&list, "book/p3.jpg")), files[2].1);
    assert_eq!(source.restarts(), 1);
}

#[test]
fn solid_7z_reading_ahead_caches_passed_images() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.7z");
    let files = pages(10, 5000);
    write_7z(&path, &files, true);

    let source = ArchiveSource::new(&path, 512 * MB);
    let list = source.list_images(&CancelToken::none()).unwrap();
    // 마지막 페이지를 먼저 열면 지나간 페이지가 모두 캐시에 담긴다
    assert_eq!(read(&source, find(&list, "book/p10.jpg")), files[9].1);
    assert_eq!(source.cached_entries(), 10);
    assert_eq!(read(&source, find(&list, "book/p1.jpg")), files[0].1);
    assert_eq!(source.restarts(), 1);
}

#[test]
fn solid_7z_restarts_the_block_only_for_evicted_earlier_images() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.7z");
    let files = pages(12, 10_000);
    write_7z(&path, &files, true);

    // 이미지 2장 정도만 담기는 작은 캐시
    let source = ArchiveSource::with_cache_size(&path, 512 * MB, 25_000);
    let list = source.list_images(&CancelToken::none()).unwrap();
    for (name, data) in &files {
        assert_eq!(&read(&source, find(&list, name)), data);
    }
    assert_eq!(source.restarts(), 1);

    // 첫 페이지는 캐시에서 밀려났다: 블록을 처음부터 다시 푼다
    assert_eq!(read(&source, find(&list, "book/p1.jpg")), files[0].1);
    assert_eq!(source.restarts(), 2);
    assert_eq!(read(&source, find(&list, "book/p2.jpg")), files[1].1);
    assert_eq!(source.restarts(), 2);
}

#[test]
fn non_solid_7z_reads_each_block() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.7z");
    let files = pages(5, 3000);
    write_7z(&path, &files, false);

    let source = ArchiveSource::new(&path, 512 * MB);
    let list = source.list_images(&CancelToken::none()).unwrap();
    assert_eq!(source.archive_kind(), Some((ArchiveKind::SevenZip, false)));
    for (name, data) in files.iter().rev() {
        assert_eq!(&read(&source, find(&list, name)), data);
    }
}

#[test]
fn solid_7z_can_be_read_from_many_threads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.7z");
    let files = Arc::new(pages(20, 8000));
    write_7z(&path, &files, true);

    let source = Arc::new(ArchiveSource::with_cache_size(&path, 512 * MB, 40_000));
    let list = Arc::new(source.list_images(&CancelToken::none()).unwrap());
    let handles: Vec<_> = (0..4)
        .map(|t| {
            let (source, list, files) = (source.clone(), list.clone(), files.clone());
            std::thread::spawn(move || {
                for k in 0..files.len() {
                    let i = if t % 2 == 0 { k } else { files.len() - 1 - k };
                    let (name, data) = &files[i];
                    assert_eq!(&read(&source, find(&list, name)), data);
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
}

#[test]
fn existing_7z_test_data_from_the_csharp_suite_is_readable() {
    let path: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "..",
        "..",
        "..",
        "tests",
        "ImageViewer.IntegrationTests",
        "TestData",
        "images.7z",
    ]
    .iter()
    .collect();
    if !path.exists() {
        return;
    }
    let source = ArchiveSource::new(&path, 512 * MB);
    let list = source.list_images(&CancelToken::none()).unwrap();
    assert!(!list.is_empty());
    for image in &list {
        let data = read(&source, image);
        assert_eq!(data.len() as u64, image.size, "{}", image.display_path());
    }
}

fn write_rar(path: &Path, version: rars::ArchiveVersion, solid: bool, files: &[(String, Vec<u8>)]) {
    // RAR 4 는 저장(무압축) 방식으로 만든다: rars 가 LZ 로 압축한 RAR 4 첫 항목은
    // bsdtar(libarchive 3.8.9)도 rar-reader 와 똑같이 "손상"으로 읽어, 쓰는 쪽 문제로 본다.
    // (솔리드는 저장 방식으로 만들 수 없으므로 압축하고, 첫 항목은 읽지 않는다)
    let store = version == rars::ArchiveVersion::Rar29 && !solid;
    let mut builder = rars::Builder::new(version).solid(solid).store(store);
    for (name, data) in files {
        builder
            .add_bytes(name.as_bytes().to_vec(), data.clone(), None, None)
            .unwrap();
    }
    std::fs::write(path, builder.to_bytes().unwrap()).unwrap();
}

fn numbered_files(count: usize, len: usize) -> Vec<(String, Vec<u8>)> {
    (0..count)
        .map(|i| (format!("pages/{i:03}.jpg"), content(i, len)))
        .collect()
}

#[test]
fn rar5_lists_and_reads_entries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.cbr");
    let mut files = numbered_files(5, 3000);
    files.push(("readme.txt".into(), b"hello".to_vec()));
    files.push(("__MACOSX/pages/._000.jpg".into(), vec![1; 10]));
    write_rar(&path, rars::ArchiveVersion::Rar50, false, &files);

    let source = ArchiveSource::new(&path, 512 * MB);
    let list = source.list_images(&CancelToken::none()).unwrap();
    assert_eq!(list.len(), 5);
    assert_eq!(source.archive_kind(), Some((ArchiveKind::Rar, false)));
    for (i, image) in list.iter().enumerate() {
        assert_eq!(image.entry_path.as_deref(), Some(files[i].0.as_str()));
        assert_eq!(read(&source, image), files[i].1);
    }
}

#[test]
fn rar4_non_solid_is_read_in_any_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.rar");
    let files = numbered_files(4, 5000);
    write_rar(&path, rars::ArchiveVersion::Rar29, false, &files);

    let source = ArchiveSource::new(&path, 512 * MB);
    let list = source.list_images(&CancelToken::none()).unwrap();
    assert_eq!(list.len(), 4);
    for i in [3, 0, 2, 1] {
        assert_eq!(read(&source, &list[i]), files[i].1);
    }
}

#[test]
fn rar4_solid_marks_continuing_entries_unsupported() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("solid4.rar");
    let files = numbered_files(3, 4000);
    write_rar(&path, rars::ArchiveVersion::Rar29, true, &files);

    let source = ArchiveSource::new(&path, 512 * MB);
    let list = source.list_images(&CancelToken::none()).unwrap();
    assert_eq!(list.len(), 3);
    assert!(list[0].is_supported);
    assert!(!list[1].is_supported);
    assert!(
        list[1]
            .unsupported_reason
            .as_deref()
            .unwrap()
            .contains("RAR 4 솔리드")
    );
    let err = source
        .open_image(&list[2], &CancelToken::none())
        .err()
        .unwrap();
    assert!(err.message().contains("RAR 4 솔리드"));
}

#[test]
fn solid_rar5_is_decoded_once_when_reading_forward() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("solid5.cbr");
    let files = numbered_files(30, 20_000);
    write_rar(&path, rars::ArchiveVersion::Rar50, true, &files);

    let source = ArchiveSource::new(&path, 512 * MB);
    let list = source.list_images(&CancelToken::none()).unwrap();
    assert_eq!(list.len(), 30);
    for (i, image) in list.iter().enumerate() {
        assert_eq!(read(&source, image), files[i].1, "{i}");
    }
    assert_eq!(source.restarts(), 1);

    // 건너뛰어 읽어도 지나간 이미지는 캐시에 담겨 다시 풀지 않는다.
    let source = ArchiveSource::new(&path, 512 * MB);
    let list = source.list_images(&CancelToken::none()).unwrap();
    assert_eq!(read(&source, &list[20]), files[20].1);
    assert_eq!(read(&source, &list[5]), files[5].1);
    assert_eq!(read(&source, &list[25]), files[25].1);
    assert_eq!(source.restarts(), 1);
}

#[test]
fn solid_rar5_restarts_only_for_evicted_earlier_images() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("solid5.rar");
    let files = numbered_files(10, 100_000);
    write_rar(&path, rars::ArchiveVersion::Rar50, true, &files);

    // 캐시를 항목 2개 크기로 줄여, 앞쪽 이미지가 밀려나게 한다.
    let source = ArchiveSource::with_cache_size(&path, 512 * MB, 250_000);
    let list = source.list_images(&CancelToken::none()).unwrap();
    assert_eq!(read(&source, &list[9]), files[9].1);
    assert_eq!(source.restarts(), 1);
    assert_eq!(read(&source, &list[0]), files[0].1);
    assert_eq!(source.restarts(), 2);
}

#[test]
fn encrypted_rar_entries_are_listed_as_unsupported() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("locked.rar");
    let mut builder =
        rars::Builder::new(rars::ArchiveVersion::Rar50).password(Some(b"pw".to_vec()));
    builder
        .add_bytes(b"secret.png".to_vec(), content(1, 500), None, None)
        .unwrap();
    std::fs::write(&path, builder.to_bytes().unwrap()).unwrap();

    let source = ArchiveSource::new(&path, MB);
    let list = source.list_images(&CancelToken::none()).unwrap();
    assert_eq!(list.len(), 1);
    assert!(!list[0].is_supported);
    let err = source
        .open_image(&list[0], &CancelToken::none())
        .err()
        .unwrap();
    assert_eq!(err.message(), msg_entry_encrypted());
}

#[test]
fn damaged_rar_reports_a_user_message() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.cbr");
    std::fs::write(&path, b"Rar!  not really").unwrap();
    let err = ArchiveSource::new(&path, MB)
        .list_images(&CancelToken::none())
        .err()
        .unwrap();
    assert!(
        err.message().contains("압축 파일을 열 수 없습니다"),
        "{}",
        err.message()
    );
}

#[test]
fn corrupt_and_missing_archives_report_user_messages() {
    let dir = tempfile::tempdir().unwrap();
    let missing = ArchiveSource::new(dir.path().join("none.zip"), MB)
        .list_images(&CancelToken::none())
        .err()
        .unwrap();
    assert_eq!(missing.message(), "압축 파일을 찾을 수 없습니다.");

    let junk = dir.path().join("junk.zip");
    std::fs::write(&junk, b"this is not an archive").unwrap();
    let err = ArchiveSource::new(&junk, MB)
        .list_images(&CancelToken::none())
        .err()
        .unwrap();
    assert!(err.message().starts_with("압축 파일을 열 수 없습니다"));
}

#[test]
fn cancelled_reads_stop() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.zip");
    write_zip(&path, &[("a.png", content(1, 10))]);
    let source = ArchiveSource::new(&path, MB);
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(source.list_images(&cancel).err().unwrap().is_cancelled());
}

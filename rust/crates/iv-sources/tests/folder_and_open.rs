use std::fs;

use iv_core::CancelToken;
use iv_sources::{SourceError, open};

#[test]
fn folder_lists_supported_files_in_natural_order() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "img10.jpg",
        "img2.PNG",
        "img1.webp",
        "notes.txt",
        "vector.svg",
    ] {
        fs::write(dir.path().join(name), name.as_bytes()).unwrap();
    }
    fs::create_dir(dir.path().join("sub.jpg")).unwrap(); // 폴더는 이미지가 아니다

    let opened = open(dir.path(), 1 << 20).unwrap();
    assert!(opened.initial_file_name.is_none());
    let list = opened.source.list_images(&CancelToken::none()).unwrap();
    let names: Vec<_> = list.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["img1.webp", "img2.PNG", "img10.jpg"]);
    assert!(
        list.iter()
            .all(|i| i.is_supported && i.modified_at.is_some())
    );

    let data = opened
        .source
        .open_image(&list[2], &CancelToken::none())
        .unwrap()
        .into_bytes()
        .unwrap();
    assert_eq!(&*data, b"img10.jpg");
}

#[test]
fn image_path_opens_its_folder_and_selects_the_file() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.jpg"), b"a").unwrap();
    fs::write(dir.path().join("b.jpg"), b"b").unwrap();
    let opened = open(&dir.path().join("b.jpg"), 1 << 20).unwrap();
    assert_eq!(opened.initial_file_name.as_deref(), Some("b.jpg"));
    assert_eq!(opened.source.info().path, dir.path());
    assert_eq!(
        opened
            .source
            .list_images(&CancelToken::none())
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn unsupported_and_missing_paths_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let txt = dir.path().join("a.txt");
    fs::write(&txt, b"x").unwrap();
    assert!(
        open(&txt, 1)
            .err()
            .unwrap()
            .message()
            .starts_with("지원하지 않는 파일 형식")
    );
    assert_eq!(
        open(&dir.path().join("none"), 1).err().unwrap().message(),
        "경로를 찾을 수 없습니다."
    );
}

#[test]
fn deleted_file_reports_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.png");
    fs::write(&path, b"x").unwrap();
    let opened = open(dir.path(), 1).unwrap();
    let list = opened.source.list_images(&CancelToken::none()).unwrap();
    fs::remove_file(&path).unwrap();
    let err = opened
        .source
        .open_image(&list[0], &CancelToken::none())
        .err()
        .unwrap();
    assert!(matches!(err, SourceError::User { .. }));
    assert_eq!(err.message(), "파일을 찾을 수 없습니다.");
}

#[test]
fn archive_path_opens_archive_source() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.cbz");
    let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    zip.start_file("p1.jpg", zip::write::SimpleFileOptions::default())
        .unwrap();
    std::io::Write::write_all(&mut zip, b"jpeg").unwrap();
    zip.finish().unwrap();

    let opened = open(&path, 1 << 20).unwrap();
    assert_eq!(opened.source.info().label(), "압축 파일");
    let list = opened.source.list_images(&CancelToken::none()).unwrap();
    assert_eq!(list[0].key(), format!("zip|{}|p1.jpg", path.display()));
}

//! 이전 · 다음 폴더 / 압축 파일 찾기 ([ / ] 단축키, C# `FindAdjacentSourcePath`).

use std::path::{Path, PathBuf};

use iv_core::{ImageSourceInfo, ImageSourceType, format, natural_sort};

/// 같은 상위 폴더에서 이름순(자연 정렬)으로 앞 · 뒤의 폴더(폴더 소스) 또는 압축 파일(압축 파일 소스)을 찾는다.
pub fn find_adjacent_source_path(info: &ImageSourceInfo, direction: i32) -> Option<PathBuf> {
    let current = trim_separator(&info.path);
    let parent = current.parent().filter(|p| !p.as_os_str().is_empty())?;
    if !parent.is_dir() {
        return None;
    }

    let mut candidates: Vec<PathBuf> = std::fs::read_dir(parent)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| match info.source_type {
            ImageSourceType::File => p.is_dir(),
            ImageSourceType::Archive => p.is_file() && format::is_archive_file(p),
        })
        .collect();
    candidates.sort_by(|a, b| natural_sort::compare(&file_name(a), &file_name(b)));

    let index = candidates.iter().position(|p| same_path(p, &current))?;
    let target = index as i64 + direction as i64;
    (0..candidates.len() as i64)
        .contains(&target)
        .then(|| candidates[target as usize].clone())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn trim_separator(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let trimmed = text.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() || trimmed.ends_with(':') {
        path.to_path_buf()
    } else {
        PathBuf::from(trimmed)
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_adjacent_folders_in_natural_order() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["vol 1", "vol 2", "vol 10"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }
        std::fs::write(dir.path().join("note.txt"), b"x").unwrap();

        let info = ImageSourceInfo::new(dir.path().join("vol 2"), ImageSourceType::File);
        assert_eq!(
            find_adjacent_source_path(&info, 1),
            Some(dir.path().join("vol 10"))
        );
        assert_eq!(
            find_adjacent_source_path(&info, -1),
            Some(dir.path().join("vol 1"))
        );
        let last = ImageSourceInfo::new(dir.path().join("vol 10"), ImageSourceType::File);
        assert_eq!(find_adjacent_source_path(&last, 1), None);
    }

    #[test]
    fn finds_adjacent_archives_only() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.zip", "b.txt", "c.cbz", "d.7z"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        let info = ImageSourceInfo::new(dir.path().join("c.cbz"), ImageSourceType::Archive);
        assert_eq!(
            find_adjacent_source_path(&info, -1),
            Some(dir.path().join("a.zip"))
        );
        assert_eq!(
            find_adjacent_source_path(&info, 1),
            Some(dir.path().join("d.7z"))
        );
    }
}

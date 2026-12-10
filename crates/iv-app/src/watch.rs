//! 폴더 감시 (C# `FolderImageSource.StartWatching`): 이미지 파일의 추가 · 삭제 · 이름 변경 · 수정을 알린다.
//! 하위 폴더는 보지 않는다. 이벤트가 넘치는 등 감시 오류도 "바뀜"으로 알려 목록을 다시 읽게 한다.

use std::path::Path;

use notify::event::{EventKind, ModifyKind};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

/// 감시 중인 동안 들고 있는 값. 버리면 감시를 멈춘다.
pub struct FolderWatcher {
    _inner: RecommendedWatcher,
}

pub fn watch_folder(
    folder: &Path,
    on_change: impl Fn() + Send + 'static,
) -> notify::Result<FolderWatcher> {
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
        let changed = match result {
            Ok(event) => is_image_change(&event),
            Err(_) => true,
        };
        if changed {
            on_change();
        }
    })?;
    watcher.watch(folder, RecursiveMode::NonRecursive)?;
    Ok(FolderWatcher { _inner: watcher })
}

/// 지원하는 이미지 파일의 생성 · 삭제 · 이름 변경 · 내용 변경인지 (열기 · 속성 변경만은 무시한다).
pub fn is_image_change(event: &Event) -> bool {
    if event.need_rescan() {
        return true;
    }
    let relevant = match event.kind {
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Any => true,
        EventKind::Modify(ModifyKind::Metadata(_)) => false,
        EventKind::Modify(_) => true,
        EventKind::Access(_) | EventKind::Other => false,
    };
    relevant
        && event
            .paths
            .iter()
            .any(|p| iv_core::format::is_supported_path(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind, MetadataKind, RemoveKind};
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Duration;

    fn event(kind: EventKind, path: &str) -> Event {
        Event::new(kind).add_path(PathBuf::from(path))
    }

    #[test]
    fn only_image_file_changes_count() {
        assert!(is_image_change(&event(
            EventKind::Create(CreateKind::File),
            "a.jpg"
        )));
        assert!(is_image_change(&event(
            EventKind::Remove(RemoveKind::File),
            "b.PNG"
        )));
        assert!(is_image_change(&event(
            EventKind::Modify(ModifyKind::Any),
            "c.webp"
        )));
        assert!(!is_image_change(&event(
            EventKind::Create(CreateKind::File),
            "notes.txt"
        )));
        assert!(!is_image_change(&event(
            EventKind::Access(AccessKind::Any),
            "a.jpg"
        )));
        assert!(!is_image_change(&event(
            EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any)),
            "a.jpg"
        )));
        // 이름 변경: 둘 중 하나라도 이미지면
        let rename = Event::new(EventKind::Modify(ModifyKind::Name(
            notify::event::RenameMode::Both,
        )))
        .add_path(PathBuf::from("a.tmp"))
        .add_path(PathBuf::from("a.jpg"));
        assert!(is_image_change(&rename));
    }

    #[test]
    fn new_image_in_watched_folder_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let _watcher = watch_folder(dir.path(), move || {
            let _ = tx.send(());
        })
        .unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();
        std::fs::write(dir.path().join("new.jpg"), b"x").unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
    }
}

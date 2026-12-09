# ImageViewer — Rust 판 (진행 중)

C# (.NET 10 · Avalonia) ImageViewer 를 Rust 로 옮기는 작업 공간이다. `rust` 브랜치에서만 진행하고, 기존 C# 코드(`src/`, `tests/`)는 건드리지 않는다.

## 구성

| 크레이트 | 내용 | C# 대응 |
|---|---|---|
| `iv-core` | 모델 · 설정(`settings.json` 호환, 3방향 병합 저장) · 자연 정렬 · 탐색 · 코믹 펼침 · 슬라이드쇼 순서 · 배율 계산 · 회전/반전 · LRU 캐시 · 확장자/헤더 검사 | `Models/*`, `Helpers/*`, `SettingsService`, `ImageNavigationService`, `ComicSpreadHelper`, `SlideShowService`, `ImageResizeService`, `LruCache` |
| `iv-sources` | 폴더 · ZIP/CBZ(CP949 파일명) · TAR/CBT · 7z/CB7(솔리드 블록 한 번 읽기) 이미지 소스와 항목 캐시 | `Services/ImageSources/*` |
| `iv-update` | 릴리스 JSON · 버전 · `SHA256SUMS.txt` · ECDSA P-256 서명 검증 (C# 판과 같은 키 · 형식) | `Services/Updates/UpdateService` |

## 빌드 · 테스트

```
cd rust
cargo build
cargo test
```

## 단계

1. **헤드리스 기반** — 위 세 크레이트 (완료)
2. 디코딩 · 썸네일 · 애니메이션 · 메타데이터 · ICC 색 관리 · RAR(libarchive)
3. UI (egui / eframe)
4. OS 연동: 명령줄, 탐색기 메뉴 · 기본 앱, 폴더 감시, 로그
5. 업데이트 다운로드 · 설치, 패키징(NSIS · dmg · AppImage), release.yml
6. C# 판과 동등성 · 속도 검증, 전환

## C# 판과의 호환

- 설정: 같은 경로(`%LOCALAPPDATA%\ImageViewer\settings.json` 등) · 같은 JSON 형식. 알 수 없는 속성은 저장할 때 보존한다.
  프로세스 간 잠금은 C# 판의 이름 있는 뮤텍스 대신 `settings.json.lock` 파일 잠금을 쓴다 (두 판을 동시에 띄우면 서로의 잠금을 보지 못하지만, 3방향 병합이라 바뀐 값만 덮어쓴다).
- 자동 업데이트: 공개키 · 저장소 · 파일 이름이 같다 (`iv-update` 테스트가 csproj 값과 비교한다).
  같은 자산 이름으로 릴리스하면 기존 C# 판 사용자가 Rust 판으로 자동 업데이트된다.
- ZIP 파일명: 이름이 올바른 UTF-8 이면 그대로, 아니면 OEM 코드 페이지(CP949 등)로 읽는다 (C# 판은 UTF-8 표시가 없으면 항상 OEM).
- RAR: UnRAR 라이선스가 GPLv3 와 맞지 않아 2단계에서 libarchive 로 추가한다. 지금은 안내 메시지를 낸다.

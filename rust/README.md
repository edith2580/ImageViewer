# ImageViewer — Rust 판 (진행 중)

C# (.NET 10 · Avalonia) ImageViewer 를 Rust 로 옮기는 작업 공간이다. `rust` 브랜치에서만 진행하고, 기존 C# 코드(`src/`, `tests/`)는 건드리지 않는다.

## 구성

| 크레이트 | 내용 | C# 대응 |
|---|---|---|
| `iv-core` | 모델 · 설정(`settings.json` 호환, 3방향 병합 저장) · 자연 정렬 · 탐색 · 코믹 펼침 · 슬라이드쇼 순서 · 배율 계산 · 회전/반전 · LRU 캐시 · 확장자/헤더 검사 | `Models/*`, `Helpers/*`, `SettingsService`, `ImageNavigationService`, `ComicSpreadHelper`, `SlideShowService`, `ImageResizeService`, `LruCache` |
| `iv-sources` | 폴더 · ZIP/CBZ(CP949 파일명) · TAR/CBT · 7z/CB7(솔리드 블록 한 번 읽기) · RAR/CBR(RAR4 · RAR5, 분할 · SFX) 이미지 소스와 항목 캐시 | `Services/ImageSources/*` |
| `iv-color` | lcms2 색 변환(RGB · CMYK, 프로필 캐시 · 병렬), 출력 프로필(sRGB · Display P3 · Adobe RGB · 모니터 ICC), 색 관리 상태 문구, Windows 모니터 프로필 · HDR/고급 색 감지 | `Services/Color/*` |
| `iv-decode` | 형식 판별 · 디코딩(픽셀 한도, JPEG 축소 디코딩, EXIF 방향, CMYK, 다중 페이지 TIFF) · GIF/WebP 애니메이션 · EXIF/메타 정보(텍스트 · IPTC · XMP) · 필터 · 화면용 렌더링 · 디코딩/렌더 캐시와 대기열 · 썸네일 | `ImageLoaderService`, `ImageRenderService`, `ImageFilterService`, `ThumbnailService`, `AnimationSource`, `ExifReader`, `MetadataReader`, `PriorityGate`, `SharedWork` |
| `iv-update` | 릴리스 JSON · 버전 · `SHA256SUMS.txt` · ECDSA P-256 서명 검증 (C# 판과 같은 키 · 형식) | `Services/Updates/UpdateService` |

## 빌드 · 테스트

```
cd rust
cargo build
cargo test
```

## 단계

1. **헤드리스 기반** — 위 세 크레이트 (완료)
2. **디코딩** — 디코딩 · 썸네일 · 애니메이션 · 메타데이터 · ICC 색 관리 · RAR (완료)
3. UI (egui / eframe). v1.1.10 의 Wayland 대화상자 단축키 처리(KeyDown 에서 예약, KeyUp 에서 실행)를 함께 옮긴다.
4. OS 연동: 명령줄, 탐색기 메뉴 · 기본 앱, 폴더 감시, 로그
5. 업데이트 다운로드 · 설치, 패키징(NSIS · dmg · AppImage), release.yml
6. C# 판과 동등성 · 속도 검증, 전환

## C# 판과의 호환

- 설정: 같은 경로(`%LOCALAPPDATA%\ImageViewer\settings.json` 등) · 같은 JSON 형식. 알 수 없는 속성은 저장할 때 보존한다.
  프로세스 간 잠금은 C# 판의 이름 있는 뮤텍스 대신 `settings.json.lock` 파일 잠금을 쓴다 (두 판을 동시에 띄우면 서로의 잠금을 보지 못하지만, 3방향 병합이라 바뀐 값만 덮어쓴다).
- 자동 업데이트: 공개키 · 저장소 · 파일 이름이 같다 (`iv-update` 테스트가 csproj 값과 비교한다).
  같은 자산 이름으로 릴리스하면 기존 C# 판 사용자가 Rust 판으로 자동 업데이트된다.
- ZIP 파일명: 이름이 올바른 UTF-8 이면 그대로, 아니면 OEM 코드 페이지(CP949 등)로 읽는다 (C# 판은 UTF-8 표시가 없으면 항상 OEM).
- RAR: UnRAR 라이선스가 GPLv3 와 맞지 않아 libarchive 의 RAR 읽기를 옮긴 `rar-reader`(BSD-2, 순수 Rust)를 쓴다.
  RAR4 · RAR5, 분할 압축, SFX 를 읽는다. 읽지 못하는 항목은 목록에 남기고 이유를 보여 준다:
  암호화, RAR4 솔리드 압축의 두 번째 이후 항목(libarchive 와 같은 한계), RAR7 압축 방식.
  RAR5 솔리드는 앞에서부터 한 번 풀며 필요한 항목을 캐시에 담는다 (뒤로 돌아가 캐시에 없으면 처음부터 다시).

## 형식 지원 (iv-decode)

C# 판의 Magick.NET 대신 순수 Rust 디코더를 쓴다 (네이티브 빌드 도구가 필요 없다).

| 형식 | 디코더 | 비고 |
|---|---|---|
| JPEG | zune-jpeg(원본), mozjpeg(축소 · CMYK/YCCK) | 화면 크기만큼 1/8 단위 축소 디코딩, Adobe 반전 CMYK |
| PNG · GIF · WebP · BMP · ICO · CUR · TIFF · TGA · PNM · DDS · QOI | `image` | GIF/WebP 애니메이션, 다중 페이지 TIFF(`tiff`) |
| HDR · EXR | `image` | 선형 → sRGB 8bit |
| JPEG XL | `jxl-oxide` | |
| JPEG 2000 | `hayro-jpeg2000` | |
| HEIC/HEIF | `heic-decoder` | 컨테이너 회전 적용 |
| AVIF | `avif-decode` + rav1d (`vendor/avif-decode`) | 기본은 asm 없이(빌드에 nasm 불필요, 느림). `--features iv-decode/avif-asm` 로 asm 사용 |
| PSD | `psd` | 합성 이미지 |
| PCX | `image-extras` | |
| 카메라 RAW | `rawler` | 썸네일은 내장 미리보기 |

`vendor/avif-decode` 는 crates.io 의 avif-decode 3.0 에서 rav1d 의 asm 기본 기능만 끈 사본이다 (`README.vendor.md`).

## 2단계에서 남은 차이 · 할 일

- 프로필 없는 CMYK 는 단순 공식으로 바꾼다 (C# 판은 US Web Coated SWOP 프로필). CMYK ICC 가 있으면 lcms2 로 정확히 바꾼다.
- AVIF: 포함된 ICC 프로필 · EXIF 와 irot/imir 회전을 아직 반영하지 않는다.
- PSD 의 ICC · 메타 정보, RAW 의 색 프로필은 읽지 않는다.
- 모니터 프로필은 Windows 만 읽는다 (macOS · Linux 는 3단계에서 창과 함께).
- RAR4 압축 항목은 실제 WinRAR 로 만든 CBR 로 확인이 더 필요하다 (테스트는 저장 방식 RAR4 와 RAR5 를 만든다).
- C# 은 async, Rust 판은 스레드 + `CancelToken`. 대기열 · 공유 디코딩 동작은 같다. 비동기 연결은 3단계 UI 에서 정한다.

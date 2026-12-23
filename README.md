# ImageViewer

크로스 플랫폼 이미지 뷰어. 일반 폴더와 압축 파일(ZIP · 7z · RAR · TAR) 내부의 이미지를 압축 해제 없이 빠르게 탐색한다.

- 플랫폼: Windows 10 / 11 (x64), macOS (Apple Silicon · Intel), Linux (x64 · ARM64)
- 기술 스택: Rust / egui · eframe (wgpu) / `image` 와 순수 Rust 디코더 / lcms2 (색 관리)
- v2.0 은 v1.x(C# · .NET · Avalonia)를 Rust 로 다시 만든 버전이다. 설정 파일 · 설치 폴더 · 탐색기 메뉴 · 자동 업데이트를 그대로 이어받아,
  v1.x 를 쓰던 사용자는 자동 업데이트로 v2.0 이 된다. 개발 구성 · 내부 구조 · v1.x 와 남은 차이는 [DEVELOPMENT.md](DEVELOPMENT.md) 에 정리한다.

## 주요 기능

- 폴더 · 압축 파일 · 이미지 파일 열기 (명령행, 메뉴, 드래그 앤 드롭, 탐색기 우클릭 메뉴)
  - 압축 파일: ZIP · 7z · RAR(RAR5 포함) · TAR 와 만화책 형식 CBZ · CB7 · CBR · CBT. 형식은 확장자가 아니라 내용으로 판별
  - 푼 이미지를 캐시해(솔리드 압축 256 MB, 그 밖 128 MB) 썸네일 · 미리 읽기 · 원본 다시 읽기가 같은 이미지를 다시 풀지 않는다.
    솔리드 7z 는 블록을 한 번만 앞으로 읽고, 솔리드 RAR5 는 앞에서부터 한 번 풀며 필요한 항목을 캐시에 담는다
  - RAR 은 RAR4 · RAR5, 분할 압축, SFX 를 읽는다. 읽지 못하는 항목(암호화, RAR4 솔리드의 두 번째 이후 항목, RAR7 압축 방식)은
    목록에 남기고 이유를 보여 준다. 암호 걸린 압축 파일 · tar.gz 는 미지원
  - ZIP 파일명: 올바른 UTF-8 이면 그대로, 아니면 OEM 코드 페이지(CP949 등)로 읽는다
- 파일명 자연 정렬(image2 < image10), 처음/끝 순환 탐색
- 표시 모드: 원본 크기 / 너비 맞춤 / 높이 맞춤 / 화면 맞춤(비율을 유지한 채 이미지 전체를 창에 맞춤, 기본값), 확대·축소
  (맞춤 모드는 작은 이미지도 표시 영역에 맞춰 확대)
- 필터: 없음(기본값) / 부드럽게 / 부드럽게 + 선명하게 (화면 표시용 이미지에만 적용). 강도는 설정 > 필터에서 조절하며 화면 픽셀 기준이라 작은 이미지를 확대해 봐도 흐림이 같이 커지지 않는다 (부드럽게 기본 0.5)
- 슬라이드쇼: 1~90초, 순차 / 랜덤(직전 이미지 연속 방지), 반복 옵션
- 슬라이드쇼 전환 효과: 없음 · 크로스페이드 · 밀어내기 · 와이프 · 줌 페이드 · 가운데서 열기 · 블라인드 · 바둑판 · 부드러운 와이프 · 원형 아이리스 · 랜덤(직전 효과 연속 방지), 전환 시간 0.2~2초 (슬라이드쇼 메뉴 → 전환 효과, 또는 설정 창)
- 다국어: 한국어 · 영어 내장, 언어 폴더에 JSON 언어 파일을 넣으면 언어 목록에 추가 (기본값은 시스템 언어, 없으면 영어 · 설정 메뉴 → 언어)
- 이미지 위에 떠 있는 반투명 하단 바(버블): 축소·배율 초기화·확대 | 이전 · 위치 · 다음 | 슬라이드쇼 · 고정 핀, 썸네일 목록
  - 설정 > 썸네일에서 썸네일 목록 아래 가로 스크롤바를 켤 수 있다 (기본 꺼짐, 켜도 썸네일이 한 줄에 다 들어가면 숨김)
  - 상단 바 · 하단 바 각각 핀(Pin)으로 고정하면 ` 키 · 전체 화면 · 마우스 위치와 관계없이 항상 표시,
    해제하면 마우스를 위쪽 / 아래쪽 가장자리에 올렸을 때만 표시 (그 바가 차지하는 높이만큼, 최소 24px.
    바 영역에서 창 밖으로 나가도 바는 그대로 둔다)
- ` 키로 상단 · 하단 바 고정(Pin) 일괄 전환 (하나라도 고정이면 모두 해제, 모두 해제면 모두 고정)
- 이미지 목록 대화 상자: 상단 썸네일 줄 + 파일명·날짜·크기 정렬 목록
- 회전(90° 단위) · 좌우 / 상하 반전: 화면 표시에만 적용, 다른 이미지로 이동하면 초기화
- 파일 삭제(Del 또는 우클릭 메뉴): 확인 대화 상자를 거쳐 현재 이미지 파일을 휴지통으로 옮기고 같은 위치의 이미지를 표시
  (Windows 휴지통 · macOS ~/.Trash · Linux gio trash / ~/.local/share/Trash, 압축 파일 안의 이미지는 삭제하지 않음)
  확인 대화 상자는 ← / → 로 예 / 아니오를 고르고 Enter(또는 Space)로 결정, Esc 는 아니오
- GIF / WebP 애니메이션 재생 (보기 메뉴에서 끄면 첫 프레임만 표시)
  - 왼쪽 아래에 반투명 정보 표시: 프레임 n / m · 재생 상태, 재생 위치 / 전체 길이 · 현재 프레임 지연, 크기 · 형식
    (다중 페이지 TIFF 는 페이지 n / m, 크기 · 형식)
- 다중 페이지 TIFF: PageUp / PageDown 으로 페이지 이동, 하단 바에 "n/m쪽" 표시
- 이미지 정보(EXIF) 패널: Tab 으로 여닫음 (파일 · 해상도 · 형식 · 카메라 · 렌즈 · 촬영 일시 · 노출 · 조리개 · ISO · 초점 거리 · GPS 등)
  - 메타 정보가 있으면 함께 표시: PNG 텍스트 청크(AI 생성 정보 `parameters` 등), JPEG · GIF 주석, EXIF 설명 · 사용자 주석 · Windows 속성(제목 · 태그 등), IPTC, XMP
    (EXIF 와 같은 값은 생략, 긴 값은 600자 · 12줄까지만 표시)
  - 메타 정보 항목을 클릭하면 잘리지 않은 전체 값을 클립보드에 복사, "메타 정보" 제목을 클릭하면 구역 전체를 복사
- 폴더 감시: 이미지 추가 · 삭제 · 이름 변경 · 수정을 자동으로 목록에 반영 (설정에서 끌 수 있음, 압축 파일은 제외)
- 기본 제목 표시줄 없는 창: 직접 그린 타이틀바(파일명 · 앱 이름 · 창 버튼)와 아이콘 메뉴바를 이미지 위에 겹쳐 표시
  - 메뉴는 Alt + 메뉴 이름 옆 괄호 안 글자(예: `파일(F)` 은 Alt + F)로 열고, 열린 메뉴에서 항목 이름 옆 괄호 안 글자(예: `종료(X)`)를 누르면 그 항목을 실행한다.
    항목 오른쪽에는 해당 단축키를 표시한다
- 창 / 테두리 없는 전체 화면 전환(Alt+Enter), 이미지 영역 드래그로 창 이동, 창 위치·설정 저장
- 설정 > 정보: 프로그램 버전, 업데이트 확인 · 설치, 라이선스, 글꼴, 화면 색 상태, 설정 파일 위치

## 단축키

프로그램의 **설정 > 단축키 안내** 창과 같은 내용이다 (Windows · Linux 기준, macOS 는 표 아래 참고).
단축키 안내 창은 `crates/iv-app/src/keyboard.rs` 의 `shortcut_groups` 에서 만든다. 단축키를 바꾸면 이 표도 함께 고친다.

**창 · 일반**

| 키                      | 기능                                                                    |
| ----------------------- | ----------------------------------------------------------------------- |
| Alt + Enter             | 전체 화면 전환                                                          |
| Esc                     | 프로그램 종료 (대화 상자에서는 닫기)                                    |
| 백틱 (Esc 아래 키, `)  | 상단 · 하단 바 고정(Pin) 일괄 전환 (하나라도 고정이면 모두 해제, 모두 해제면 모두 고정) |
| Alt + F / V / T / S / O | 상단 메뉴 열기 (파일 · 보기 · 필터 · 슬라이드쇼 · 설정)                 |
| 메뉴에서 괄호 안 글자   | 그 메뉴 항목 실행 (예: 파일 메뉴의 "종료(X)" 는 X)                      |
| Ctrl + O                | 파일 / 압축 파일 열기                                                   |
| Ctrl + Shift + O        | 폴더 열기                                                               |
| Tab                     | 이미지 정보(EXIF) 패널                                                  |
| Enter                   | 이미지 목록                                                             |
| Del                     | 현재 이미지 파일 삭제 (확인 후 휴지통으로, 압축 파일 안의 이미지 제외)  |

**탐색 · 슬라이드쇼**

| 키                    | 기능                                                     |
| --------------------- | -------------------------------------------------------- |
| ← / ↑ / Backspace     | 이전 이미지                                              |
| → / ↓                 | 다음 이미지                                              |
| Home / End            | 처음 / 마지막 이미지                                     |
| [ / ]                 | 이전 / 다음 폴더 또는 압축 파일                          |
| PgUp / PgDn           | 이전 / 다음 페이지 (다중 페이지 TIFF, 그 밖에는 이미지)  |
| Space                 | 슬라이드쇼 재생 / 일시정지                               |

**보기 · 배율 · 필터**

| 키       | 기능                         |
| -------- | ---------------------------- |
| 0        | 원본 크기                    |
| 7        | 너비 맞춤                    |
| 8        | 높이 맞춤                    |
| 9        | 화면 맞춤                    |
| + / =    | 확대                         |
| -        | 축소                         |
| Ctrl + 0 | 배율 초기화                  |
| R / L    | 시계 / 반시계 방향 90° 회전  |
| H / V    | 좌우 / 상하 반전             |
| U        | 필터 없음                    |
| I        | 부드럽게                     |
| S        | 부드럽게 + 선명하게          |

**코믹 뷰어 (2페이지 보기)**

| 키 | 기능                                                |
| -- | --------------------------------------------------- |
| C  | 코믹 뷰어 (2페이지 보기) 전환                       |
| D  | 페이지 방향 전환 (좌→우 [1p,2p] / 우→좌 [2p,1p])    |
| B  | 현재 2페이지 사이에 빈 페이지 삽입 / 제거           |

**마우스**

| 조작               | 기능                                      |
| ------------------ | ----------------------------------------- |
| 휠 위 / 아래       | 이전 / 다음 이미지 (설정 변경 가능)       |
| Ctrl + 휠          | 확대 / 축소 (휠 설정과 반대 동작)         |
| Shift + 휠         | 이미지 상하 이동                          |
| 드래그             | 창 이동 (전체 화면에서는 이미지 이동)     |
| 가운데 버튼 드래그 | 이미지 이동                               |
| 더블클릭           | 최대화 / 복원                             |
| 뒤로 / 앞으로 버튼 | 이전 / 다음 이미지                        |

**macOS** 에서 다른 키:
- ⌃ + ⌘ + F / ⌥ + Enter: 전체 화면 전환
- ⌘ + W / ⌘ + Q / Esc: 종료
- ⌘ + M: 창 최소화
- ⌘ + ,: 설정 열기
- ⌥ + F / V / T / S / O: 상단 메뉴 열기
- ⌘ + O / ⌘ + ⇧ + O: 파일 / 폴더 열기
- ⌘ + ⌫ / Delete: 파일 삭제
- ⌘ + + · ⌘ + - · ⌘ + 0: 확대 · 축소 · 배율 초기화
- ⌘ + 휠 / ⇧ + 휠: 확대·축소 / 상하 이동
- ⌫ 는 이전 이미지다. 메뉴 괄호 글자(액세스 키)는 macOS 관례에 따라 쓰지 않는다.

## 형식 지원

외부 네이티브 라이브러리 없이 순수 Rust 디코더를 쓴다 (형식은 확장자가 아니라 파일 내용으로 판별).

| 형식 | 디코더 | 비고 |
|---|---|---|
| JPEG | zune-jpeg(원본), mozjpeg(축소 · CMYK/YCCK) | 화면 크기만큼 1/8 단위 축소 디코딩, Adobe 반전 CMYK |
| PNG · GIF · WebP · BMP · ICO · CUR · TIFF · TGA · PNM · DDS · QOI | `image` | GIF/WebP 애니메이션, 다중 페이지 TIFF |
| HDR · EXR | `image` | 선형 → sRGB 8bit |
| JPEG XL | `jxl-oxide` | |
| JPEG 2000 | `hayro-jpeg2000` | |
| HEIC/HEIF | `heic-decoder` | 컨테이너 회전 적용 |
| AVIF | `avif-decode` + rav1d (`vendor/avif-decode`) | |
| PSD | `psd` | 합성 이미지 |
| PCX | `image-extras` | |
| 카메라 RAW | `rawler` | 썸네일은 내장 미리보기 |

## 빌드 · 실행 · 테스트

[Rust](https://rustup.rs) (stable) 이 필요하다. Linux 는 `pkg-config libxkbcommon-dev libwayland-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libdbus-1-dev` 도 설치한다.

```bash
cargo test --workspace
cargo run -p iv-app -- "D:\Images"
cargo build --release -p iv-app          # target/release/imageviewer(.exe)
```

## 배포

| 플랫폼 | 명령 | 결과 |
|---|---|---|
| Windows | `powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1` | `artifacts\installer\ImageViewer-<버전>-portable.exe`, `-setup.exe`, `SHA256SUMS.txt` |
| macOS | `packaging/macos/package.sh <버전> <osx-arm64\|osx-x64> <실행 파일> <출력 폴더>` | `ImageViewer-<버전>-<rid>.tar.gz`(.app), `.dmg` |
| Linux | `packaging/linux/package.sh <버전> <linux-x64\|linux-arm64> <실행 파일> <출력 폴더>` | `ImageViewer-<버전>-<rid>.tar.gz`(실행 파일 하나), `.AppImage` |

- Windows `build.ps1` 은 테스트 → 릴리스 빌드(C 런타임 정적 링크, VC++ 재배포 패키지 불필요) → 포터블 exe → NSIS 설치 프로그램 → `SHA256SUMS.txt` 순서로 만든다.
  `-SkipTests` · `-SkipInstaller` 로 단계를 건너뛸 수 있고, [NSIS 3](https://nsis.sourceforge.io) 이 없으면 설치 프로그램은 건너뛴다.
  환경 변수 `IMAGEVIEWER_UPDATE_SIGNING_KEY` 에 서명 키(PEM) 경로를 넣으면 `SHA256SUMS.txt.sig` 도 만든다.
- 설치 프로그램(`packaging/windows/ImageViewer.nsi`)은 관리자 권한 없이 현재 사용자로 설치한다 (`%LOCALAPPDATA%\Programs\ImageViewer`, 64비트 Windows 전용).
  탐색기 메뉴 등록은 구성 요소 페이지의 선택 항목으로 동의를 받는다. v1.x 설치 위에 그대로 덮어 설치한다.
- 제거 시 탐색기 메뉴 키(이미지 확장자 포함), 시작 메뉴 · 바탕 화면 바로 가기, 설치 폴더, 프로그램 추가/제거 정보를 삭제한다.
  사용자 설정(`%LOCALAPPDATA%\ImageViewer`)은 남긴다.
- macOS 는 GitHub 비밀값(`MACOS_CERT_P12_BASE64` 등)이 있으면 Developer ID 로 서명 · 공증하고, 없으면 임시(ad-hoc) 서명한다. 비밀값 준비는 [packaging/macos/SIGNING.md](packaging/macos/SIGNING.md) 를 본다.
- MSI 패키지는 v2.0 부터 만들지 않는다.

## 자동 업데이트

GitHub 저장소(`crates/iv-update/src/lib.rs` 의 `REPOSITORY`, 현재 `edith2580/ImageViewer`)의 **최신 릴리스**로 업데이트한다.
저장소가 **공개(public)** 여야 한다 (비공개면 릴리스 정보를 읽지 못해 "최신 버전"으로 처리된다).

- 시작 5초 뒤, 20시간에 한 번 최신 릴리스를 확인한다 (설정 > 업데이트에서 끌 수 있음, 설정 > 정보 > **업데이트 확인** 으로 직접 확인).
  새 버전이 있으면 메인 창 오른쪽 위에 알림: **지금 업데이트** / **이 버전 건너뛰기** / 변경 내용 / 닫기.
- 다운로드 중에는 알림 · 정보 창의 **취소** 로 멈출 수 있고, 30초 동안 받은 데이터가 없으면(서버 · 연결이 멈춤) 스스로 중단한다.
- 받은 파일은 SHA-256 이 맞을 때만 쓴다. 값은 릴리스의 `SHA256SUMS.txt` 에서 찾고, 그 파일은
  `SHA256SUMS.txt.sig` (ECDSA P-256 / SHA-256 서명) 를 앱에 들어 있는 공개키(`crates/iv-update/src/lib.rs` 의 `PUBLIC_KEY`)로
  확인한 뒤에만 믿는다. 서명이 없거나 맞지 않으면 설치하지 않고 다운로드 페이지를 안내한다.
  (릴리스 파일과 확인값을 함께 바꿀 수 있는 사람도 서명 키 없이는 자동 업데이트로 프로그램을 바꿔치기할 수 없다)
- **설치 버전** (Windows, 설치 폴더가 프로그램 추가/제거 정보의 InstallLocation 과 같음): `ImageViewer-x.y.z-setup.exe` 를 받고,
  앱을 종료한 뒤 `setup.exe /S /RELAUNCH=<보던 경로>` 로 조용히 설치한다. 설치 프로그램은 앱이 끝나기를 기다렸다가 덮어쓰고
  다시 실행한다. 관리자 권한 창은 뜨지 않는다. 탐색기 메뉴는 이미 등록된 경우에만 다시 등록한다.
- **포터블** (Windows 단일 실행 파일): `ImageViewer-x.y.z-portable.exe` 를 exe 옆에 `ImageViewer.exe.new` 로 받고,
  `ImageViewer.exe` → `.old`, `.new` → `ImageViewer.exe` 로 바꿔 끼운 뒤 보던 경로로 다시 실행한다. 새 버전이 시작하면서 `.old` 를 지운다.
- macOS · Linux 는 새 버전을 알리고 다운로드 페이지를 연다.
- 개발(debug) 빌드는 자동 설치하지 않는다. 환경 변수 `IMAGEVIEWER_UPDATE_FEED`(예: `http://127.0.0.1:8765/`) ·
  `IMAGEVIEWER_UPDATE_KIND`(`portable` · `installed`) · `IMAGEVIEWER_UPDATE_PUBLIC_KEY` 로 로컬 시험 서버를 가리킬 수 있다.
- 사전 릴리스 버전(`2.1.0-beta.1`)은 `2.1.0` 으로 보고 비교한다.

릴리스 절차: 아래 **GitHub Actions 릴리스 가이드** 를 따른다 (태그를 푸시하면 빌드 · 서명 · 배포).
파일 이름은 바꾸지 않는다 (v1.x 를 포함한 모든 버전이 `-setup.exe` / `-portable.exe` 로 끝나는 파일을 찾는다).

### 업데이트 서명 키

- 서명 키(비밀키, PEM)는 GitHub 저장소 **Settings → Environments → `release-signing`** 의 환경 비밀값 `UPDATE_SIGNING_KEY` 에만 둔다.
  이 환경에 **Required reviewers** (본인)를 걸어 두면, 릴리스 워크플로가 서명하기 전에 승인을 기다린다.
  (저장소 쓰기 권한이 있는 토큰이 새어도, 승인 없이는 서명된 릴리스를 만들 수 없다)
- 비밀키는 저장소에 넣지 않는다. 처음 만든 키는 개발 PC 의 `%USERPROFILE%\.imageviewer-signing\update-signing-key.pem` 에 있다.
  **잃어버리면 이후 버전을 자동 업데이트로 배포할 수 없으므로** 암호 관리자 등 안전한 곳에 따로 보관한다.
- 키를 바꾸면 `crates/iv-update/src/lib.rs` 의 `PUBLIC_KEY` 와 그 값을 확인하는 테스트(`embedded_values_match_v1_releases`)도 함께 바꾼다. 이전 공개키를 가진 버전은 새 키로 서명한 릴리스를
  자동 설치하지 못하므로, 그 사용자들은 한 번 직접 내려받아 설치해야 한다.
- 새 키 만들기 (Git for Windows 의 openssl):

  ```bash
  openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out update-signing-key.pem
  openssl pkey -in update-signing-key.pem -pubout -outform DER | base64 -w0   # → PUBLIC_KEY 값
  ```

## Windows 탐색기 연동

- 설치 프로그램의 "탐색기 우클릭 메뉴" 구성 요소, 또는 앱의 **설정 → Windows 탐색기 연동 → 등록** (HKCU, 관리자 권한 불필요)
- 명령행: `ImageViewer.exe --register-shell` / `--unregister-shell`
- 대상: 폴더, 폴더 빈 공간, 압축 파일(.zip · .cbz · .7z · .cb7 · .rar · .cbr · .tar · .cbt), 지원하는 모든 이미지 파일 (이미지 파일은 그 폴더를 열고 해당 이미지를 선택)
- 등록 위치: `Directory\shell`, `Directory\Background\shell`, `SystemFileAssociations\<확장자>\shell` (.zip, .cbz, .jpg, .png, .webp ...)
- 여러 항목을 선택했을 때는 메뉴가 나타나지 않는다 (`MultiSelectModel=Single`).
- 설치 프로그램은 설치한 `ImageViewer.exe --register-shell` 을 실행해 등록하고, 제거 시 `--unregister-shell` 로 지운다.
- Windows 11 에서는 클래식 메뉴(**추가 옵션 표시**, Shift+F10)에 표시된다.
- 메뉴 이름은 `ImageViewer에서 보기(3)`: Shift+우클릭으로 메뉴를 연 뒤 **3** 을 누르면 바로 실행된다.
- 예전 버전으로 등록해 새로 지원하는 형식(예: 7z · RAR)이나 바뀐 메뉴 이름이 빠져 있으면, 같은 실행 파일로 시작할 때
  탐색기 메뉴 · 기본 앱 후보(Linux 는 데스크톱 엔트리)를 자동으로 다시 등록한다. 등록한 적이 없거나 다른 실행 파일로 등록된 것은 건드리지 않는다.

### Windows 기본 앱

- 설정 창 왼쪽 아래 **기본 앱 설정...**: ImageViewer 를 Windows 기본 앱 후보로 등록하고 **설정 > 앱 > 기본 앱** 의 ImageViewer 화면을 연다.
  Windows 10 / 11 은 앱이 스스로 기본 앱이 되는 것을 막으므로, 그 화면에서 "기본값으로 설정" 또는 형식별로 직접 고른다.
- 등록 (HKCU, 관리자 권한 불필요): ProgID `ImageViewer.Image` · `ImageViewer.Archive`, 확장자별 `OpenWithProgids`,
  `Software\ImageViewer\Capabilities`, `Software\RegisteredApplications\ImageViewer`. 대상은 지원하는 모든 이미지 확장자와 .zip / .cbz.
- 제거 프로그램(`--unregister-shell`)이 탐색기 메뉴와 함께 지운다.

## 화면 색 관리

보기 메뉴 · 우클릭 메뉴의 **색 관리** 에서 고른다 (기본: 자동).

| 방식 | 동작 |
| --- | --- |
| 자동 (모니터 색 프로필) | 창이 있는 모니터의 색 프로필로 변환. 광색역 모니터면 P3 · Adobe RGB 사진이 제 색으로, sRGB 이미지는 과포화 없이 보인다. Windows 자동 색 관리 · HDR 이 켜져 있거나 모니터 프로필이 sRGB 면 sRGB |
| sRGB | 항상 sRGB (광색역 색은 sRGB 범위로 줄인다) |
| Display P3 / Adobe RGB 모니터로 간주 | 프로필이 없는 광색역 모니터용 |

- 이미지를 디코딩할 때 lcms2 로 출력 색 공간에 맞춰 변환한다 (프로필 없는 이미지는 sRGB 로 간주).
  CMYK 는 포함된 ICC 프로필이 있으면 그것으로, 없으면 단순 공식으로 바꾼다.
- 모니터 프로필: Windows 는 디스플레이에 지정된 ICC 를 읽고, 창을 다른 모니터로 옮기면 다시 읽는다. macOS · Linux 는 sRGB.
- 이미지 정보(Tab)에 원본 색 프로필과 화면 출력 색 공간을 표시한다.
- 회색조 이미지는 변환하지 않는다.

## 다국어 (언어 파일)

화면 문구는 `lang/<코드>.json` 언어 파일에서 읽는다. 한국어(`ko.json`) · 영어(`en.json`)는 실행 파일에도 들어 있다.

- 기본값은 시스템 언어. 시스템 언어의 언어 파일이 없으면 영어 (`pt-BR` 처럼 지역까지 같은 언어를 먼저, 없으면 `pt` 처럼 언어만 같은 것)
- 설정 메뉴 → 언어(L), 또는 설정 창의 「표시 > 언어」에서 바꾸면 다시 시작하지 않고 바로 적용 (`settings.json` 의 `language`, 비어 있으면 시스템 언어)
- 언어 파일을 넣는 폴더 (뒤의 것이 우선, 같은 코드의 언어 파일은 뒤의 것이 대신함)
  - 실행 파일 옆 `lang` (Windows 설치 · 포터블, Linux tar.gz)
  - macOS: `ImageViewer.app/Contents/Resources/lang`
  - 사용자 데이터 폴더의 `lang` (`%LOCALAPPDATA%\ImageViewer\lang`, macOS `~/Library/Application Support/ImageViewer/lang`, Linux `~/.local/share/ImageViewer/lang`) — 설치 폴더에 쓸 수 없거나 AppImage 를 쓸 때
- 언어 파일은 앱을 시작할 때 읽는다 (새로 넣은 파일은 다시 시작하면 목록에 나타남)

언어 파일 형식 (UTF-8):

```json
{
  "meta": { "code": "ja", "name": "Japanese (日本語)", "author": "작성자", "appVersion": "2.2.0" },
  "strings": {
    "menu.file": "ファイル",
    "osd.slideshow_started": "スライドショー開始 ({seconds}秒 · {mode})"
  }
}
```

- `meta.code` 는 필수 (언어 코드, 설정에 저장되는 값), `meta.name` 은 언어 목록에 보이는 이름. `author` · `appVersion` 은 목록 항목에 마우스를 올리면 보인다
- `strings` 의 키 목록은 `lang/en.json` 을 복사해서 번역하면 된다. 중첩 객체(`{"menu": {"file": …}}` = `menu.file`)도 쓸 수 있다
- `{seconds}` 같은 자리 표시는 그대로 둔다. 빠진 키는 영어로 표시되므로 일부만 번역해도 된다
- 나눔고딕 · 기본 글꼴에 없는 글자(일본어 · 중국어 · 태국어 등)는 시스템 글꼴에서 찾아 그린다
- 로그 파일은 언어와 상관없이 한국어로 남는다

## 설정 파일

`%LOCALAPPDATA%\ImageViewer\settings.json` (macOS · Linux 는 각 OS 의 설정 폴더 아래 `ImageViewer`). 없거나 손상되면 기본값을 쓰고,
바꾼 값은 1초 뒤 자동 저장한다. v1.x(C# 판)와 같은 파일 · 같은 형식이라 업데이트해도 설정이 그대로 이어지며, 모르는 항목은 저장할 때 보존한다.
여러 창을 띄운 경우 저장할 때 그 창에서 바꾼 값만 지금 파일 위에 반영하므로(3방향 병합, `settings.json.lock` 파일 잠금), 다른 창이 바꾼 설정을 지우지 않는다.
개발할 때는 환경 변수 `IMAGEVIEWER_SETTINGS` 로 다른 설정 파일을 쓸 수 있다.
로그는 `%LOCALAPPDATA%\ImageViewer\logs` 에 7일간 보관하며, 메시지 · 오류(스택 추적 포함)의 전체 경로는 파일명만 남긴다 (예: `…\a.jpg`).
여러 창이 같은 파일에 쓰면 차례로 기다렸다가 쓴다.

## 동작 정책

| 항목                    | 결정                                                                                                                                                                                                                               |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 작은 이미지             | 보기 모드를 따름 (맞춤 모드는 확대, 원본 크기는 1:1)                                                                                                                                                                               |
| Fill 모드               | 비율을 유지한 채 이미지 전체가 창 안에 들어오는 가장 큰 크기 (잘리지 않음)                                                                                                                                                         |
| 이미지 순환             | 기본 사용 (설정 가능)                                                                                                                                                                                                              |
| 압축 파일 암호          | 미지원 — 해당 항목에 안내 메시지 표시                                                                                                                                                                                              |
| GIF / WebP 애니메이션   | 프레임 수 · 길이와 관계없이 모든 프레임 재생, 필터 미적용. GIF 는 지연 0~10ms 프레임을 100ms 로 표시 (브라우저와 같음), WebP 는 파일의 지연을 그대로 사용 (동영상 변환 파일의 1ms 프레임 포함, 모든 프레임이 0~10ms 일 때만 100ms) |
| 다중 페이지 TIFF        | 첫 페이지부터 표시, PageUp / PageDown 으로 이동 (회전 · 반전 유지)                                                                                                                                                                 |
| ICO                     | 가장 큰 프레임 표시                                                                                                                                                                                                                |
| 회전 · 반전             | 화면 표시에만 적용, 파일은 변경하지 않음, 다른 이미지로 이동하면 초기화                                                                                                                                                            |
| 폴더 감시               | 0.7초 동안 변경을 모아 한 번에 반영, 현재 이미지가 지워지면 같은 위치의 이미지 표시                                                                                                                                                |
| SVG · PDF · PS 등       | 미지원: 지원 형식만 허용(내용으로 판별)                                                                                                                                                                                            |
| 마우스 휠               | 기본 이전/다음 이미지 (Ctrl+휠 확대·축소), 설정으로 바꿀 수 있음                                                                                                                                                                   |
| 슬라이드쇼 전환 효과    | 슬라이드쇼가 넘길 때만 적용, 직접 넘기면(키 · 휠 · 썸네일) 바로 바뀜. 다음 이미지를 읽는 동안은 이전 이미지를 그대로 두고, 올라오는 순간 시작. 두 이미지의 크기 · 비율이 달라도 열린 곳에 이전 이미지가 남지 않음. 기본값 크로스페이드 · 0.6초 |
| 슬라이드쇼 중 수동 이동 | 타이머 재시작                                                                                                                                                                                                                      |
| 중복 실행               | 다중 실행 허용 (탐색기에서 연 경로마다 새 창)                                                                                                                                                                                      |
| 투명 이미지             | 배경색 위에 표시 (설정에서 체크무늬 배경 선택 가능)                                                                                                                                                                                |

## 표시 속도 · 메모리

- JPEG 는 화면에 필요한 크기 이상이 되는 가장 작은 비율(n/8)로 디코딩한다. 원본 크기 보기 · 확대로 더 큰 해상도가 필요해지면
  원본을 백그라운드에서 다시 읽어 바꿔 그린다.
- 이동 방향의 다음 이미지와 반대 방향 이미지를 미리 디코딩하고, 미리 읽기는 별도 대기열에서 처리해 지금 보려는 이미지를 막지 않는다.
  미리 읽는 중인 이미지로 이동하면 그 결과를 이어받는다. 슬라이드쇼는 재생 순서의 다음 이미지를 미리 읽는다.
- 고화질이 늦으면 이미 만든 썸네일을 같은 위치 · 크기에 먼저 보여 주고, 고화질이 준비되면 바꾼다.
- 디코딩 전에 픽셀 수를 검사 (기본 150 MP, 설정 가능), 압축 파일 항목은 실제 압축 해제 바이트 수로 한도 검사 (기본 512 MB, 최대 2047 MB).
- 디코딩 결과와 화면용 이미지는 크기 제한 LRU 캐시, 큰 이미지는 타일 텍스처로 나눠 GPU 에 올린다.
- GIF / WebP 애니메이션: 모든 프레임이 512 MB 안에 들어가면 한 번만 디코딩해 보관하고,
  넘으면 재생 위치 앞쪽 128 MB 만큼만 미리 디코딩해 두고 지나간 프레임은 버린다. 프레임 시각은 실제 경과 시간 기준으로 맞춘다.
  WebP 는 프레임마다 따로 압축되어 있어 최대 8프레임씩(코어 절반까지) 병렬로 디코딩 · 축소하고, 캔버스 합성만 차례로 한다.

## 프로젝트 구조

```text
crates/iv-core/       모델 · 설정(settings.json) · 다국어(i18n) · 자연 정렬 · 탐색 · 코믹 펼침 · 슬라이드쇼 순서 · 배율 계산 · LRU 캐시 · 로그
crates/iv-sources/    폴더 · ZIP · 7z · RAR · TAR 이미지 소스와 압축 항목 캐시
crates/iv-color/      lcms2 색 변환, 출력 프로필, 모니터 프로필 · HDR 감지
crates/iv-decode/     형식 판별 · 디코딩 · 애니메이션 · EXIF/메타 정보 · 필터 · 화면용 렌더링 · 썸네일
crates/iv-shell/      탐색기 메뉴 · Windows 기본 앱 등록, Linux 데스크톱 엔트리
crates/iv-update/     릴리스 확인 · 서명 검증 · 다운로드 · 설치 / 포터블 교체
crates/iv-app/        실행 파일 imageviewer: egui UI (창 · 메뉴 · 하단 바 · 대화 상자 · 단축키)
vendor/avif-decode/   asm 기본 기능을 끈 avif-decode 사본
packaging/            windows/ (build.ps1, NSIS), macos/ (.app · dmg, 서명 안내 SIGNING.md), linux/ (AppImage · tar.gz)
.github/workflows/    release.yml: 빌드 · 서명 · GitHub 릴리스
```

## GitHub Actions 릴리스 가이드

`.github/workflows/release.yml` 은 Windows · macOS(arm64 · x64) · Linux(x64 · arm64)를 빌드하고(Windows · macOS arm64 · Linux x64 는 테스트 포함),
배포 파일을 모아 서명한 뒤 GitHub Release 에 올린다.
마지막 릴리스 단계는 `release-signing` 환경에서 실행되므로, 환경에 승인자를 걸어 두었다면 Actions 화면에서 **Review deployments → Approve** 를 눌러야 서명 · 배포가 진행된다.

| 파일 이름                                  | 설명                                                                   |
| ------------------------------------------ | ---------------------------------------------------------------------- |
| `ImageViewer-<버전>-portable.exe`          | Windows 무설치 단일 실행 파일 (포터블 버전 자동 업데이트 대상)         |
| `ImageViewer-<버전>-setup.exe`             | Windows NSIS 설치 프로그램 (설치 버전 자동 업데이트 대상)              |
| `ImageViewer-<버전>-osx-arm64.dmg` / `.tar.gz` | macOS (Apple Silicon)                                              |
| `ImageViewer-<버전>-osx-x64.dmg` / `.tar.gz`   | macOS (Intel)                                                      |
| `ImageViewer-<버전>-linux-x64.AppImage` / `.tar.gz` | Linux (x64)                                                   |
| `ImageViewer-<버전>-linux-arm64.AppImage` / `.tar.gz` | Linux (ARM64)                                               |
| `SHA256SUMS.txt`                           | 배포 파일들의 SHA-256 해시 목록                                        |
| `SHA256SUMS.txt.sig`                       | `SHA256SUMS.txt` 의 서명 (없거나 맞지 않으면 앱이 자동 업데이트 안 함) |

---

### 방법 1: Git 태그를 푸시하여 자동 배포 (권장)

1. `CHANGELOG.md` 맨 위에 `## v<버전>` 절을 쓴다. 릴리스 노트로 그대로 쓰인다 (없으면 GitHub 자동 생성 노트).
2. `Cargo.toml` 의 `[workspace.package] version` 을 새 버전으로 바꾸고 커밋한다 (태그만 올려도 빌드할 때 맞춰 주지만, 저장소의 버전도 맞춰 두는 편이 좋다).
3. 태그를 푸시한다.

```powershell
git push origin main
git tag -a v2.0.0 -m "ImageViewer v2.0.0"
git push origin v2.0.0
```

- 태그 이름(`v2.0.0`)에서 버전(`2.0.0`)을 꺼내 빌드 전에 `Cargo.toml` 버전을 맞춘다. 설치 프로그램 · 실행 파일 · macOS 번들 버전도 이 값을 쓴다.
- 태그에 `-` 가 들어 있으면(예: `v2.1.0-beta.1`) **사전 릴리스**로 올린다. 사전 릴리스는 `releases/latest` 가 아니므로 자동 업데이트로 배포되지 않는다.
  정식 버전(`v2.1.0`)은 바로 기존 사용자에게 자동 업데이트로 간다.
- 워크플로는 `v*.*.*` 태그 푸시로만 실행된다. 브랜치 푸시나 Actions 탭의 수동 실행으로는 돌지 않는다.
  정식 배포 전에 전체 빌드를 확인하려면 사전 릴리스 태그(예: `v2.1.0-beta.1`)를 먼저 올린다.

---

### 방법 2: 로컬 PC에서 Windows 파일만 직접 빌드

```powershell
$env:IMAGEVIEWER_UPDATE_SIGNING_KEY = "$env:USERPROFILE\.imageviewer-signing\update-signing-key.pem"   # 서명할 때만
powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1 -Version 2.0.0
```

`artifacts\installer\` 의 `-setup.exe` · `-portable.exe` · `SHA256SUMS.txt` · `SHA256SUMS.txt.sig` 를 GitHub **Releases → Draft a new release** 에서
태그(`v<버전>`)와 함께 올린다. 서명 파일이 없으면 이 릴리스는 자동 업데이트되지 않는다.
macOS · Linux 파일까지 한 번에 만들려면 방법 1 을 쓴다.

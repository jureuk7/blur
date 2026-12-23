# blur 릴리즈

태그는 `v숫자.숫자.숫자` 형식으로 사용합니다. GitHub가 생성하는 소스 압축본에는 태그가 가리키는 전체 커밋이 포함됩니다. 공개 전 `python3 scripts/check_public.py`로 인덱스를 검사하고 참가자 정보가 없는지 직접 검토하세요.

## 변경 사항

배포 전에 해당 태그의 변경 내용을 `scripts/changes/v버전.md`에 짧은 한국어 목록으로 작성해 커밋합니다. 예를 들어 `scripts/changes/v0.6.19.md`를 참고하세요. 다운로드 링크와 변경 사항 제목은 자동으로 붙습니다. 해당 버전의 파일이 없거나 비어 있으면 공개 빌드를 시작하지 않습니다.

## 로컬 실행

이미 구성한 비공개 Apple Silicon 빌드 환경에서 저장소 루트를 기준으로 실행합니다. Python 3.11 이상, git, gh, Rust, Xcode 도구, OBS, FFmpeg, 7z를 사용합니다. BLUR_BUILDER에는 공개 app과 일치하는 소스, 승인된 공통 모델, OBS SDK, win6의 교차 컴파일 도구와 패키저, 필수 고지문, WebView2 SDK가 필요합니다. BLUR_NSIS는 run-makensis와 검증된 MicrosoftEdgeWebview2Setup.exe가 있는 폴더입니다. 두 경로는 저장소 외부에 두세요. 원본 녹음, 참가자 명단, 개인 모델은 필요 없습니다.

```sh
python3 -B scripts/release.py --builder "$BLUR_BUILDER" --nsis "$BLUR_NSIS" --output "$HOME/blur-builds"
```

기본 동작은 빌드와 검사까지입니다. `--publish`를 추가하면 새로 빌드한 두 파일과 SHA256SUMS.txt만 초안에 올리고 서버 해시가 모두 일치해야 공개합니다. 같은 버전은 덮어쓰지 않습니다. `--pack-only`는 이미 생성된 내부 패키지로 로컬 검사를 반복하는 옵션이며 자동 공개와 함께 쓸 수 없습니다. 내부 패키지와 빌드 디렉터리는 별도로 올리지 마세요.

## GitHub Actions

워크플로가 저장소에 반영된 후 main에서 수동 실행하거나 main과 같은 커밋에 버전 태그를 푸시합니다. 앱, 패키저와 태그의 버전이 일치해야 합니다. 빌드할 앱 소스는 비공개 환경에서도 같은 버전으로 준비해야 합니다.

`blur-release` 환경에서 승인된 태그와 main만 허용하고, 해당 워크플로에만 배정한 일회용 macOS ARM64 러너에 `blur-release` 레이블과 위 두 환경 변수를 설정합니다. 개인용 Mac이나 신뢰하지 않는 PR도 실행하는 공유 러너를 공개 저장소에 등록하지 마세요. 전용 러너를 격리할 수 없으면 로컬 실행을 사용하세요.

## 랜딩

최신 정식 릴리즈에 `blur-windows-x64.exe`와 `blur-macos-arm64.zip`이 모두 있어야 다운로드가 활성화됩니다. 버전은 태그에서 읽습니다. 캐시 갱신까지 몇 분 걸릴 수 있습니다. 플랫폼이나 서명 상태가 바뀌면 다운로드 안내와 릴리즈 설명도 함께 변경하세요.

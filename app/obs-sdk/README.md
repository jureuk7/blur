# OBS 33.0.1 빌드 도구

Apple Silicon Mac의 OBS 33.0.1, Xcode Command Line Tools를 사용합니다. `cc.sh`는 이 디렉터리 안에 있는 헤더와 로컬 OBS에 포함된 libobs 프레임워크를 연결합니다. 앱을 다른 위치에 설치했다면 `OBS_APP`에 앱 경로를 지정할 수 있습니다.

- [OBS Studio 33.0.1 소스](https://github.com/obsproject/obs-studio/tree/33.0.1/libobs) — GPL 2.0 이상. OBS의 `libobs/obsconfig.h.in`을 기준으로 macOS 정식 버전용 정의 두 개를 `obsconfig.h`에 넣었습니다. Linux용 선택 기능과 다른 플랫폼의 설치 경로 매크로는 정의하지 않습니다.
- [SIMDe v0.8.2 헤더](https://github.com/simd-everywhere/simde/tree/v0.8.2) — MIT. ARM64의 `libobs/util/sse-intrin.h`에서 사용합니다.

최초 빌드 때만 공개 소스 압축 파일을 내려받아 SHA-256을 확인합니다. 주소와 검증값은 `prepare.sh`에 있습니다. 이미 헤더가 준비되어 있으면 `cc.sh`는 네트워크에 접속하지 않습니다. 플러그인의 실행에는 헤더와 빌드 도구가 필요하지 않습니다.

## 확인 방법

```sh
./prepare.sh
./cc.sh -std=gnu17 -Wall -Wextra -Werror -bundle smoke.c -o smoke.bundle
./cc.sh -std=gnu17 -Wall -Wextra -Werror -DCHECK_API smoke.c -o smoke-test
./smoke-test
```

OBS 33.0.1에서는 `header 0x21000001 library 0x21000001 (33.0.1)`이 표시됩니다. smoke.bundle은 연결 확인에만 사용합니다. 이 파일을 OBS에 설치하지 마세요.

# 데스크톱 앱과 OBS 필터

0.6.17의 검토용 소스입니다. 기존 파일 경로, 앱 식별자와 프로젝트 이름(Keyveil, ReplayGuard)을 유지했습니다.

- [win6/app](win6/app/)에 Tauri 앱과 직접 작성한 UI 소스(`dist/`)가 있습니다.
- [win6/media](win6/media/)는 트랙 분석, 구간 비교, 내보내기를 담당합니다.
- [win6/plugin](win6/plugin/)은 OBS용 C 필터와 Rust 처리 루프입니다.
- [model5/engine](model5/engine/src/)은 음성 분리, 타건음 처리 및 개인화 로직입니다.
- [df](df/)는 DeepFilterNet의 Rust 소스 일부입니다. [MIT 또는 Apache-2.0](df/LICENSE)이 적용됩니다. [obs-sdk](obs-sdk/)에는 OBS와 SIMDe 헤더 준비 스크립트와 해당 라이선스가 있습니다.

## 빌드 범위

공개 트리에서는 아래 명령으로 Rust 프로젝트 구성을 확인할 수 있습니다.

```sh
cd app
for crate in model5/engine win6/media win6/plugin win6/app; do
  cargo metadata --no-deps --format-version 1 --offline --locked --manifest-path "$crate/Cargo.toml"
done
```

엔진은 컴파일 시 `model5/engine/`의 keyboard.bin, context.bin, voice.bin, spectral.bin, refiner.bin, taps.bin과 `df/models/DeepFilterNet3_ll_onnx.tar.gz`를 필요로 합니다. 앱은 빌드된 OBS 플러그인도 포함합니다. 이 파일들과 설치본은 공개 트리에서 제외했습니다. 빈 모델이나 임의의 대체 파일을 넣은 빌드를 방송에 사용하지 마세요.

개인 모델은 키보드 녹음에서 재조합한 소리 조각과 주변 소리를 담을 수 있습니다. 공유하지 마세요.

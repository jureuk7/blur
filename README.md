<p align="center"><img src="landing/public/logo.svg" alt="blur" width="156"></p>

# blur

OBS 생방송과 녹화 파일에서 키보드 소리를 감지하고 재조합하는 로컬 오디오 필터입니다. 타건음으로 입력 내용을 짐작하기 어렵게 하는 것이 목표입니다. 원래 타건음이 남을 수 있으며 민감한 정보를 입력할 때의 안전을 보장하지 않습니다.

| 폴더 | 내용 |
| --- | --- |
| [app](app/) | Tauri 데스크톱 앱, OBS 필터, Rust 오디오 엔진의 공개 소스 |
| [landing](landing/) | Next.js 웹사이트와 공개 음원으로 만든 비교 데모 |
| [scripts](scripts/) | 커밋 전 공개 파일 검사 |

앱은 새 버전이 있는지 GitHub에서 확인합니다. 설정에서 자동 확인을 끄거나, 앱을 시작할 때 새 버전을 자동으로 설치하도록 선택할 수 있습니다. 업데이트 확인에 녹음이나 영상을 보내지 않습니다.

## 다운로드

[Windows x64와 Mac Apple Silicon용 최신 버전](https://github.com/jureuk7/blur/releases/latest)을 받을 수 있습니다. OBS의 마이크 필터 목록에서 ‘blur · 타건음 변환’을 선택하세요.

## 웹사이트 실행

```sh
cd landing
npm ci
npm run dev
```

[로컬 웹사이트](http://localhost:3000)에서 처리 전후 소리를 비교할 수 있습니다. 데스크톱 앱은 모델 파일이 제외된 소스 검토용으로, 현재 이 저장소만으로는 완전한 실행 파일을 만들 수 없습니다. [구성 및 제약](app/README.md)을 확인해 주세요.

## 기여

녹음, 개인 모델, 방송 영상, 실제 파일 경로가 담긴 로그는 이슈나 PR에 첨부하지 마세요. 재현에는 공개 또는 합성 자료를 사용해 주세요. 변경 사항을 스테이징한 뒤 `python3 scripts/check_public.py`로 검사하세요. 새 바이너리와 데모는 출처와 이용 조건을 별도로 검토합니다.

## 라이선스

blur 코드에 [GPL-2.0-or-later](LICENSE)를 적용합니다. 외부 코드, 글꼴, 아이콘과 데모 음원에는 각 원본의 라이선스가 적용됩니다. [앱의 외부 코드](app/README.md)와 [웹사이트 음원 출처](landing/README.md)를 참고하세요.

# blur 웹사이트

Node.js 24에서 `npm ci` 후 `npm run dev`로 실행합니다. 배포 루트는 이 폴더입니다. `SITE_URL`에 실제 공개 origin(예시 `https://blur.example.org`)을 설정한 뒤 `npm run build`, `npm start` 순으로 실행합니다. Vercel에서는 별도 설정이 없으면 VERCEL_PROJECT_PRODUCTION_URL을 사용합니다. 도메인을 지정하지 않으면 canonical과 사이트맵 URL을 생략합니다.

첫 응답 HTML에 한국어 본문과 SoftwareApplication JSON-LD가 들어갑니다. 공유 이미지, robots.txt와 sitemap.xml은 빌드 시 생성됩니다. 설치 파일은 호스팅하지 않습니다. 서버의 /api/release가 GitHub 최신 정식 릴리스를 조회합니다. Windows와 macOS 설치본이 모두 올라온 경우에만 다운로드 링크를 표시합니다. 정적 파일 전용 호스팅에서는 이 API를 실행할 수 없습니다.

## 데모 음원

세 파일은 48 kHz 모노 signed PCM16 LE 형식으로 원본과 처리본을 차례로 담습니다. 각 구간은 13.62초입니다. 길이와 음량을 맞추고 앞뒤를 페이드 처리한 뒤 blur 엔진을 적용했습니다.

- 한국어 음성은 Google [FLEURS](https://huggingface.co/datasets/google/fleurs) 한국어 test 분할의 10111865575098096607.wav입니다. Alexis Conneau 외, FLEURS (2022), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). 원저작자의 보증을 의미하지 않습니다.
- 기계식 키보드는 [Nmb910](https://freesound.org/people/Nmb910/sounds/234923/), 노트북 키보드는 [BigKahuna360](https://freesound.org/people/BigKahuna360/sounds/155570/)의 [CC0](https://creativecommons.org/publicdomain/zero/1.0/) 자료입니다.
- demo-0은 기계식 키보드와 한국어 음성, demo-1은 노트북 키보드와 한국어 음성, demo-2는 기계식 타건음만 담습니다.

[Lucide](public/lucide-LICENSE.txt)와 [Interlude Variable](public/fonts/Interlude-LICENSE.txt)의 라이선스를 함께 제공합니다.

## 방문 통계

Vercel 운영 배포에서만 Web Analytics를 로드합니다. 방문 URL의 쿼리와 해시를 제거하며, 데모 음성이나 앱 데이터에 대한 커스텀 이벤트는 보내지 않습니다. 로컬과 프리뷰 배포는 통계에서 제외합니다.

const origin =
  process.env.SITE_URL ||
  (process.env.VERCEL_PROJECT_PRODUCTION_URL
    ? "https://" + process.env.VERCEL_PROJECT_PRODUCTION_URL
    : undefined);
export const site = origin ? new URL("/", origin) : undefined;
export const title = "blur | OBS 생방송과 녹화 파일을 위한 키보드 소리 필터";
export const description =
  "마이크에 담긴 키보드 타건음을 내 컴퓨터에서 감지하고 재조합해 입력 내용을 짐작하기 어렵게 해요. OBS 실시간 필터와 녹화 파일의 적용 전후 소리를 비교해 보세요.";

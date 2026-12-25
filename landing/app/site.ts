const origin =
  process.env.SITE_URL ||
  (process.env.VERCEL_PROJECT_PRODUCTION_URL
    ? "https://" + process.env.VERCEL_PROJECT_PRODUCTION_URL
    : undefined);
export const site = origin ? new URL("/", origin) : undefined;
export const title = "blur | OBS 생방송과 녹화 파일을 위한 키보드 소리 필터";
export const description =
  "OBS 생방송과 녹화 영상 속 키보드 소리를 바꿔 어떤 키를 눌렀는지 알아내기 어렵게 해요. blur를 쓰기 전과 후의 소리를 직접 들어보세요.";

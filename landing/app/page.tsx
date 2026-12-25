import { Downloads, Builds, HeaderDownload, SplitDownload } from "./downloads";
import Comment from "./comment";
import Interactions from "./interactions";
const repo = "https://github.com/jureuk7/blur";
const acknowledgements: [string, string][] = [
  ["세유", "https://www.youtube.com/@Settuser"],
  ["착한서준", "https://www.youtube.com/channel/UC_ZAyQayR74ZhUrcv73DBEQ"],
];

export default function Home() {
  return (
    <>
      <svg xmlns="http://www.w3.org/2000/svg" style={{ display: "none" }}>
        <symbol id="audio-lines" viewBox="0 0 24 24">
          <path d="M2 10v3" />
          <path d="M6 6v11" />
          <path d="M10 3v18" />
          <path d="M14 8v7" />
          <path d="M18 5v13" />
          <path d="M22 10v3" />
        </symbol>
        <symbol id="down" viewBox="0 0 24 24">
          <path d="M12 3v12m-5-5 5 5 5-5M4 15v4a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-4" />
        </symbol>
        <symbol id="windows" viewBox="0 0 24 24">
          <path
            fill="currentColor"
            stroke="none"
            d="M2 2h9v9H2zm11 0h9v9h-9zM2 13h9v9H2zm11 0h9v9h-9z"
          />
        </symbol>
        <symbol id="apple" viewBox="0 0 24 24">
          <path
            fill="currentColor"
            stroke="none"
            d="M17.05 12.54c.03 3.28 2.88 4.37 2.91 4.38-.03.08-.46 1.57-1.5 3.1-.9 1.32-1.84 2.63-3.32 2.66-1.45.03-1.92-.86-3.58-.86-1.66 0-2.18.83-3.55.89-1.43.05-2.52-1.43-3.43-2.74C2.72 17.28 1.3 12.39 3.22 9.07c.95-1.65 2.65-2.7 4.5-2.73 1.41-.03 2.74.94 3.59.94.86 0 2.46-1.16 4.15-.99.71.03 2.69.29 3.97 2.17-.1.06-2.41 1.41-2.38 4.08zM14.32 4.51C15.08 3.6 15.6 2.32 15.46 1c-1.1.04-2.43.73-3.21 1.64-.71.81-1.34 2.11-1.17 3.38 1.23.1 2.48-.62 3.24-1.51z"
          />
        </symbol>
      </svg>

      <Downloads>
        <Header />
        <main>
          <div className="opening">
            <canvas aria-hidden="true" id="field"></canvas>
            <Hero />
            <Demo />
          </div>
          <section className="story wrap">
            <div className="story-copy">
              <h2>
                <span>화면을 가려도</span> <span>키보드 소리는 들려요</span>
              </h2>
              <p>
                <span>
                  AI는 타건음을 듣고 어떤 키를 눌렀는지 짐작할 수 있어요.
                </span>{" "}
                <span>
                  blur는 키보드 소리를 짧게 잘라 섞어서 키마다 다른 소리의
                  특징을 가려줘요.
                </span>
              </p>
            </div>
            <div className="signal" aria-hidden="true">
              <div className="mask">
                <svg viewBox="0 0 24 24">
                  <rect x="4" y="10" width="16" height="12" rx="3" />
                  <path d="M7 10V7a5 5 0 0 1 10 0v3" />
                </svg>
                <i></i>
                <i></i>
                <i></i>
                <i></i>
                <i></i>
                <i></i>
                <i></i>
                <i></i>
                <i></i>
              </div>
              <svg
                className="trace"
                viewBox="0 0 360 88"
                preserveAspectRatio="none"
              ></svg>
            </div>
          </section>
          <Results />
          <div id="features">
            <section className="story wrap" id="live">
              <div className="studio" aria-hidden="true">
                <div className="mixer">
                  <div className="mixer-head">
                    <svg className="mic" viewBox="0 0 24 24" aria-hidden="true">
                      <path d="M9 5a3 3 0 0 1 6 0v7a3 3 0 0 1-6 0ZM5 10v2a7 7 0 0 0 14 0v-2m-7 9v3" />
                    </svg>{" "}
                    Mic/Aux <span>48 kHz</span>
                  </div>
                  <div className="meter"></div>
                  <div className="meter"></div>
                  <div className="scale">
                    <span>-60</span>
                    <span>-50</span>
                    <span>-40</span>
                    <span>-30</span>
                    <span>-20</span>
                    <span>-10</span>
                    <span>0</span>
                  </div>
                  <div className="filter">
                    <img data-mark src="/mark-dark.svg" alt="" />
                    blur
                    <div className="mini-wave"></div>
                    <i>
                      <b></b>
                    </i>
                  </div>
                </div>
              </div>
              <div className="story-copy">
                <span className="section-name">생방송</span>
                <h2>
                  <span>방송 중에도 타건음을</span>{" "}
                  <span>실시간으로 가려줘요</span>
                </h2>
                <p>
                  <span>OBS에서 마이크에 blur 필터를 켜 두세요.</span>{" "}
                  <span>
                    Rust로 만든 필터가 0.01초씩 소리를 처리해서 타자를 칠 때마다
                    마이크를 끄지 않아도 돼요.
                  </span>
                </p>
              </div>
            </section>
            <section className="story wrap" id="recording">
              <div className="story-copy">
                <span className="section-name">녹화 파일</span>
                <h2>
                  <span>녹화한 영상에선</span> <span>마이크 소리만 바꿔요</span>
                </h2>
                <p>
                  <span>키보드를 친 부분을 일일이 찾을 필요 없어요.</span>{" "}
                  <span>
                    마이크 트랙을 고르면 blur가 알아서 타건음을 바꿔줘요. 따로
                    녹음한 게임 소리나 음악은 그대로 쓸 수 있어요.
                  </span>
                </p>
              </div>
              <div className="stems">
                <div>
                  <span>
                    <svg viewBox="0 0 24 24" aria-hidden="true">
                      <path d="M9 5a3 3 0 0 1 6 0v7a3 3 0 0 1-6 0ZM5 10v2a7 7 0 0 0 14 0v-2m-7 9v3" />
                    </svg>
                    마이크
                  </span>
                  <div className="mini-wave" aria-hidden="true"></div>
                  <small>blur 적용</small>
                </div>
                <div>
                  <span>
                    <svg viewBox="0 0 24 24" aria-hidden="true">
                      <path d="M8 6h8q3 0 4 4l2 8q-1 4-6-2H8q-5 6-6 2l2-8q1-4 4-4Zm-2 5h4m-2-2v4m7-1h.1m2-2h.1" />
                    </svg>
                    게임 소리
                  </span>
                  <div className="mini-wave" aria-hidden="true"></div>
                  <small>원본 유지</small>
                </div>
                <div>
                  <span>
                    <svg viewBox="0 0 24 24" aria-hidden="true">
                      <path d="M9 17V5l11-2v12M9 17a3 2.5 0 1 1-6 0 3 2.5 0 1 1 6 0m11-2a3 2.5 0 1 1-6 0 3 2.5 0 1 1 6 0" />
                    </svg>
                    배경음악
                  </span>
                  <div className="mini-wave" aria-hidden="true"></div>
                  <small>원본 유지</small>
                </div>
              </div>
            </section>
            <section className="story wrap" id="personal">
              <div className="personal-art" aria-hidden="true">
                <div className="model">
                  <svg className="mic" viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M9 5a3 3 0 0 1 6 0v7a3 3 0 0 1-6 0ZM5 10v2a7 7 0 0 0 14 0v-2m-7 9v3" />
                  </svg>
                  <div className="mini-wave"></div>
                  <svg className="keys" viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M4 5h16q2 0 2 2v10q0 2-2 2H4q-2 0-2-2V7q0-2 2-2M6 9h.1m3.9 0h.1m3.9 0h.1m3.9 0h.1M6 12h.1m3.9 0h.1m3.9 0h.1m3.9 0h.1M8 15h8" />
                  </svg>
                </div>
              </div>
              <div className="story-copy">
                <span className="section-name">개인 모델</span>
                <h2>
                  <span>내 키보드와 마이크에</span>{" "}
                  <span>딱 맞게 설정해요</span>
                </h2>
                <p>
                  <span>같은 키보드도 마이크 위치에 따라 다르게 들려요.</span>{" "}
                  <span>
                    방송할 때처럼 앉아서 목소리와 타건음을 차례로 녹음해 보세요.
                    내 방송 환경에 맞는 모델을 만들 수 있어요.
                  </span>
                </p>
              </div>
            </section>
          </div>
          <Security />
          <div className="wrap">
            <section id="faq" className="section">
              <h2>자주 묻는 질문</h2>
              <div>
                <details>
                  <summary>녹화 파일을 서버에 올려야 하나요?</summary>
                  <p>
                    아니요. blur는 내 컴퓨터에서 바로 소리를 바꿔요. 방송을 켜면
                    OBS가 평소처럼 방송 플랫폼으로 영상과 소리를 보내요.
                  </p>
                </details>
                <details>
                  <summary>blur를 켜면 비밀번호를 입력해도 괜찮나요?</summary>
                  <p>
                    키보드와 마이크에 따라 원래 소리가 일부 남을 수 있어요.
                    비밀번호를 입력할 때는 화면을 가리고 마이크도 잠시 꺼
                    주세요.
                  </p>
                </details>
                <details>
                  <summary>
                    게임 소리나 음악이 함께 들어간 트랙에도 쓸 수 있나요?
                  </summary>
                  <p>
                    쓸 수는 있지만 게임 소리나 음악까지 함께 바뀔 수 있어요.
                    가능하면 마이크만 따로 녹음한 트랙을 골라 주세요.
                  </p>
                </details>
                <details>
                  <summary>
                    Windows에 설치할 때 왜 추가 다운로드가 필요한가요?
                  </summary>
                  <p>
                    앱 화면을 띄우는 WebView2나 영상 편집에 쓰는 도구가 없으면
                    설치할 때 함께 받아요.
                  </p>
                </details>
                <details>
                  <summary>OBS에는 어떻게 설치하나요?</summary>
                  <p>
                    OBS를 닫고 blur에서 OBS 플러그인을 설치하세요. OBS를 다시
                    열어 오디오 샘플 레이트를 48 kHz로 맞춘 뒤, 오디오 믹서에서
                    마이크 필터에 blur를 추가해 주세요.
                  </p>
                </details>
              </div>
            </section>
          </div>
          <section className="final" id="downloads">
            <img src="/mark.svg" alt="" />
            <h2>내 컴퓨터에 맞는 버전 받기</h2>
            <Builds />
            <a className="security-link" href="#security">
              개인정보 보호
            </a>
          </section>
        </main>
      </Downloads>
      <footer className="wrap" id="footer">
        <div className="footer-main">
          <div className="footer-brand">
            <a href="#home" className="logo" aria-label="blur 홈">
              <img src="/logo.svg" alt="blur" />
            </a>
            <p>생방송과 다시보기를 위한 키보드 소리 필터</p>
          </div>
          <div className="footer-nav" role="navigation" aria-label="하단 메뉴">
            <div>
              <h3>기능</h3>
              <a href="#live">생방송</a>
              <a href="#recording">녹화 파일</a>
              <a href="#personal">개인 모델</a>
            </div>
            <div>
              <h3>안내</h3>
              <a href="#demo">직접 들어보기</a>
              <a href="#results">테스트 결과</a>
              <a href="#security">개인정보 보호</a>
              <a href="#faq">자주 묻는 질문</a>
            </div>
            <div>
              <h3>다운로드</h3>
              <a href="#downloads">데스크톱 앱</a>
              <a href={`${repo}/releases`}>업데이트 내역</a>
              <a href={repo}>GitHub</a>
            </div>
          </div>
        </div>
        <div className="footer-bottom">
          <small>© {new Date().getFullYear()} blur</small>
          <div className="footer-links">
            <Comment channels={acknowledgements} />
            <button id="sources" aria-haspopup="dialog" aria-controls="credits">
              음원 출처
            </button>
          </div>
        </div>
      </footer>
      <Credits />
      <Interactions />
    </>
  );
}
function Header() {
  return (
    <header className="wrap">
      <a className="logo" href="#home" aria-label="blur 홈">
        <img src="/logo.svg" alt="blur" />
      </a>
      <nav id="nav">
        <a href="#demo">데모</a>
        <a href="#features">기능</a>
        <a href="#security">보안</a>
        <a href="#faq">FAQ</a>
      </nav>
      <div className="header-tools">
        <HeaderDownload />
        <a
          className="github"
          href={repo}
          target="_blank"
          rel="noopener noreferrer"
          aria-label="GitHub 열기"
        >
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <path
              fill="currentColor"
              stroke="none"
              d="M12 .7a11.6 11.6 0 0 0-3.67 22.6c.58.1.79-.25.79-.56v-2.16c-3.23.7-3.91-1.38-3.91-1.38-.53-1.34-1.29-1.7-1.29-1.7-1.05-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.04 1.77 2.72 1.26 3.38.96.1-.74.4-1.26.73-1.55-2.58-.29-5.29-1.29-5.29-5.74 0-1.27.46-2.31 1.2-3.13-.12-.3-.51-1.48.12-3.08 0 0 .98-.31 3.2 1.19a11 11 0 0 1 5.82 0c2.22-1.5 3.2-1.19 3.2-1.19.63 1.6.24 2.78.12 3.08.74.82 1.2 1.86 1.2 3.13 0 4.47-2.72 5.44-5.31 5.73.42.36.79 1.07.79 2.16v3.21c0 .31.21.67.8.55A11.6 11.6 0 0 0 12 .7Z"
            />
          </svg>
        </a>
      </div>
      <button
        id="menu"
        aria-label="메뉴"
        aria-controls="nav"
        aria-expanded="false"
      >
        <svg viewBox="0 0 24 24">
          <path d="M3 8h18M3 16h18" />
        </svg>
      </button>
    </header>
  );
}
function Hero() {
  return (
    <section className="hero wrap">
      <div className="backer">
        <span>Backed by</span>
        <img src="/algorix.svg" alt="Algorix" width="80" height="24" />
      </div>
      <h1 aria-label="이제 다시보기도 한결 마음 편히 올리세요">
        <span className="phrase">
          <span>이제</span>{" "}
          <svg className="clapperboard" aria-hidden="true" viewBox="0 0 24 24">
            <g className="lid">
              <path d="M20.2 6 3 11l-.9-2.4c-.3-1.1.3-2.2 1.3-2.5l13.5-4c1.1-.3 2.2.3 2.5 1.3Z" />
              <path d="m6.2 5.3 3.1 3.9" />
              <path d="m12.4 3.4 3.1 4" />
            </g>
            <path d="M3 11h18v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z" />
          </svg>{" "}
          <span>다시보기도</span>
        </span>
        <span className="phrase">
          <span>한결</span>{" "}
          <svg className="heart" aria-hidden="true" viewBox="0 0 24 24">
            <path
              pathLength="1"
              d="M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z"
            />
          </svg>{" "}
          <span>마음</span> <span>편히</span> <span>올리세요</span>
        </span>
      </h1>
      <p>
        마이크를 켜 둔 채로 편하게 타이핑하세요.
        <br />
        blur가 생방송과 녹화 영상 속 키보드 소리를 바꿔줘요.
      </p>
      <div className="actions">
        <SplitDownload />
        <a href="#demo" className="secondary">
          <svg className="headphones" viewBox="0 0 24 24" aria-hidden="true">
            <path d="M3 16v-4a9 9 0 0 1 18 0v4M3 14a2 2 0 0 1 2-2h2v8H5a2 2 0 0 1-2-2zm18 0a2 2 0 0 0-2-2h-2v8h2a2 2 0 0 0 2-2z" />
          </svg>
          직접 들어보기
        </a>
      </div>
    </section>
  );
}
function Demo() {
  return (
    <section id="demo" aria-label="데모">
      <div className="demohead">
        <div className="picker">
          <button
            id="scene"
            role="combobox"
            aria-label="데모"
            aria-expanded="false"
            aria-controls="scenes"
          >
            <svg className="keys" viewBox="0 0 24 24" aria-hidden="true">
              <path d="M4 5h16q2 0 2 2v10q0 2-2 2H4q-2 0-2-2V7q0-2 2-2M6 9h.1m3.9 0h.1m3.9 0h.1m3.9 0h.1M6 12h.1m3.9 0h.1m3.9 0h.1m3.9 0h.1M8 15h8" />
            </svg>
            <span>기계식 키보드와 말소리</span>
            <svg className="arrow" viewBox="0 0 24 24" aria-hidden="true">
              <path d="m6 9 6 6 6-6" />
            </svg>
          </button>
          <div id="scenes" role="listbox" aria-label="데모" hidden>
            <div id="scene0" role="option" aria-selected="true">
              기계식 키보드와 말소리
            </div>
            <div id="scene1" role="option" aria-selected="false">
              노트북 키보드와 말소리
            </div>
            <div id="scene2" role="option" aria-selected="false">
              키보드 소리만
            </div>
          </div>
        </div>
        <div id="toggle" data-mode="0">
          <button aria-pressed="true">원본</button>
          <button aria-pressed="false">
            <img src="/mark.svg" alt="" />
            blur 적용
          </button>
        </div>
      </div>
      <div className="player">
        <button
          id="play"
          data-play="재생"
          data-pause="일시정지"
          aria-label="재생"
        >
          <svg viewBox="0 0 24 24">
            <path
              className="triangle"
              d="M6 5Q6 2 9 4L20 11Q22 12 20 13L9 20Q6 22 6 19Z"
            />
            <path className="pause" d="M5 4h5v16H5zm9 0h5v16h-5z" />
          </svg>
        </button>
        <div id="rail">
          <canvas></canvas>
          <span id="hoverTime" aria-hidden="true"></span>
          <i id="cursor"></i>
          <input
            id="seek"
            type="range"
            min="0"
            defaultValue="0"
            step=".01"
            aria-label="재생 위치 이동"
          />
        </div>
        <div className="timing">
          <div id="equalizer" aria-hidden="true"></div>
          <div className="time">
            <span id="elapsed">0:00</span> <b>/</b> <span id="total">0:13</span>
          </div>
        </div>
      </div>
      <div className="demofoot">
        <p className="tip">
          <svg className="headphones" viewBox="0 0 24 24" aria-hidden="true">
            <path d="M3 16v-4a9 9 0 0 1 18 0v4M3 14a2 2 0 0 1 2-2h2v8H5a2 2 0 0 1-2-2zm18 0a2 2 0 0 0-2-2h-2v8h2a2 2 0 0 0 2-2z" />
          </svg>
          재생 중에 원본과 바꾼 소리를 번갈아 들어보세요.
        </p>
        <div className="volume">
          <button id="sound" data-mute="음소거" data-unmute="음소거 해제">
            <svg className="speaker" viewBox="0 0 24 24" aria-hidden="true">
              <path d="M3 9h4l5-4v14l-5-4H3zM16 9q3 3 0 6M19 6q6 6 0 12" />
            </svg>
            <svg className="mute" viewBox="0 0 24 24" aria-hidden="true">
              <path d="M3 9h4l5-4v14l-5-4H3zM16 10l5 5m0-5-5 5" />
            </svg>
          </button>
          <input
            type="range"
            min="0"
            max="1"
            defaultValue=".8"
            step=".01"
            id="volume"
            aria-label="소리 크기"
          />
        </div>
      </div>
      <p id="error" hidden role="alert">
        오디오를 불러오지 못했어요
      </p>
    </section>
  );
}

// The wave illustrates the change. Only the two endpoints are measurements.
function ResultWave() {
  const peaks = [
    2, 2, 3, 4, 6, 8, 9, 8, 6, 5, 6, 5, 3, 2, 3, 5, 7, 7, 6, 4, 3, 3, 4, 4, 3,
    2, 1, 1, 2, 2, 3, 2, 2, 1, 1, 1, 2, 2, 1, 1, 1, 1, 1, 1, 1, 2, 1, 1, 1,
  ];
  return (
    <svg className="results-wave" viewBox="0 0 440 204" aria-hidden="true">
      <defs>
        {Array.from(new Set(peaks), (height) => (
          <g key={height} id={`wave-dots-${height}`}>
            {Array.from({ length: height * 2 + 1 }, (_, i) => {
              const y = i - height;
              const edge = (y / (height + 1)) ** 2;
              return (
                <circle
                  key={i}
                  cy={9 * y}
                  r={(2.8 - 1.9 * edge).toFixed(2)}
                  opacity={(1 - 0.5 * edge).toFixed(2)}
                />
              );
            })}
          </g>
        ))}
      </defs>
      {peaks.map((height, i) => {
        const t = i / (peaks.length - 1);
        const y = 102 + Math.round((18 - 12 * t) * Math.sin(10.7 * t + 0.19));
        const tilt = Math.round(10 * Math.sin(5 * t));
        return (
          <g
            key={i}
            transform={`translate(${4 + i * 9} ${y}) skewX(${tilt})`}
            style={{ animationDelay: `${(i - peaks.length) * 54}ms` }}
          >
            <use
              href={`#wave-dots-${height}`}
              fill={`color-mix(in srgb, currentColor, var(--violet) ${Math.min(100, i * 3)}%)`}
              opacity={Math.min(1, (i + 1) / 8, (peaks.length - i) / 8)}
            />
          </g>
        );
      })}
    </svg>
  );
}

function Results() {
  const total = 115;
  const scores = [
    { label: "원본", hits: 85 },
    { label: "blur 적용", hits: 15 },
  ];
  return (
    <section id="results" aria-labelledby="results-title">
      <div className="wrap results-content">
        <div className="results-intro">
          <h2 id="results-title">AI는 몇 번이나 맞혔을까요?</h2>
          <p>타건음만 듣고 어떤 키를 눌렀는지 맞히는 실험이에요.</p>
        </div>
        <div className="comparison">
          <dl className="scores">
            {scores.map(({ label, hits }, i) => (
              <div key={label}>
                <dt>
                  {i === 0 ? (
                    <svg viewBox="0 0 24 24" aria-hidden="true">
                      <use href="#audio-lines" />
                    </svg>
                  ) : (
                    <img src="/mark.svg" alt="" width="22" height="22" />
                  )}
                  {label}
                </dt>
                <dd>
                  <strong>
                    {((hits / total) * 100).toFixed(1)}
                    <small>%</small>
                  </strong>
                  <span>
                    {total}번 중 {hits}번
                  </span>
                </dd>
              </div>
            ))}
          </dl>
          <ResultWave />
        </div>
        <details>
          <summary>
            <span>F87 Pro 키보드 한 대로 진행한 내부 테스트예요.</span>
            <b>측정 방법</b>
          </summary>
          <p>
            같은 녹음의 원본과 blur 0.6.22 개인 모델을 적용한 소리로 AI를 따로
            학습시켰어요. 키를 누를 때마다 AI가 첫 번째로 고른 답이 실제로 누른
            키와 같은지 확인했어요. 공백은 포함하고 숫자와 영문은 뺐어요.
          </p>
          <p>
            비밀번호나 문장 전체를 맞히는 실험과는 달라요. 키보드와 마이크, 녹음
            환경에 따라 결과가 달라질 수 있어요.
          </p>
        </details>
      </div>
    </section>
  );
}

function Security() {
  return (
    <section id="security">
      <div className="wrap security-content">
        <div className="security-top">
          <div className="story-copy">
            <span className="section-name">보안</span>
            <h2>
              <span>목소리와 녹화 파일은</span>{" "}
              <span>내 컴퓨터에서 처리해요</span>
            </h2>
            <p>
              <span>원본 영상도, 목소리도 서버에 올리지 않아요.</span>{" "}
              <span>
                직접 만든 개인 모델은 내 컴퓨터에만 저장하고, 원할 때 앱에서
                지울 수 있어요.
              </span>
            </p>
          </div>
          <div className="privacy-art" aria-hidden="true">
            <div className="mini-wave"></div>
            <div className="lock">
              <svg viewBox="0 0 24 24">
                <g className="shackle">
                  <path d="M7 10V7a5 5 0 0 1 10 0v3" />
                </g>
                <rect x="3" y="10" width="18" height="12" rx="2" />
                <circle cx="12" cy="16" r="1" />
              </svg>
            </div>
            <div className="mini-wave"></div>
          </div>
        </div>
      </div>
    </section>
  );
}
function Credits() {
  return (
    <dialog id="credits" aria-labelledby="creditsTitle">
      <div>
        <button className="dismiss" aria-label="닫기">
          ×
        </button>
        <h2 id="creditsTitle">데모 음원 출처</h2>
        <dl>
          <div>
            <dt>한국어 음성</dt>
            <dd>
              <a
                href="https://huggingface.co/datasets/google/fleurs"
                title="10111865575098096607.wav"
              >
                Google FLEURS
              </a>
              <a href="https://creativecommons.org/licenses/by/4.0/">
                CC BY 4.0
              </a>
            </dd>
          </div>
          <div>
            <dt>기계식 키보드</dt>
            <dd>
              <a href="https://freesound.org/people/Nmb910/sounds/234923/">
                Nmb910
              </a>
              <a href="https://creativecommons.org/publicdomain/zero/1.0/">
                CC0
              </a>
            </dd>
          </div>
          <div>
            <dt>노트북 키보드</dt>
            <dd>
              <a href="https://freesound.org/people/BigKahuna360/sounds/155570/">
                BigKahuna360
              </a>
              <a href="https://creativecommons.org/publicdomain/zero/1.0/">
                CC0
              </a>
            </dd>
          </div>
        </dl>
        <p>
          공개된 키보드 녹음에 blur를 적용했어요. 말소리가 있는 예시에는 한국어
          음성을 함께 넣었어요.
        </p>
      </div>
    </dialog>
  );
}

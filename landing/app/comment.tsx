"use client";

import { useRef, useState, useEffect } from "react";

const gif =
  "https://cafeptthumb-phinf.pstatic.net/MjAyNjExMThfMzkg/MDAxNzk0OTI5NTU5MjA2.2Ask2FW_ZVxPx_Ar05CjkFPQwpB_hk1-FcB80wq3-dYg.72vhG_Wpu8oBb9zqY6N4Ej1-s9oHPPpeNUoodO37i74g.GIF/IMG_1976-1.gif";

function Walker() {
  const path = useRef<HTMLDivElement>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const lane = path.current;
    if (!lane || failed) return;
    const reduced = matchMedia("(prefers-reduced-motion: reduce)");
    let move: Animation | undefined;
    let position = 0.5;
    function walk() {
      if (!lane || reduced.matches) return;
      const next =
        position > 0.5 ? Math.random() * 0.38 : 0.62 + Math.random() * 0.38;
      const distance = Math.abs(next - position) * lane.clientWidth;
      const translate = (x: number) => "translateX(" + x * 100 + "%)";
      lane.dataset.direction = next > position ? "right" : "left";
      move = lane.animate(
        [{ transform: translate(position) }, { transform: translate(next) }],
        {
          duration: 650 + distance * (8 + Math.random() * 5),
          delay: 300 + Math.random() * 1100,
          easing: "ease-in-out",
          fill: "both",
        },
      );
      position = next;
      move.onfinish = walk;
    }
    function reset() {
      move?.cancel();
      position = 0.5;
      walk();
    }
    reset();
    reduced.addEventListener("change", reset);
    return () => {
      move?.cancel();
      reduced.removeEventListener("change", reset);
    };
  }, [failed]);
  if (failed) return null;
  return (
    <div className="walkway" aria-hidden="true">
      <div ref={path}>
        <img
          referrerPolicy="no-referrer"
          src={gif}
          alt=""
          width="82"
          height="82"
          onError={() => setFailed(true)}
        />
      </div>
    </div>
  );
}

export default function Comment({
  channels,
}: {
  channels: [string, string][];
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        aria-haspopup="dialog"
        aria-controls="comment"
        onClick={() => {
          dialog.current?.showModal();
          setOpen(true);
        }}
      >
        개발자 코멘트
      </button>
      <dialog
        id="comment"
        ref={dialog}
        aria-labelledby="comment-title"
        onClose={() => setOpen(false)}
        onClick={(e) => {
          if (e.target === e.currentTarget) e.currentTarget.close();
        }}
      >
        <div>
          <button
            className="dismiss"
            aria-label="닫기"
            onClick={() => dialog.current?.close()}
          >
            ×
          </button>
          {open && <Walker />}
          <h2 id="comment-title">blur를 만든 이유</h2>
          <p>
            AI가 키보드 소리만 듣고도 어떤 내용을 입력했는지 짐작할 수 있어요.
            그 때문에 제가 자주 보는 방송인들이 다시보기를 올리지 못하는 게
            속상했어요.
          </p>
          <p>
            방송인들이 생방송을 할 때도, 다시보기를 올릴 때도 조금 더 마음
            편했으면 해서 blur를 만들었어요.
          </p>
          <p>
            테스트에 함께해 주신 두 유튜버님이 아니었다면 blur를 완성하지 못했을
            거예요. 두 분께 진심으로 감사드려요.
          </p>
          {channels.length > 0 && (
            <div className="channels">
              {channels.map(([name, url]) => (
                <a
                  key={name}
                  href={url}
                  target="_blank"
                  rel="noopener noreferrer"
                  aria-label={name + " 유튜브 채널"}
                >
                  <svg
                    aria-hidden="true"
                    width="19"
                    height="14"
                    viewBox="0 0 24 18"
                  >
                    <path
                      fill="#f03"
                      d="M23.5 3.2A3 3 0 0 0 21.4 1C19.5.5 12 .5 12 .5S4.5.5 2.6 1A3 3 0 0 0 .5 3.2C0 5.1 0 9 0 9s0 3.9.5 5.8A3 3 0 0 0 2.6 17c1.9.5 9.4.5 9.4.5s7.5 0 9.4-.5a3 3 0 0 0 2.1-2.2C24 12.9 24 9 24 9s0-3.9-.5-5.8Z"
                    />
                    <path fill="white" d="M9.6 5.4v7.2L15.9 9Z" />
                  </svg>
                  {name}
                </a>
              ))}
            </div>
          )}
        </div>
      </dialog>
    </>
  );
}

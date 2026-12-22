"use client";
import {
  createContext,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
const systems = [
  ["windows", "Windows", "x64"],
  ["mac", "Mac", "Apple Silicon"],
] as const;
type Release = { tag: string; windows: string; mac: string };
const Context = createContext<{
  release?: Release;
  mobile: boolean;
  status: string;
  retry: () => void;
  show: () => void;
}>(null!);
function Icon({ name }: { name: string }) {
  return (
    <svg aria-hidden="true">
      <use href={"#" + name} />
    </svg>
  );
}
export function Downloads({ children }: { children: ReactNode }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [mobile, setMobile] = useState(false);
  const [release, setRelease] = useState<Release>();
  const [status, setStatus] = useState("loading");
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    if (
      /Android|iPhone|iPad|iPod|Mobile/i.test(navigator.userAgent) ||
      (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1)
    ) {
      setMobile(true);
      setStatus("mobile");
      return;
    }
    const controller = new AbortController();
    setStatus("loading");
    fetch("/api/release", { signal: controller.signal })
      .then(async (r) => {
        if (!r.ok) throw Error();
        const data = await r.json();
        if (controller.signal.aborted) return;
        setRelease(data || undefined);
        setStatus(data ? "ready" : "empty");
      })
      .catch(() => {
        if (!controller.signal.aborted) setStatus("error");
      });
    return () => controller.abort();
  }, [attempt]);
  return (
    <Context.Provider
      value={{
        mobile,
        release,
        status,
        retry: () => setAttempt((i) => i + 1),
        show: () => dialog.current?.showModal(),
      }}
    >
      {children}
      <dialog
        id="download"
        aria-labelledby="download-title"
        ref={dialog}
        onClick={(e) => {
          if (e.target === e.currentTarget) dialog.current?.close();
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
          <h2 id="download-title">blur 다운로드</h2>
          <Builds />
        </div>
      </dialog>
    </Context.Provider>
  );
}
export function HeaderDownload() {
  const { mobile, show } = useContext(Context);
  return (
    <button
      type="button"
      className="small"
      data-dl
      disabled={mobile}
      aria-haspopup="dialog"
      onClick={show}
    >
      <Icon name="down" />
      다운로드
    </button>
  );
}
export function Builds() {
  const { release, mobile, status, retry } = useContext(Context);
  return (
    <>
      <div className="builds">
        {systems.map(([key, name, cpu]) => {
          const content = (
            <>
              <Icon name={key === "mac" ? "apple" : key} />
              <div>
                {name}
                <small>
                  {cpu}
                  {release && " · " + release.tag}
                </small>
              </div>
              <span>
                <Icon name="down" />
                다운로드
              </span>
            </>
          );
          return release ? (
            <a key={key} href={release[key]}>
              {content}
            </a>
          ) : (
            <div key={key} aria-disabled="true">
              {content}
            </div>
          );
        })}
      </div>
      <p role="status" className="download-note">
        {mobile ? (
          "컴퓨터에서 받을 수 있어요."
        ) : status === "error" ? (
          <>
            설치 파일을 확인하지 못했어요.{" "}
            <button onClick={retry}>다시 시도</button>
          </>
        ) : release ? (
          "설치 파일에 서명이 없어 보안 경고가 뜰 수 있어요."
        ) : status === "empty" ? (
          "아직 공개된 설치 파일이 없어요."
        ) : (
          "설치 파일을 확인하고 있어요."
        )}
      </p>
    </>
  );
}
export function SplitDownload() {
  const { mobile, release, show } = useContext(Context);
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null),
    trigger = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [open]);
  if (mobile)
    return (
      <button data-dl disabled className="primary">
        <Icon name="down" />
        다운로드
      </button>
    );
  const label = (
    <>
      <Icon name="down" />
      Windows
    </>
  );
  return (
    <div
      className="os-select"
      ref={box}
      onBlur={(e) => {
        if (e.relatedTarget && !e.currentTarget.contains(e.relatedTarget))
          setOpen(false);
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          setOpen(false);
          trigger.current?.focus();
        }
        if (e.key === "ArrowDown" || e.key === "ArrowUp") {
          e.preventDefault();
          setOpen(true);
          requestAnimationFrame(() => {
            const items = Array.from(
              box.current?.querySelectorAll<HTMLElement>(
                ".os-list a,.os-list button",
              ) || [],
            );
            const i = items.indexOf(document.activeElement as HTMLElement);
            items[
              e.key === "ArrowDown"
                ? (i + 1) % items.length
                : i <= 0
                  ? items.length - 1
                  : i - 1
            ]?.focus();
          });
        }
      }}
    >
      <div className="primary os-pill">
        {release ? (
          <a href={release.windows} aria-label="Windows용 blur 받기">
            {label}
          </a>
        ) : (
          <button onClick={show} aria-haspopup="dialog">
            {label}
          </button>
        )}
        <button
          ref={trigger}
          onClick={() => setOpen(!open)}
          aria-expanded={open}
          aria-controls="os-list"
          aria-label="다른 운영체제 선택"
        >
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <path d="m6 9 6 6 6-6" />
          </svg>
        </button>
      </div>
      <div
        id="os-list"
        className="os-list"
        hidden={!open}
        onClick={() => setOpen(false)}
      >
        {systems.map(([key, name, cpu]) => {
          const content = (
            <>
              <Icon name={key === "mac" ? "apple" : key} />
              {name} · {cpu}
              <Icon name="down" />
            </>
          );
          return release ? (
            <a key={key} href={release[key]}>
              {content}
            </a>
          ) : (
            <button key={key} onClick={show}>
              {content}
            </button>
          );
        })}
      </div>
    </div>
  );
}

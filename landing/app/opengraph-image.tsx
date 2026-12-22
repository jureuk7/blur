import { ImageResponse } from "next/og";
import { readFile } from "node:fs/promises";
export const alt = "blur";
export const size = { width: 1200, height: 630 };
export default async function Image() {
  const logo = await readFile("public/logo.svg", "base64");
  return new ImageResponse(
    <div
      style={{
        width: "100%",
        height: "100%",
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        background: "linear-gradient(135deg, #ffffff, #eeeaff)",
      }}
    >
      <img
        src={"data:image/svg+xml;base64," + logo}
        width={480}
        height={160}
        alt="blur"
      />
    </div>,
    size,
  );
}

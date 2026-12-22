const repo = "jureuk7/blur";
const headers = { "Cache-Control": "public, max-age=60, s-maxage=180" };
export async function GET() {
  try {
    const response = await fetch(
      "https://api.github.com/repos/" + repo + "/releases/latest",
      {
        next: { revalidate: 180 },
        signal: AbortSignal.timeout(6000),
        headers: {
          Accept: "application/vnd.github+json",
          "User-Agent": "blur-landing",
        },
      },
    );
    if (response.status === 404) return Response.json(null, { headers });
    if (!response.ok) throw Error();
    const { tag_name: tag, draft, prerelease, assets } = await response.json();
    if (
      draft ||
      prerelease ||
      typeof tag !== "string" ||
      !/^v\d+\.\d+\.\d+$/.test(tag)
    )
      return Response.json(null, { headers });
    const url = (name: string) => {
      const expected =
        "https://github.com/" + repo + "/releases/download/" + tag + "/" + name;
      return assets.some(
        (a: { browser_download_url: string; state: string; size: number }) =>
          a.browser_download_url === expected &&
          a.state === "uploaded" &&
          a.size > 0,
      )
        ? expected
        : null;
    };
    const windows = url("blur-windows-x64.exe");
    const mac = url("blur-macos-arm64.zip");
    return Response.json(windows && mac ? { tag, windows, mac } : null, {
      headers,
    });
  } catch {
    return Response.json(null, {
      status: 503,
      headers: { "Cache-Control": "no-store" },
    });
  }
}

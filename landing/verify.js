// The release manifest is served with the page. Only the browser reads the selected file.
const picker = document.querySelector("#installer");
const verifyButton = document.querySelector("#verify");
const result = document.querySelector("#verification");
verifyButton.onclick = () => picker.click();
picker.onchange = async () => {
  const file = picker.files[0];
  if (!file) return;

  const show = (state, name = "") => {
    result.dataset.state = state;
    result.textContent = [name, result.dataset[state]]
      .filter(Boolean)
      .join(" · ");
  };
  verifyButton.disabled = true;
  show("pending");
  try {
    if (!window.crypto?.subtle) throw Error("Secure context required");
    const response = await fetch("SHA256SUMS.txt?v=0.6.17", {
      cache: "no-store",
    });
    if (!response.ok) throw Error("Missing manifest");
    const entries = (await response.text())
      .trim()
      .split(/\r?\n/)
      .map((line) => line.split(/  +/));
    if (
      entries.length !== 2 ||
      entries.some(([hash, name]) => !/^[a-f0-9]{64}$/.test(hash) || !name)
    )
      throw Error("Invalid manifest");
    if (![267307143, 264096716].includes(file.size)) return show("different");
    const bytes = await crypto.subtle.digest(
      "SHA-256",
      await file.arrayBuffer(),
    );
    const digest = Array.from(new Uint8Array(bytes), (b) =>
      b.toString(16).padStart(2, "0"),
    ).join("");
    const matched = entries.find(([hash]) => hash === digest);
    if (matched)
      show(
        "same",
        matched[1].endsWith(".exe") ? "Windows 0.6.17" : "Mac 0.6.17",
      );
    else show("different");
  } catch {
    show("unavailable");
  } finally {
    picker.value = "";
    verifyButton.disabled = false;
  }
};

"""Inspect staged blobs, including files force-added past .gitignore."""
import hashlib
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
BINARY = {
    "app/win6/app/dist/icon.png": "e2f75245764f6edd5710188e8d6b7e50a0e9e6c2e7a919b6ab26a19d3f2a91f3",
    "app/win6/app/icons/icon.icns": "2ae353301552afb96650ef47aff469571b90a01198df9b69bec89c244c6af3f3",
    "app/win6/app/icons/icon.ico": "7d6899cf4a6029cf03df42abc026b1f65dce38e56818e354e45d8bb1c27a86a7",
    "app/win6/app/icons/icon.png": "e2f75245764f6edd5710188e8d6b7e50a0e9e6c2e7a919b6ab26a19d3f2a91f3",
    "landing/public/demo-0.pcm": "4e5de30aec8e7683a28d624decd4d5758c309b10e8710804ffa29b0a5c0b8fe6",
    "landing/public/demo-1.pcm": "c167ac6f22949f429438c0e538be376e7b4e1f08f13bb9fe600bd5f444e8ff81",
    "landing/public/demo-2.pcm": "bd08f3aa6f0470f4a4e4829c46dc9bd7929e3c752a11e9db2ca872bb6a192b31",
    "landing/public/fonts/PretendardVariable.woff2": "9599f12fd42fc0bce1cd50b47a0c022e108d7aa64dd0d1bb0ed44f3282d900b4",
}
TEXT = set("css ts tsx js html json toml lock plist md txt sh c h py ini def rs svg".split())
SENSITIVE = re.compile(
    rb"-----BEGIN [A-Z ]*PRIVATE KEY-----|(?:gh[pousr]_|github_pat_)[A-Za-z0-9_]{25,}"
    rb"|/User[s]/[^/\s'\"<>]+/|[A-Za-z]:[\\/]+Users[\\/]+[^\\/\s]+[\\/]"
    rb"|data:(?:audio|video)/[^,]+;base64,[A-Za-z0-9+/]{64}|[A-Za-z0-9+/]{512}"
)


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def inspect(path, data):
    if path in BINARY:
        return hashlib.sha256(data).hexdigest() == BINARY[path]
    name = Path(path)
    if name.name not in {".gitignore", "LICENSE", "LICENSE-MIT", "LICENSE-APACHE"}:
        workflows = {
            ".github/workflows/check.yml",
            ".github/workflows/release.yml",
            ".github/actionlint.yaml",
        }
        if (name.suffix[1:] not in TEXT and path not in workflows) or name.name.startswith(".env"):
            return False
    try:
        data.decode("utf-8")
    except UnicodeDecodeError:
        return False
    return len(data) < 1024 * 1024 and b"\0" not in data and not SENSITIVE.search(data)


def main():
    rejected = []
    entries = git("ls-files", "--stage", "-z").split(b"\0")[:-1]
    for item in entries:
        meta, filename = item.split(b"\t", 1)
        mode, oid, stage = meta.decode().split()
        path = filename.decode()
        if (mode not in {"100644", "100755"} or stage != "0"
                or not inspect(path, git("cat-file", "blob", oid))):
            rejected.append(path)
    if rejected:
        sys.exit("Review before publishing:\n" + "\n".join(rejected))
    print(f"Checked {len(entries)} staged files")


if __name__ == "__main__":
    main()

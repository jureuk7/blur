"""Local Apple Silicon release driver. Build inputs stay on the trusted build machine."""

import argparse
import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import tarfile
import tempfile
import zipfile
from pathlib import Path

REPO = "jureuk7/blur"
ROOT = Path(__file__).resolve().parents[1]
WIN = "blur-windows-x64.exe"
MAC = "blur-macos-arm64.zip"
MAC_UPDATE = "blur-macos-arm64.app.tar.gz"
MANIFEST = "latest.json"
ASSETS = (WIN, MAC, MAC_UPDATE, MANIFEST)
EXTRAS = {
    "COPYING",
    "win6/build.sh",
    "win6/env.sh",
    "win6/fix.sh",
    "win6/mac.sh",
    "win6/verify.sh",
    "win6/toolchain/setup.sh",
    "win6/pack/setup.nsi",
    "win6/pack/installer.py",
    "win6/pack/deps-helper/Cargo.lock",
    "win6/pack/deps-helper/Cargo.toml",
    "win6/pack/deps-helper/src/main.rs",
    "win6/pack/windows-ko.txt",
    "win6/pack/mac-ko.txt",
    "win6/pack/both-ko.txt",
    "win6/pack/build-source.md",
}


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def run(*args, cwd=ROOT):
    subprocess.run(args, cwd=cwd, check=True)


def output(*args):
    return subprocess.check_output(args, cwd=ROOT).decode().strip()


def digest(data):
    return hashlib.sha256(data).hexdigest()


def inspect(name, data):
    for token in [
        str(Path.home()),
        ".codex/",
        "SKILL.md",
        "AGENTS.md",
        ".gemini/",
        ".claude/",
        "Antigravity",
    ]:
        for encoding in ("utf8", "utf-16le"):
            check(token.encode(encoding) not in data, "Unexpected metadata in " + name)


def source(raw, app, notice):
    stream = io.BytesIO()
    with (
        zipfile.ZipFile(io.BytesIO(raw)) as original,
        zipfile.ZipFile(stream, "w", zipfile.ZIP_DEFLATED) as clean,
    ):
        for entry in original.infolist():
            name = entry.filename.removeprefix("Source/")
            if name.startswith("win6/plugin/dist/") or name.endswith(
                (".bin", ".tar.gz")
            ):
                continue
            data = original.read(entry)
            if name == "model5/engine/Training.md":
                data = notice
            elif name == "README.md":
                data = (ROOT / "app/README.md").read_bytes()
            elif name in EXTRAS:
                if name == "win6/pack/build-source.md":
                    data = (ROOT / "app/README.md").read_bytes()
            else:
                check(
                    name in app and digest(data) == app[name],
                    "Unexpected source: " + name,
                )
            inspect(name, data)
            clean.writestr(entry, data)
    return stream.getvalue()


def sanitize(package, target, app):
    from installer import PAYLOAD
    from make import OBS_FILES, OBS_FOLDERS

    expected = set(PAYLOAD)
    if target.name == MAC:
        expected = {
            n
            for n in expected
            if not n.startswith("OBS/")
            and n
            not in {
                "blur.exe",
                "WebView2Loader.dll",
                "Notices/WebView2-SDK-LICENSE.txt",
                "Notices/WebView2-SDK-NOTICE.txt",
                "Notices/webview2-com-LICENSE.txt",
                "Notices/llvm-mingw.txt",
            }
        }
        expected.update(["Notices/objc2-LICENSE.md", "Notices/plist-LICENCE.txt"])
        expected.update("OBS/" + OBS_FOLDERS["mac"] + "/" + n for n in OBS_FILES["mac"])
        expected.update(
            "blur.app/Contents/" + n
            for n in (
                "Info.plist",
                "MacOS/blur",
                "Resources/blur.icns",
                "_CodeSignature/CodeResources",
            )
        )
    sums = []
    prefix = package.stem + "/"
    with (
        zipfile.ZipFile(package) as z,
        zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as out,
    ):
        check(
            sorted(z.namelist())
            == sorted(prefix + n for n in expected | {"SHA256SUMS.txt"}),
            "Unexpected package contents",
        )
        original = {
            n: h
            for h, n in (
                l.split("  ", 1)
                for l in z.read(prefix + "SHA256SUMS.txt").decode().splitlines()
            )
        }
        notice = (
            z.read(prefix + "Notices/Training.md")
            .split(b"\n## 0.6.5")[0]
            .decode()
            .split("## 학습과 사용 범위")[0]
        )
        check("creativecommons.org" in notice, "Missing attribution")
        check("FLEURS" in notice and len(notice) < 1300, "Review public attribution")
        notice = ("# blur\n\n" + notice.split("\n", 1)[1]).encode()
        for name in sorted(expected):
            entry = z.getinfo(prefix + name)
            data = z.read(entry)
            check(digest(data) == original[name], "Stale input " + name)
            if name == "Source.zip":
                data = source(data, app, notice)
            elif name == "Notices/Training.md":
                data = notice
            inspect(name, data)
            out.writestr(entry, data)
            sums.append(digest(data) + "  " + name + "\n")
        out.writestr(prefix + "SHA256SUMS.txt", "".join(sums))


def mac_update(bundle, target):
    # Tauri strips the first path component. Include only the verified app,
    # without the distribution's source ZIP, user names or build metadata.
    def clean(info):
        check(info.isfile() or info.isdir(), "Unexpected link in app")
        info.uid = info.gid = 0
        info.uname = info.gname = ""
        info.mtime = 0
        return info

    with tarfile.open(target, "w:gz", format=tarfile.USTAR_FORMAT) as archive:
        archive.add(bundle, arcname="blur.app", filter=clean)


def sign_updates(stage, version, win):
    local_cli = win / "updater-cli/node_modules/.bin/tauri"
    cli = os.environ.get("BLUR_TAURI_CLI") or (
        local_cli if local_cli.is_file() else shutil.which("tauri")
    )
    check(cli, "Set BLUR_TAURI_CLI to the Tauri 2.13+ executable")
    key = Path(os.getenv("TAURI_SIGNING_PRIVATE_KEY_PATH") or
               Path.home() / ".config/blur-release/updater.key").expanduser().resolve()
    check(key.is_file() and ROOT not in key.parents, "Missing external updater signing key")
    check(key.stat().st_mode & 0o077 == 0, "Updater key must be readable only by its owner")
    env = {**os.environ, "TAURI_SIGNING_PRIVATE_KEY_PATH": str(key)}
    env.pop("TAURI_SIGNING_PRIVATE_KEY", None)
    env.setdefault("TAURI_SIGNING_PRIVATE_KEY_PASSWORD", "")
    platforms = {}
    for platform, name in [("windows-x86_64", WIN), ("darwin-aarch64", MAC_UPDATE)]:
        subprocess.run(
            [cli, "signer", "sign", "--app-version", version, name],
            cwd=stage, env=env, stdout=subprocess.DEVNULL, check=True,
        )
        signature = (stage / (name + ".sig")).read_text().strip()
        platforms[platform] = {
            "url": f"https://github.com/{REPO}/releases/download/v{version}/{name}",
            "signature": signature,
        }
    (stage / MANIFEST).write_text(json.dumps(
        {"version": version, "platforms": platforms}, indent=2) + "\n")
    # Exercise Tauri's verifier with the application's pinned public key before
    # moving anything into the output directory. No signing key is passed to Cargo.
    verify_env = {k: v for k, v in os.environ.items() if not k.startswith("TAURI_SIGNING_")}
    verify_env.update({
        "BLUR_UPDATE_STAGE": str(stage.resolve()),
        "CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS": f"--remap-path-prefix={Path.home()}=/build",
    })
    verification = subprocess.run(
        [
            "cargo", "test", "--locked", "--offline", "--release", "--target",
            "aarch64-apple-darwin", "--bin", "blur", "--", "--exact",
            "updates::tests::verify_release", "--ignored",
        ],
        cwd=win / "app",
        env=verify_env,
        stdout=subprocess.PIPE,
        text=True,
    )
    print(verification.stdout)
    verification.check_returncode()
    # Cargo exits successfully even when a renamed test no longer matches.
    check("1 passed; 0 failed" in verification.stdout, "Updater verification did not run")


def prepare_assets(dest, win, version, app, nsis):
    import sys

    pack = win / "pack"
    with tempfile.TemporaryDirectory(dir=dest) as tmp:
        stage = Path(tmp)
        for platform, name in [("Windows-x64", WIN), ("macOS-arm64", MAC)]:
            package = pack / "dist" / f"blur-{version}-preview-{platform}.zip"
            clean = stage / (MAC if name == MAC else package.name)
            sanitize(package, clean, app)
            if name == WIN:
                run(
                    sys.executable,
                    pack / "installer.py",
                    "--archive",
                    clean,
                    "--makensis",
                    nsis / "run-makensis",
                    "--bootstrapper",
                    nsis / "MicrosoftEdgeWebview2Setup.exe",
                    "--output",
                    stage / WIN,
                )
            else:
                run("ditto", "-x", "-k", clean, stage / "check")
                bundle = stage / "check" / package.stem / "blur.app"
                run("codesign", "--verify", "--deep", "--strict", bundle)
                mac_update(bundle, stage / MAC_UPDATE)
                run(bundle / "Contents/MacOS/blur", "--self-test", cwd=stage)
        sign_updates(stage, version, win)
        for name in ASSETS:
            shutil.move(stage / name, dest / name)
    sums = dest / "SHA256SUMS.txt"
    sums.write_text(
        "".join(digest((dest / n).read_bytes()) + "  " + n + "\n" for n in ASSETS)
    )
    print(sums.read_text())


def main():
    import sys

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--builder", type=Path, required=True)
    parser.add_argument("--nsis", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--pack-only", action="store_true")
    parser.add_argument("--publish", action="store_true")
    args = parser.parse_args()
    builder = args.builder.resolve()
    nsis = args.nsis.resolve()
    win = builder / "win6"
    pack = win / "pack"
    sys.path.insert(0, str(pack))
    import make

    check(
        builder.is_dir() and ROOT not in builder.parents and ROOT != builder,
        "Use an isolated private builder",
    )
    version = make.VERSION
    tag = "v" + version
    check(re.fullmatch(r"v\d+\.\d+\.\d+", tag), "Invalid tag")
    if os.getenv("GITHUB_REF_TYPE") == "tag":
        check(os.environ["GITHUB_REF_NAME"] == tag, "Tag and app version differ")
    if args.publish:
        notes = release_notes(tag)
        check(not args.pack_only, "Publish requires a fresh build")
        check(
            not output(
                "gh",
                "api",
                f"repos/{REPO}/releases",
                "--paginate",
                "--jq",
                f'.[] | select(.tag_name=="{tag}") | .id',
            ),
            "Release already exists",
        )
    head = output("git", "rev-parse", "HEAD")
    check(
        output("gh", "api", "repos/" + REPO + "/commits/main", "--jq", ".sha") == head,
        "Release only the public main commit",
    )
    check(
        output("git", "status", "--porcelain", "--", "app") == "",
        "Unexpected app edits",
    )
    files = output("git", "ls-tree", "-r", "--name-only", head, "app").splitlines()
    app = {n[4:]: digest((ROOT / n).read_bytes()) for n in files}
    for n, h in app.items():
        if n not in ("README.md", "obs-sdk/README.md"):
            check(
                digest((builder / n).read_bytes()) == h, "Different build source " + n
            )
    check(
        json.loads((win / "app/tauri.conf.json").read_text())["version"] == version,
        "Version mismatch",
    )
    if not args.pack_only:
        for script in ["plugin/build-mac.sh", "plugin/build.sh", "mac.sh", "build.sh"]:
            run("bash", script, cwd=win)
        run(
            "bash",
            "-ec",
            'source ./env.sh; export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="$CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS --remap-path-prefix=$HOME=/build"; cd pack/deps-helper; cargo build --locked --release --target x86_64-pc-windows-gnu',
            cwd=win,
        )
        run(sys.executable, "make.py", cwd=pack)
    dest = args.output.resolve() / tag
    check(ROOT not in dest.parents, "Choose a directory outside the public repository")
    dest.mkdir(parents=True, exist_ok=True)
    prepare_assets(dest, win, version, app, nsis)
    if args.publish:
        publish(tag, version, head, dest, notes)


def release_notes(tag):
    path = f"scripts/changes/{tag}.md"
    changes = output("git", "show", f"HEAD:{path}")
    check(changes, f"Add release notes to {path}")
    base = f"https://github.com/{REPO}/releases/download/{tag}"
    return (
        f"- [Windows x64 다운로드 (.exe)]({base}/{WIN})\n"
        f"- [Mac Apple Silicon 다운로드 (.zip)]({base}/{MAC})\n\n"
        f"## 변경 사항\n\n{changes}"
    )


def publish(tag, version, head, dest, notes):
    sums = dest / "SHA256SUMS.txt"
    run(
        "gh",
        "release",
        "create",
        tag,
        "--repo",
        REPO,
        "--draft",
        "--target",
        head,
        "--title",
        "blur " + version,
        "--notes",
        notes,
        *(dest / name for name in ASSETS),
        sums,
    )
    rid = output(
        "gh",
        "release",
        "view",
        tag,
        "--repo",
        REPO,
        "--json",
        "databaseId",
        "--jq",
        ".databaseId",
    )
    assets = json.loads(
        output("gh", "api", "repos/" + REPO + "/releases/" + rid + "/assets")
    )
    check(
        {a["name"]: a["digest"] for a in assets}
        == {
            n: "sha256:" + digest((dest / n).read_bytes())
            for n in (*ASSETS, sums.name)
        },
        "Draft asset verification failed",
    )
    run("gh", "release", "edit", tag, "--repo", REPO, "--draft=false", "--latest")


if __name__ == "__main__":
    main()

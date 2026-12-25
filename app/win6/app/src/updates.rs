//! Only the Rust side chooses where an update comes from. The webview can
//! confirm a version, never supply an executable, signature or arbitrary URL.
use super::{acquire, capture::Recorder, Answer};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

const RELEASES: &str = "https://github.com/jureuk7/blur/releases/download";
#[cfg(target_os = "macos")]
const ASSET: &str = "blur-macos-arm64.app.tar.gz";
#[cfg(windows)]
const ASSET: &str = "blur-windows-x64.exe";
#[cfg(not(any(windows, target_os = "macos")))]
const ASSET: &str = "";

fn expected_asset(version: &str, url: &str) -> bool {
    !ASSET.is_empty()
        && version.split('.').count() == 3
        && version
            .split('.')
            .all(|part| part.parse::<u64>().is_ok_and(|v| v.to_string() == part))
        && url == format!("{RELEASES}/v{version}/{ASSET}")
}

const CHECK_ERROR: &str = "새 버전을 확인하지 못했어요. 인터넷 연결을 확인하고 다시 시도해 주세요.";
const VERIFY_ERROR: &str = "공식 배포 파일인지 확인할 수 없어 업데이트를 중단했어요.";

async fn available(app: &AppHandle) -> Answer<Option<Update>> {
    let update = app
        .updater_builder()
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|_| CHECK_ERROR)?
        .check()
        .await
        .map_err(|error| match error {
            tauri_plugin_updater::Error::ReleaseNotFound => {
                "업데이트 정보를 찾지 못했어요. 잠시 후 다시 확인해 주세요."
            }
            _ => CHECK_ERROR,
        })?;
    if let Some(ref item) = update {
        if item.signature.is_empty() || !expected_asset(&item.version, item.download_url.as_str()) {
            return Err(VERIFY_ERROR.into());
        }
    }
    Ok(update)
}

#[tauri::command]
pub(super) async fn check_update(app: AppHandle) -> Answer<Option<String>> {
    Ok(available(&app).await?.map(|u| u.version))
}

#[tauri::command]
pub(super) async fn install_update(app: AppHandle, version: String, automatic: bool) -> Answer<()> {
    let _lease = acquire(&app)?;
    // The macOS updater replaces a whole bundle. Never point it at a directory
    // of loose developer binaries or a translocated, read-only application.
    #[cfg(target_os = "macos")]
    {
        let root = super::root_dir()?;
        if !root.ends_with("Contents/MacOS")
            || !root
                .ancestors()
                .nth(2)
                .is_some_and(|dir| dir.extension().is_some_and(|ext| ext == "app"))
            || root
                .components()
                .any(|part| part.as_os_str() == "AppTranslocation")
        {
            return Err("blur 앱을 응용 프로그램 폴더로 옮겨서 다시 열어 주세요.".into());
        }
    }
    if app.state::<Recorder>().is_active() {
        return Err("녹음을 마친 뒤 업데이트해 주세요.".into());
    }
    if automatic && super::setup::obs_running().await != Some(false) {
        return Err("OBS를 닫은 뒤 업데이트해 주세요.".into());
    }
    // The published release can change between the background check and approval.
    let mut update = available(&app)
        .await?
        .filter(|u| u.version == version)
        .ok_or("배포 버전이 바뀌었어요. 새 버전을 다시 확인해 주세요.")?;
    update.timeout = Some(Duration::from_secs(300));
    let mut received = 0u64;
    let mut last = 0;
    let bytes = update
        .download(
            |size, total| {
                received += size as u64;
                if let Some(total) = total.filter(|n| *n > 0) {
                    let percent = (received.saturating_mul(100) / total).min(100);
                    if percent > last {
                        last = percent;
                        let _ = app.emit("update-progress", percent);
                    }
                }
            },
            || {
                let _ = app.emit("update-progress", "verifying");
            },
        )
        .await
        .map_err(|_| "설치 파일을 받거나 서명을 확인하지 못했어요. 잠시 후 다시 시도해 주세요.")?;
    if automatic && super::setup::obs_running().await != Some(false) {
        return Err("OBS를 닫은 뒤 업데이트해 주세요.".into());
    }
    let _ = app.emit("update-progress", "installing");
    // Tauri verifies the bytes and signed version again before installing.
    update
        .install(bytes)
        .map_err(|_| "업데이트를 설치하지 못했어요. 앱이 있는 폴더의 쓰기 권한을 확인해 주세요.")?;
    #[cfg(target_os = "macos")]
    app.restart();
    #[cfg(not(target_os = "macos"))]
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_stable_release_asset_is_accepted() {
        let url = format!("{RELEASES}/v0.7.0/{ASSET}");
        assert!(expected_asset("0.7.0", &url));
        for other in [
            url.replace("jureuk7", "untrusted"),
            url.replace("https:", "http:"),
            format!("{url}.old"),
            format!("{url}?src=extra"),
        ] {
            assert!(!expected_asset("0.7.0", &other));
        }
        assert!(!expected_asset("0.7.1", &url));
        for version in ["1", "1.0.0-beta", "../v0.7.0", "0.07.0"] {
            assert!(!expected_asset(
                version,
                &format!("{RELEASES}/v{version}/{ASSET}")
            ));
        }
    }

    // Test the two finished release artifacts against the actual updater and the
    // public key compiled into blur. Install only into a disposable macOS fixture.
    #[test]
    #[ignore = "run by scripts/release.py after both platform packages have been signed"]
    fn verify_release() {
        use std::{fs, path::PathBuf};
        use tauri::test::{mock_builder, mock_context, noop_assets};
        let dir = PathBuf::from(std::env::var_os("BLUR_UPDATE_STAGE").unwrap());
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("latest.json")).unwrap()).unwrap();
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["plugins"]["updater"]["requireSignedVersion"], true);
        assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
        let mut context = mock_context(noop_assets());
        context.config_mut().plugins = serde_json::from_value(config["plugins"].clone()).unwrap();
        context.package_info_mut().version = "0.0.1".parse().unwrap();
        let app = mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .unwrap();
        for (platform, name) in [
            ("windows-x86_64", "blur-windows-x64.exe"),
            ("darwin-aarch64", "blur-macos-arm64.app.tar.gz"),
        ] {
            let sandbox = tempfile::tempdir_in(&dir).unwrap();
            let bundle = sandbox.path().join("blur.app");
            let executable = bundle.join("Contents/MacOS/blur");
            let updater = app
                .updater_builder()
                .target(platform)
                .executable_path(&executable)
                .build()
                .unwrap();
            let release = updater.restore_update(manifest.clone()).unwrap().unwrap();
            assert_eq!(
                release.download_url.as_str(),
                format!("{RELEASES}/v{}/{name}", release.version)
            );
            let mut bytes = fs::read(dir.join(name)).unwrap();
            release.verify(&bytes).unwrap();
            #[cfg(target_os = "macos")]
            if platform == "darwin-aarch64" {
                assert_eq!(
                    tauri_plugin_updater::extract_path_from_executable(&executable).unwrap(),
                    bundle
                );
                fs::create_dir_all(executable.parent().unwrap()).unwrap();
                fs::write(&executable, b"old app").unwrap();
                release.install(&bytes).unwrap();
                assert!(std::process::Command::new("/usr/bin/codesign")
                    .args(["--verify", "--deep", "--strict"])
                    .arg(&bundle)
                    .status()
                    .unwrap()
                    .success());
                assert!(fs::metadata(&executable).unwrap().len() > 1_000_000);
            }
            let mut wrong_version = manifest.clone();
            wrong_version["version"] = "9999.0.1".into();
            assert!(updater
                .restore_update(wrong_version)
                .unwrap()
                .unwrap()
                .verify(&bytes)
                .is_err());
            bytes[0] ^= 1;
            assert!(release.verify(&bytes).is_err());
            let mut old_version = manifest.clone();
            old_version["version"] = "0.0.1".into();
            assert!(updater.restore_update(old_version).unwrap().is_none());
        }
    }
}

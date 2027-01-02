use dappi::{
    ArchiveLayout, AssetTarget, BinaryEntry, NativeTransport, PackageFormat, Platform, PublicKeys,
    Source, TarCompression, TargetContext, Transport, UpdateConfig, Updater, WindowsInstallKind,
    ipc,
};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

pub use dappi::{CheckResult, InstallMethod, InstalledUpdate, Release, Version};
#[cfg(unix)]
pub use dappi::{ipc::TrayUpdateRequest, waited_for_relaunch};
pub use ipc::TrayDispatch;
#[cfg(windows)]
pub use ipc::{COPYDATA_ACCEPTED, COPYDATA_BUSY, MAX_IPC_BYTES};
#[cfg(windows)]
pub const UPDATE_COPYDATA_TAG: usize = 0x454E_5155;

const MANIFEST_URL: &str = "https://enquadre.micr.dev/latest.json";
const RELEASES_URL: &str = "https://github.com/Microck/enquadre/releases";
const DOWNLOAD_PREFIX: &str = "https://github.com/Microck/enquadre/releases/download/";
const MAX_ASSET_BYTES: u64 = 64 * 1024 * 1024;
const BUNDLE: &str = "Enquadre.app";
pub const BUNDLE_ID: &str = "dev.micr.enquadre";

pub static UPDATER: LazyLock<Arc<Updater<NativeTransport>>> = LazyLock::new(|| {
    let mut config = UpdateConfig::new(
        "enquadre",
        Version::parse(env!("CARGO_PKG_VERSION")).expect("valid Cargo version"),
        Source::manifest_url(MANIFEST_URL, RELEASES_URL, [DOWNLOAD_PREFIX]),
        PublicKeys::single(env!("ENQUADRE_EMBEDDED_UPDATE_PUBKEY")),
        crate::settings::dir(),
        |ctx| target(ctx, &std::env::current_exe().ok()?),
    );
    config.macos_bundle_name = Some(BUNDLE.into());
    config.max_asset_bytes = MAX_ASSET_BYTES;
    Arc::new(Updater::new(config))
});

fn target(ctx: &TargetContext<'_>, exe: &std::path::Path) -> Option<AssetTarget> {
    // A portable copy can be renamed. Replace the running file, not a sibling with the stock name.
    let layout = |name: &str| -> Option<ArchiveLayout> {
        Some(ArchiveLayout {
            binaries: vec![BinaryEntry {
                archive_name: name.into(),
                target_name: exe.file_name()?.to_str()?.into(),
            }],
            companion_files: Vec::new(),
            top_dir: None,
        })
    };
    let version = ctx.version;
    let arch = ctx.arch.short_name();
    let (asset_name, format) = match ctx.platform {
        Platform::Windows => match ctx.windows_kind? {
            WindowsInstallKind::NsisInstaller => (
                format!("enquadre-{version}-windows-{arch}-Setup.exe"),
                PackageFormat::WindowsNsis {
                    silent_args: vec!["/S".into(), "/RELAUNCH".into()],
                },
            ),
            WindowsInstallKind::Portable => (
                format!("enquadre-{version}-windows-{arch}-portable.zip"),
                PackageFormat::ZipArchive {
                    layout: layout("Enquadre.exe")?.with_companions(["LICENSE.txt"]),
                },
            ),
        },
        Platform::MacOs => {
            let bundle = dappi::macos_app_bundle(exe)?;
            if dappi::is_app_translocated(&bundle) {
                return None;
            }
            (
                format!("enquadre-{version}-macos-{arch}.dmg"),
                PackageFormat::MacOsDmg {
                    app_bundle_name: BUNDLE.into(),
                    bundle_id: BUNDLE_ID.into(),
                },
            )
        }
        Platform::Linux => {
            let name = format!("enquadre-{version}-linux-{}", ctx.arch.linux_name());
            if ctx.install_method == InstallMethod::AppImage {
                (format!("{name}.AppImage"), PackageFormat::LinuxAppImage)
            } else {
                (
                    format!("{name}.tar.xz"),
                    PackageFormat::TarArchive {
                        compression: TarCompression::Xz,
                        layout: layout("Enquadre")?
                            .with_top_dir(name)
                            .with_companions(["LICENSE"]),
                    },
                )
            }
        }
    };
    Some(AssetTarget { asset_name, format })
}

pub fn install_method() -> InstallMethod {
    static METHOD: LazyLock<InstallMethod> = LazyLock::new(|| UPDATER.install_method());
    *METHOD
}

pub fn transport_available() -> bool {
    UPDATER.transport().is_available()
}

pub fn check_latest() -> Result<CheckResult, String> {
    let span = crate::debug::span("update.check");
    let result = UPDATER.check().map_err(|e| e.to_string());
    span.finish_with(|| format!("ok={}", result.is_ok()));
    result
}

pub fn spawn_background_check(on_update: impl Fn(Release) + Send + 'static) {
    Arc::clone(&UPDATER)
        .spawn_background_check(|| crate::settings::load().check_updates, on_update);
}

pub fn install_update(release: &Release) -> Result<InstalledUpdate, String> {
    let span = crate::debug::span("update.install");
    let result = UPDATER.install(release).map_err(|e| e.to_string());
    span.finish_with(|| format!("ok={}", result.is_ok()));
    result
}

pub fn spawn_after_exit(outcome: &dappi::InstallOutcome) -> Result<(), String> {
    dappi::spawn_after_exit(outcome, std::process::id(), "--wait-pid", &[])
        .map_err(|e| e.to_string())
}

pub fn wait_for_pid(pid: u32) {
    dappi::wait_for_pid(pid, Duration::from_secs(15));
}

pub static TRAY: LazyLock<ipc::TrayIpcConfig> = LazyLock::new(|| {
    let config = UPDATER.config();
    ipc::TrayIpcConfig {
        // Windows event names are case-sensitive. Settings waits on Local\Enquadre.Update.<id>.
        #[cfg(windows)]
        app_id: "Enquadre".into(),
        #[cfg(unix)]
        app_id: config.app_id.clone(),
        state_dir: config.state_dir.clone(),
        releases_page_url: config.source.releases_page_url(),
        allowed_download_prefixes: vec![DOWNLOAD_PREFIX.into()],
        allow_prerelease: config.allow_prerelease,
        max_asset_bytes: config.max_asset_bytes,
        #[cfg(windows)]
        win_window_class: "Enquadre.Window".into(),
        #[cfg(windows)]
        win_window_title: "Enquadre".into(),
        #[cfg(windows)]
        win_tray_mutex: r"Local\Enquadre.Tray".into(),
        #[cfg(windows)]
        win_copydata_tag: UPDATE_COPYDATA_TAG,
    }
});

pub fn request_tray_update(release: &Release) -> TrayDispatch {
    ipc::request_tray_update(&TRAY, release, Duration::from_secs(1))
}

#[cfg(windows)]
pub fn write_win_update_reply(id: &str, result: Result<(), &str>) {
    ipc::write_win_update_reply(&TRAY, id, result);
}

#[cfg(test)]
mod tests {
    use super::*;
    use dappi::{Arch, lookup_sha256};
    use std::path::Path;

    #[test]
    fn release_packages_match_the_published_layout() {
        let version = Version::parse("0.2.0").unwrap();
        let mut ctx = TargetContext {
            platform: Platform::Windows,
            arch: Arch::X64,
            version: &version,
            install_method: InstallMethod::Direct,
            windows_kind: Some(WindowsInstallKind::NsisInstaller),
        };
        let setup = target(&ctx, Path::new("Enquadre.exe")).unwrap();
        assert_eq!(setup.asset_name, "enquadre-0.2.0-windows-x64-Setup.exe");
        assert_eq!(
            setup.format,
            PackageFormat::WindowsNsis {
                silent_args: vec!["/S".into(), "/RELAUNCH".into()],
            }
        );
        ctx.windows_kind = Some(WindowsInstallKind::Portable);
        ctx.arch = Arch::Arm64;
        let portable = target(&ctx, Path::new("Capture.exe")).unwrap();
        assert_eq!(
            portable.asset_name,
            "enquadre-0.2.0-windows-arm64-portable.zip"
        );
        let PackageFormat::ZipArchive { layout } = portable.format else {
            panic!()
        };
        assert_eq!(layout.binaries[0].archive_name, "Enquadre.exe");
        assert_eq!(layout.binaries[0].target_name, "Capture.exe");

        ctx.windows_kind = None;
        ctx.platform = Platform::MacOs;
        let app = Path::new("/Applications/Enquadre.app/Contents/MacOS/Enquadre");
        assert_eq!(
            target(&ctx, app).unwrap().asset_name,
            "enquadre-0.2.0-macos-arm64.dmg"
        );
        assert!(
            target(
                &ctx,
                Path::new("/AppTranslocation/X/Enquadre.app/Contents/MacOS/Enquadre")
            )
            .is_none()
        );

        ctx.platform = Platform::Linux;
        ctx.arch = Arch::X64;
        let exe = Path::new("/opt/screenshot");
        let archive = target(&ctx, exe).unwrap();
        assert_eq!(archive.asset_name, "enquadre-0.2.0-linux-amd64.tar.xz");
        let PackageFormat::TarArchive { layout, .. } = archive.format else {
            panic!()
        };
        assert_eq!(
            layout.top_dir.as_deref(),
            Some("enquadre-0.2.0-linux-amd64")
        );
        assert_eq!(layout.binaries[0].target_name, "screenshot");
        ctx.install_method = InstallMethod::AppImage;
        assert_eq!(
            target(&ctx, exe).unwrap().asset_name,
            "enquadre-0.2.0-linux-amd64.AppImage"
        );
    }

    #[test]
    fn verifies_minisign_signed_sums_and_rejects_tampering_or_version_replay() {
        // Test-only Ed25519 minisign public key and signatures generated over the fixture below.
        const TEST_PUBKEY: &str = "RWQziiX0sWvZUbwdB26ZukvTWt5kLMhjO/fNGjBa5Vh4ZZ+9+MqBRo8P";
        const SUMS: &str = concat!(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  enquadre-0.2.0-linux-amd64.AppImage
",
            "a665a45920422f9d417e4867efdc4fb8a04a1f3fff1fa07e998e86f7f7a27ae3  enquadre-0.2.0-macos-arm64.dmg
",
            "b5bb9d8014a0f9b1d61e21e796d78dccdf1352f23cd32812f4850b878ae4944c  enquadre-0.2.0-windows-x64-Setup.exe
",
        );
        const SIG_020: &str = concat!(
            "untrusted comment: signature from minisign secret key
",
            "RUQziiX0sWvZUaOC4EtJJ7KMLVV8tj0I76tFjIjKViGW1/jWmXXfruL1h8bnC8GMaGc2zuBwsAajOSUMrpFvdMGX6Wq6hD2oJgk=
",
            "trusted comment: enquadre-release:v0.2.0
",
            "JAsTvYU7kh8ujFMSliAeKa/Cd73POqhKyQwXKnH+lOKFt/BElxwXNaOlTQaAqM0BLS1b1IcHhUD6tNSOO3lCCw==
",
        );
        const SIG_019: &str = concat!(
            "untrusted comment: signature from minisign secret key
",
            "RUQziiX0sWvZUaOC4EtJJ7KMLVV8tj0I76tFjIjKViGW1/jWmXXfruL1h8bnC8GMaGc2zuBwsAajOSUMrpFvdMGX6Wq6hD2oJgk=
",
            "trusted comment: enquadre-release:v0.1.9
",
            "E7URwvN249Z/bmvYO6ez4VV59WtxiTZeOYyWSvbZZsKdwpgzMUKgwXPU2/mRQZ1PhSXFTi0H+8+O44eRJGdkAQ==
",
        );

        let verify_signed_sums =
            |key: &str, version: &Version, sums: &str, sig: &str, name: &str| {
                dappi::verify_signed_sums(
                    &PublicKeys::single(key),
                    &UPDATER.config().signature_policy,
                    version,
                    sums,
                    sig,
                    name,
                    dappi::unix_now(),
                )
            };
        let v020 = Version::parse("0.2.0").unwrap();
        let digest = verify_signed_sums(
            TEST_PUBKEY,
            &v020,
            SUMS,
            SIG_020,
            "enquadre-0.2.0-macos-arm64.dmg",
        )
        .unwrap();
        assert_eq!(
            digest,
            "a665a45920422f9d417e4867efdc4fb8a04a1f3fff1fa07e998e86f7f7a27ae3"
        );

        // Tampered checksum content must fail Ed25519 verification.
        let tampered = SUMS.replace("a665a4", "000000");
        assert!(
            verify_signed_sums(
                TEST_PUBKEY,
                &v020,
                &tampered,
                SIG_020,
                "enquadre-0.2.0-macos-arm64.dmg"
            )
            .is_err()
        );

        // Signature from an older version must be rejected when claiming v0.2.0 (anti-rollback).
        assert!(
            verify_signed_sums(
                TEST_PUBKEY,
                &v020,
                SUMS,
                SIG_019,
                "enquadre-0.2.0-macos-arm64.dmg"
            )
            .is_err()
        );

        // Missing asset name must fail.
        assert!(
            verify_signed_sums(
                TEST_PUBKEY,
                &v020,
                SUMS,
                SIG_020,
                "enquadre-0.2.0-linux-arm64.tar.xz"
            )
            .is_err()
        );

        // Parsing latest.json with signed manifest keeps only valid download assets.
        let payload = serde_json::json!({
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/Microck/enquadre/releases/tag/v0.2.0",
            "sha256sums": SUMS,
            "sha256sums_sig": SIG_020,
            "assets": {
                "enquadre-0.2.0-macos-arm64.dmg": {
                    "url": "https://github.com/Microck/enquadre/releases/download/v0.2.0/enquadre-0.2.0-macos-arm64.dmg",
                    "size": 2_040_288
                },
                "evil.dmg": {
                    "url": "https://evil.example/evil.dmg",
                    "size": 100
                }
            }
        })
        .to_string();
        let release = dappi::parse_manifest_json(
            &payload,
            RELEASES_URL,
            &[DOWNLOAD_PREFIX.into()],
            false,
            MAX_ASSET_BYTES,
        )
        .unwrap()
        .unwrap();
        let manifest = release.manifest.expect("signed manifest parsed");
        assert_eq!(manifest.assets.len(), 1);
        assert_eq!(manifest.assets[0].name, "enquadre-0.2.0-macos-arm64.dmg");
    }

    #[test]
    fn lookup_sha256_rejects_conflicting_duplicate_entries() {
        let dup = concat!(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  foo.bin
",
            "a665a45920422f9d417e4867efdc4fb8a04a1f3fff1fa07e998e86f7f7a27ae3  foo.bin
",
        );
        assert!(lookup_sha256(dup, "foo.bin").is_err());

        let binary_mode =
            "A665A45920422F9D417E4867EFDC4FB8A04A1F3FFF1FA07E998E86F7F7A27AE3 *foo.bin
";
        assert_eq!(
            lookup_sha256(binary_mode, "foo.bin").unwrap(),
            "a665a45920422f9d417e4867efdc4fb8a04a1f3fff1fa07e998e86f7f7a27ae3"
        );
    }
}

use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;

use onyx_core::auth::{
    AccountKind, AccountState, AuthEndpoints, AuthService, AuthSession, offline_uuid_v3,
};
use onyx_core::content::{
    ContentInstallQueue, ContentInstallTarget, ContentQueueObserver, ContentQueueStatus,
    ContentQueueUpdatedEvent, ContentService, ModEnvironmentFilter, ModSearchQuery, ModSearchSort,
    ReleaseChannel,
};
use onyx_core::instance::{
    CreateInstanceInput, InstanceGroup, InstanceOverrides, InstanceRunState, InstanceService,
    MemoryOverride, UpdateInstanceInput, WindowOverride,
};
use onyx_core::java::{
    JavaArch, JavaInstallation, JavaSource, inspect_release_file, parse_java_major,
    select_compatible_java,
};
use onyx_core::launch::{
    JvmBuildContext, LaunchMode, LaunchRequest, LogLevel, LogRingBuffer, LogSanitizer,
    ResolvedLaunchProfile, StreamLogParser, anonymize_log_text, build_jvm_args,
    extract_natives_jar, maybe_write_argfile, merge_version_files, validate_custom_jvm_args,
};
use onyx_core::meta::{
    GradleSpecifier, Library, LibraryOsRule, LibraryRule, LoaderKind, MetaService, VersionFile,
    library_allowed_on_windows,
};
use onyx_core::net::{ExpectedChecksum, HashAlgorithm, NetClient};
use onyx_core::storage::{
    DataPaths, Database, GlobalSettings, PlaytimeSessionRecord, ProxyKind, SecretStore,
    UpdateSettings,
};
use onyx_core::updater::{
    UpdateMode, UpdaterService, apply_in_place_swap, cleanup_old_executable, parse_release_version,
    parse_sha256sums, should_auto_check,
};
use onyx_core::{AuthErrorKind, CoreError, OnyxCore};
use sha2::{Digest, Sha256, Sha512};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn setup_test_core() -> (TempDir, OnyxCore) {
    let dir = TempDir::new().expect("tempdir");
    let paths = DataPaths::from_root(dir.path().to_path_buf()).expect("paths");
    let core = OnyxCore::from_paths(paths).expect("core");
    (dir, core)
}

#[test]
fn settings_load_save_and_validation() {
    let (_dir, core) = setup_test_core();
    let defaults = core.get_settings().expect("defaults");
    assert_eq!(defaults.schema_version, 1);
    assert_eq!(defaults.memory.min_mb, 512);
    assert_eq!(defaults.network.max_concurrent_downloads, 6);

    let mut invalid = defaults.clone();
    invalid.memory.min_mb = 64;
    assert!(matches!(
        core.update_settings(invalid),
        Err(CoreError::Validation { .. })
    ));

    let mut invalid_proxy = defaults.clone();
    invalid_proxy.proxy.kind = ProxyKind::Http;
    invalid_proxy.proxy.host = None;
    assert!(matches!(
        core.update_settings(invalid_proxy),
        Err(CoreError::Validation { .. })
    ));

    let mut valid = defaults;
    valid.memory.max_mb = 6144;
    let updated = core.update_settings(valid).expect("save");
    assert_eq!(updated.memory.max_mb, 6144);

    // Ensure no temp files remain after atomic write.
    let entries: Vec<_> = std::fs::read_dir(core.paths.root())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert!(!entries.iter().any(|n| n.ends_with(".onyx.tmp")));
}

#[test]
fn dpapi_secret_store_encrypts_and_roundtrips() {
    let dir = TempDir::new().unwrap();
    let store = SecretStore::new(dir.path().join("secrets").join("tokens.dpapi"));
    store.set("account:abc:tokens", "super-secret-jwt-123").unwrap();

    let raw_on_disk = std::fs::read(store.path()).unwrap();
    let raw_str = String::from_utf8_lossy(&raw_on_disk);
    assert!(
        !raw_str.contains("super-secret-jwt-123"),
        "tokens must never be stored in plaintext"
    );

    assert_eq!(
        store.get("account:abc:tokens").unwrap().as_deref(),
        Some("super-secret-jwt-123")
    );
    store.remove("account:abc:tokens").unwrap();
    assert_eq!(store.get("account:abc:tokens").unwrap(), None);
}

#[test]
fn sqlite_wal_playtime_aggregation() {
    let dir = TempDir::new().unwrap();
    let db = Database::open(&dir.path().join("onyx.db")).unwrap();
    db.record_playtime(&PlaytimeSessionRecord {
        id: "s1".to_string(),
        instance_id: "inst1".to_string(),
        started_at: 100,
        ended_at: 220,
        duration_secs: 120,
    })
    .unwrap();
    db.record_playtime(&PlaytimeSessionRecord {
        id: "s2".to_string(),
        instance_id: "inst1".to_string(),
        started_at: 300,
        ended_at: 480,
        duration_secs: 180,
    })
    .unwrap();
    assert_eq!(db.total_playtime_secs("inst1").unwrap(), 300);
}

#[tokio::test]
async fn net_download_checksum_etag_and_offline_fallback() {
    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();
    let cancel = CancellationToken::new();

    let body = b"hello-onyx-binary-payload";
    let sha256 = hex::encode(Sha256::digest(body));

    Mock::given(method("GET"))
        .and(path("/file.bin"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(body.as_slice())
                .insert_header("ETag", "\"v1\""),
        )
        .expect(1)
        .mount(&server)
        .await;

    let dest = core.paths.root().join("dl").join("file.bin");
    let url = format!("{}/file.bin", server.uri());

    // Mismatched checksum must fail and leave no destination file.
    let bad_check = ExpectedChecksum {
        algorithm: HashAlgorithm::Sha256,
        hex_digest: "00".repeat(32),
    };
    let err = core
        .net
        .download_cached(&url, &dest, Some(&bad_check), false, false, &cancel, None)
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::ChecksumMismatch { .. }));
    assert!(!dest.exists());

    // Valid checksum succeeds.
    let good_check = ExpectedChecksum {
        algorithm: HashAlgorithm::Sha256,
        hex_digest: sha256,
    };
    // Mount fresh responder for second call.
    Mock::given(method("GET"))
        .and(path("/file-ok.bin"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(body.as_slice())
                .insert_header("ETag", "\"v2\""),
        )
        .mount(&server)
        .await;
    let url_ok = format!("{}/file-ok.bin", server.uri());
    core.net
        .download_cached(&url_ok, &dest, Some(&good_check), false, false, &cancel, None)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);

    // Conditional 304 Not Modified preserves local file.
    Mock::given(method("GET"))
        .and(path("/etag.bin"))
        .and(header("if-none-match", "\"v2\""))
        .respond_with(ResponseTemplate::new(304))
        .mount(&server)
        .await;
    let etag_dest = core.paths.root().join("dl").join("etag.bin");
    std::fs::write(&etag_dest, body).unwrap();
    core.db
        .upsert_http_cache(&onyx_core::storage::HttpCacheEntry {
            url: format!("{}/etag.bin", server.uri()),
            etag: Some("\"v2\"".to_string()),
            last_modified: None,
            sha256: None,
            path: etag_dest.to_string_lossy().to_string(),
            expires_at: Some(0), // stale
            eternal: false,
        })
        .unwrap();
    core.net
        .download_cached(
            &format!("{}/etag.bin", server.uri()),
            &etag_dest,
            None,
            false,
            false,
            &cancel,
            None,
        )
        .await
        .unwrap();
    assert_eq!(std::fs::read(&etag_dest).unwrap(), body);

    // Offline fallback on 500 when local file exists.
    Mock::given(method("GET"))
        .and(path("/broken.bin"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let fb_dest = core.paths.root().join("dl").join("broken.bin");
    std::fs::write(&fb_dest, b"cached-ok").unwrap();
    core.net
        .download_cached(
            &format!("{}/broken.bin", server.uri()),
            &fb_dest,
            None,
            false,
            true,
            &cancel,
            None,
        )
        .await
        .unwrap();
}

#[test]
fn offline_account_uuid_and_crud() {
    let (_dir, core) = setup_test_core();
    // Known deterministic Java UUID.nameUUIDFromBytes("OfflinePlayer:Notch")
    assert_eq!(offline_uuid_v3("Notch"), "b50ad385829d3141a2167e7d7539ba7f");

    assert!(matches!(
        core.auth.add_offline_account(""),
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        core.auth.add_offline_account("bad name!"),
        Err(CoreError::Validation { .. })
    ));

    let a1 = core.auth.add_offline_account("Steve").unwrap();
    assert_eq!(a1.kind, AccountKind::Offline);
    assert!(a1.active);

    let a2 = core.auth.add_offline_account("Alex").unwrap();
    assert!(!a2.active);

    let active = core.auth.set_active_account(&a2.id).unwrap();
    assert!(active.active);

    core.auth.remove_account(&a2.id).unwrap();
    let remaining = core.auth.list_accounts().unwrap();
    assert_eq!(remaining.len(), 1);
    assert!(remaining[0].active);
}

#[tokio::test]
async fn msa_device_code_full_chain_and_xerr() {
    let server = MockServer::start().await;
    let dir = TempDir::new().unwrap();
    let paths = DataPaths::from_root(dir.path().to_path_buf()).unwrap();
    let db = Database::open(&paths.database_file()).unwrap();
    let secrets = SecretStore::new(paths.secrets_file());
    let settings = GlobalSettings::default();
    let net = NetClient::new(&settings.network, &settings.proxy, None, db).unwrap();

    let endpoints = AuthEndpoints {
        msa_authorize_url: format!("{}/authorize", server.uri()),
        msa_token_url: format!("{}/token", server.uri()),
        msa_device_code_url: format!("{}/devicecode", server.uri()),
        xbox_user_auth_url: format!("{}/xbl", server.uri()),
        xbox_xsts_auth_url: format!("{}/xsts", server.uri()),
        mc_launcher_login_url: format!("{}/mc_login", server.uri()),
        mc_entitlements_url: format!("{}/entitlements", server.uri()),
        mc_profile_url: format!("{}/profile", server.uri()),
        ..AuthEndpoints::default()
    };
    let auth = AuthService::with_endpoints(
        paths.clone(),
        secrets.clone(),
        net,
        "test-client-id".to_string(),
        endpoints,
    );

    Mock::given(method("POST"))
        .and(path("/devicecode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "device_code": "dev123",
            "user_code": "ABCD-1234",
            "verification_uri": "https://microsoft.com/link",
            "expires_in": 300,
            "interval": 1
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "msa-access-tok",
            "refresh_token": "msa-refresh-tok"
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/xbl"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "Token": "xbl-tok",
            "DisplayClaims": { "xui": [{ "uhs": "userhash123" }] }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/xsts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "Token": "xsts-tok",
            "DisplayClaims": { "xui": [{ "uhs": "userhash123" }] }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/mc_login"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "mc-jwt-secret",
            "expires_in": 86400
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/entitlements"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "items": [{ "name": "product_minecraft" }, { "name": "game_minecraft" }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/skin.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"PNGDATA".as_slice()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/profile"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "0123456789abcdef0123456789abcdef",
            "name": "OnyxPlayer",
            "skins": [{
                "state": "ACTIVE",
                "url": format!("{}/skin.png", server.uri()),
                "variant": "SLIM"
            }]
        })))
        .mount(&server)
        .await;

    let cancel = CancellationToken::new();
    let mut got_code = false;
    let account = auth
        .login_msa_device_code(
            |c| {
                assert_eq!(c.user_code, "ABCD-1234");
                got_code = true;
            },
            &cancel,
        )
        .await
        .unwrap();

    assert!(got_code);
    assert_eq!(account.username, "OnyxPlayer");
    assert_eq!(account.state, AccountState::Online);
    assert!(account.owns_minecraft);
    assert!(account.skin_path.as_deref().unwrap().ends_with(".png"));

    // Confirm tokens are NOT in accounts.json.
    let accounts_json = std::fs::read_to_string(paths.accounts_file()).unwrap();
    assert!(!accounts_json.contains("mc-jwt-secret"));
    assert!(!accounts_json.contains("msa-refresh-tok"));

    // Confirm session resolves with real token.
    let session = auth
        .resolve_session(Some(&account.id), false, false)
        .unwrap();
    assert_eq!(session.access_token, "mc-jwt-secret");

    // Test XErr 2148916233 handling on a fresh mock server.
    let err_server = MockServer::start().await;
    let err_endpoints = AuthEndpoints {
        msa_authorize_url: format!("{}/authorize", err_server.uri()),
        msa_token_url: format!("{}/token", err_server.uri()),
        msa_device_code_url: format!("{}/devicecode", err_server.uri()),
        xbox_user_auth_url: format!("{}/xbl", err_server.uri()),
        xbox_xsts_auth_url: format!("{}/xsts", err_server.uri()),
        mc_launcher_login_url: format!("{}/mc_login", err_server.uri()),
        mc_entitlements_url: format!("{}/entitlements", err_server.uri()),
        mc_profile_url: format!("{}/profile", err_server.uri()),
        ..AuthEndpoints::default()
    };
    let err_net = NetClient::new(
        &settings.network,
        &settings.proxy,
        None,
        Database::open(&paths.database_file()).unwrap(),
    )
    .unwrap();
    let err_auth = AuthService::with_endpoints(
        paths,
        secrets,
        err_net,
        "test-client-id".to_string(),
        err_endpoints,
    );

    Mock::given(method("POST"))
        .and(path("/devicecode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "device_code": "d2",
            "user_code": "XERR-0001",
            "verification_uri": "https://microsoft.com/link",
            "expires_in": 300,
            "interval": 1
        })))
        .mount(&err_server)
        .await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "tok",
            "refresh_token": "ref"
        })))
        .mount(&err_server)
        .await;
    Mock::given(method("POST"))
        .and(path("/xbl"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "Token": "xbl",
            "DisplayClaims": { "xui": [{ "uhs": "u1" }] }
        })))
        .mount(&err_server)
        .await;
    Mock::given(method("POST"))
        .and(path("/xsts"))
        .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
            "XErr": 2148916233i64
        })))
        .mount(&err_server)
        .await;

    let xerr = err_auth
        .login_msa_device_code(|_| {}, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(
        xerr,
        CoreError::Auth {
            kind: AuthErrorKind::XErr { code: 2148916233 },
            ..
        }
    ));
}

#[tokio::test]
async fn meta_gradle_rules_and_component_resolution() {
    let spec = GradleSpecifier::parse("org.lwjgl:lwjgl-glfw:3.3.3:natives-windows@jar").unwrap();
    assert_eq!(
        spec.relative_path(),
        "org/lwjgl/lwjgl-glfw/3.3.3/lwjgl-glfw-3.3.3-natives-windows.jar"
    );
    assert!(GradleSpecifier::parse("invalid").is_err());

    let rules = vec![
        LibraryRule {
            action: "allow".to_string(),
            os: Some(LibraryOsRule {
                name: Some("windows".to_string()),
            }),
        },
        LibraryRule {
            action: "disallow".to_string(),
            os: Some(LibraryOsRule {
                name: Some("windows-x86".to_string()),
            }),
        },
    ];
    assert!(library_allowed_on_windows(&rules, "x64"));
    assert!(!library_allowed_on_windows(&rules, "x86"));

    // End-to-end Meta SHA-256 cascade + topological order against wiremock.
    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();
    let meta = MetaService::with_base_url(core.paths.clone(), core.net.clone(), server.uri());

    let lwjgl_ver_json = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "uid": "org.lwjgl3",
        "name": "LWJGL 3",
        "version": "3.3.3"
    }))
    .unwrap();
    let lwjgl_ver_sha = hex::encode(Sha256::digest(&lwjgl_ver_json));

    let lwjgl_idx_json = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "uid": "org.lwjgl3",
        "name": "LWJGL 3",
        "versions": [{ "version": "3.3.3", "recommended": true, "sha256": lwjgl_ver_sha }]
    }))
    .unwrap();
    let lwjgl_idx_sha = hex::encode(Sha256::digest(&lwjgl_idx_json));

    let mc_ver_json = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "uid": "net.minecraft",
        "name": "Minecraft",
        "version": "1.21.4",
        "type": "release",
        "mainClass": "net.minecraft.client.main.Main",
        "compatibleJavaMajors": [21],
        "requires": [{ "uid": "org.lwjgl3", "suggests": "3.3.3" }]
    }))
    .unwrap();
    let mc_ver_sha = hex::encode(Sha256::digest(&mc_ver_json));

    let mc_idx_json = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "uid": "net.minecraft",
        "name": "Minecraft",
        "versions": [
            { "version": "1.21.4", "type": "release", "releaseTime": "2024-12-03T00:00:00Z", "recommended": true, "sha256": mc_ver_sha },
            { "version": "24w45a", "type": "snapshot", "releaseTime": "2024-11-06T00:00:00Z", "recommended": false, "sha256": "abc" }
        ]
    }))
    .unwrap();
    let mc_idx_sha = hex::encode(Sha256::digest(&mc_idx_json));

    let root_json = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "packages": [
            { "uid": "net.minecraft", "name": "Minecraft", "sha256": mc_idx_sha },
            { "uid": "org.lwjgl3", "name": "LWJGL 3", "sha256": lwjgl_idx_sha }
        ]
    }))
    .unwrap();

    for (p, body) in [
        ("/index.json", root_json),
        ("/net.minecraft/index.json", mc_idx_json),
        ("/net.minecraft/1.21.4.json", mc_ver_json),
        ("/org.lwjgl3/index.json", lwjgl_idx_json),
        ("/org.lwjgl3/3.3.3.json", lwjgl_ver_json),
    ] {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .mount(&server)
            .await;
    }

    let cancel = CancellationToken::new();
    let releases = meta.list_minecraft_versions(false, &cancel).await.unwrap();
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].id, "1.21.4");

    let all = meta.list_minecraft_versions(true, &cancel).await.unwrap();
    assert_eq!(all.len(), 2);

    let components = meta
        .resolve_components("1.21.4", LoaderKind::Vanilla, None, &cancel)
        .await
        .unwrap();
    assert_eq!(components.len(), 2);
    assert_eq!(components[0].uid, "org.lwjgl3");
    assert_eq!(components[1].uid, "net.minecraft");
}

#[test]
fn java_version_parsing_release_fast_path_and_selection() {
    assert_eq!(parse_java_major("1.8.0_402"), Some(8));
    assert_eq!(parse_java_major("17.0.10"), Some(17));
    assert_eq!(parse_java_major("21"), Some(21));

    let dir = TempDir::new().unwrap();
    let bin_dir = dir.path().join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let javaw = bin_dir.join("javaw.exe");
    std::fs::write(&javaw, b"stub").unwrap();
    std::fs::write(
        dir.path().join("release"),
        "JAVA_VERSION=\"21.0.5\"\nIMPLEMENTOR=\"Eclipse Adoptium\"\nOS_ARCH=\"amd64\"\n",
    )
    .unwrap();

    let fast = inspect_release_file(&javaw, JavaSource::Managed).expect("fast path");
    assert_eq!(fast.major, 21);
    assert_eq!(fast.vendor, "Eclipse Adoptium");
    assert_eq!(fast.arch, JavaArch::X64);

    let j8 = JavaInstallation {
        path: "C:\\java8\\bin\\javaw.exe".to_string(),
        version: "1.8.0_402".to_string(),
        major: 8,
        vendor: "Temurin".to_string(),
        arch: JavaArch::X64,
        source: JavaSource::Registry,
        is_valid: true,
    };
    let chosen = select_compatible_java(&[j8.clone(), fast.clone()], &[21], &Default::default(), None);
    assert_eq!(chosen.unwrap().major, 21);
}

#[test]
fn instance_crud_inheritance_and_groups() {
    let (_dir, core) = setup_test_core();
    let group = core
        .instances
        .upsert_group(InstanceGroup {
            id: String::new(),
            name: "Modded".to_string(),
            collapsed: false,
            order: 0,
        })
        .unwrap();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "Fabric 1.21".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: Some(group.id.clone()),
            notes: Some("Main survival".to_string()),
        })
        .unwrap();

    let global = core.get_settings().unwrap();
    assert_eq!(inst.effective_memory(&global).max_mb, global.memory.max_mb);

    let updated = core
        .instances
        .update(
            &inst.id,
            UpdateInstanceInput {
                overrides: Some(InstanceOverrides {
                    memory: Some(MemoryOverride {
                        min_mb: 1024,
                        max_mb: 8192,
                    }),
                    window: Some(WindowOverride {
                        width: 1280,
                        height: 720,
                        maximized: false,
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.effective_memory(&global).max_mb, 8192);
    assert_eq!(updated.effective_window(&global).width, 1280);

    // Deleting group unassigns instance group_id.
    core.instances.delete_group(&group.id).unwrap();
    assert_eq!(core.instances.get(&inst.id).unwrap().group_id, None);

    // Deleting a running instance is rejected with Conflict.
    core.instances
        .set_run_state(&inst.id, InstanceRunState::Running);
    assert!(matches!(
        core.instances.delete(&inst.id, false),
        Err(CoreError::Conflict { .. })
    ));
    core.instances
        .set_run_state(&inst.id, InstanceRunState::Idle);
    core.instances.delete(&inst.id, false).unwrap();
    assert!(core.instances.list().unwrap().is_empty());
}

#[test]
fn launch_jvm_builder_argfile_natives_and_logs() {
    assert!(validate_custom_jvm_args(&["-XX:+UseG1GC".to_string()]).is_ok());
    assert!(validate_custom_jvm_args(&["-Xmx4G".to_string()]).is_err());

    let dir = TempDir::new().unwrap();
    let (_core_dir, core) = setup_test_core();
    let settings = core.get_settings().unwrap();
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "Vanilla".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Vanilla,
            loader_version: None,
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let profile = ResolvedLaunchProfile {
        main_class: "net.minecraft.client.main.Main".to_string(),
        minecraft_arguments: "--username ${auth_player_name} --version ${version_name}".to_string(),
        addn_jvm_args: vec!["-DlibraryDirectory=${library_directory}".to_string()],
        tweakers: vec![],
        traits: HashSet::from(["feature:is_quick_play_multiplayer".to_string()]),
        compatible_java_majors: vec![21],
        main_jar: None,
        libraries: vec![],
        maven_files: vec![],
        asset_index: None,
        version_type: "release".to_string(),
    };
    let java = JavaInstallation {
        path: "C:\\java21\\bin\\javaw.exe".to_string(),
        version: "21.0.2".to_string(),
        major: 21,
        vendor: "Adoptium".to_string(),
        arch: JavaArch::X64,
        source: JavaSource::Managed,
        is_valid: true,
    };
    let session = AuthSession {
        player_name: "Steve".to_string(),
        uuid: "1234".to_string(),
        access_token: "secret-tok".to_string(),
        user_type: "msa".to_string(),
        session: "token:secret-tok:1234".to_string(),
    };
    let req = LaunchRequest {
        instance_id: inst.id.clone(),
        account_id: None,
        mode: LaunchMode::Demo,
        quick_play_server: Some("play.example.com:25565".to_string()),
        quick_play_world: None,
        ignore_low_mem_warning: None,
        enforce_low_mem_check: None,
    };
    let cp = vec![PathBuf::from("C:\\libs\\a.jar")];
    let args = build_jvm_args(&JvmBuildContext {
        instance: &inst,
        settings: &settings,
        profile: &profile,
        java: &java,
        session: &session,
        request: &req,
        game_root: dir.path(),
        natives_dir: dir.path(),
        libraries_dir: dir.path(),
        assets_root: dir.path(),
        game_assets_dir: dir.path(),
        classpath_entries: &cp,
    })
    .unwrap();

    assert!(args.contains(&"-Dminecraft.launcher.brand=Onyx".to_string()));
    assert!(args.contains(&"--demo".to_string()));
    assert!(args.contains(&"--quickPlayMultiplayer".to_string()));
    assert!(args.contains(&"play.example.com:25565".to_string()));

    // @argfile generation for Java 9+ when args exceed 16 KB.
    let huge_args: Vec<String> = (0..600).map(|i| format!("-Dprop{i}=very-long-value-0123456789")).collect();
    let argfile = dir.path().join("args.txt");
    let (java9_args, created) = maybe_write_argfile(&huge_args, 21, &argfile).unwrap();
    assert!(created.is_some());
    assert!(java9_args[0].starts_with('@'));
    let (java8_args, created8) = maybe_write_argfile(&huge_args, 8, &argfile).unwrap();
    assert!(created8.is_none());
    assert_eq!(java8_args.len(), huge_args.len());

    // Natives extraction skips META-INF/ and excludes.
    let jar_path = dir.path().join("natives.jar");
    {
        let file = std::fs::File::create(&jar_path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("META-INF/MANIFEST.MF", opts).unwrap();
        zip.write_all(b"manifest").unwrap();
        zip.start_file("glfw.dll", opts).unwrap();
        zip.write_all(b"DLLBYTES").unwrap();
        zip.finish().unwrap();
    }
    let natives_out = dir.path().join("natives_out");
    extract_natives_jar(&jar_path, &natives_out, &[]).unwrap();
    assert!(natives_out.join("glfw.dll").is_file());
    assert!(!natives_out.join("META-INF").exists());

    // Log4j XML + plain-text parsing + sanitization + anonymization.
    let mut parser = StreamLogParser::new(LogLevel::Info);
    let xml = r#"<log4j:Event logger="net.minecraft" level="WARN" thread="Render thread"><log4j:Message><![CDATA[Low FPS]]></log4j:Message></log4j:Event>"#;
    let parsed = parser.feed_line(xml).unwrap();
    assert_eq!(parsed.0, LogLevel::Warn);
    assert_eq!(parsed.1.as_deref(), Some("Render thread"));
    assert_eq!(parsed.3, "Low FPS");

    let sanitizer = LogSanitizer::new("token:abc:uid", "abc", "uid-999");
    let clean = sanitizer.redact("Logging in with token:abc:uid and uid-999");
    assert_eq!(clean, "Logging in with <SESSION ID> and <PROFILE ID>");

    let anon = anonymize_log_text(r#"Path C:\Users\Daniel\AppData (Session ID is xyz) new refresh token: "secret""#);
    assert!(anon.contains(r"C:\Users\<USER>\AppData"));
    assert!(anon.contains("(Session ID is <SESSION ID>)"));
    assert!(!anon.contains("secret"));

    let mut ring = LogRingBuffer::new(2);
    ring.push(LogLevel::Info, None, None, "one".to_string());
    ring.push(LogLevel::Info, None, None, "two".to_string());
    ring.push(LogLevel::Error, None, None, "three".to_string());
    let recent = ring.recent(10);
    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0].message, "two");
    assert_eq!(recent[1].message, "three");
}

#[tokio::test]
async fn modrinth_search_install_toggle_and_remove() {
    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "Modded".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        InstanceService::new(core.paths.clone(), core.db.clone()),
        server.uri(),
    );

    let jar_bytes = b"fake-sodium-jar-contents";
    let sha512 = hex::encode(Sha512::digest(jar_bytes));

    Mock::given(method("GET"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "hits": [{
                "project_id": "AANobbMI",
                "slug": "sodium",
                "title": "Sodium",
                "description": "Fast renderer",
                "icon_url": null,
                "author": "jellysquid3",
                "downloads": 50000000,
                "categories": ["optimization"]
            }],
            "total_hits": 1,
            "offset": 0,
            "limit": 25
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/version/ver1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver1",
            "project_id": "AANobbMI",
            "name": "Sodium 0.6.0",
            "version_number": "0.6.0",
            "version_type": "release",
            "date_published": "2025-01-01T00:00:00Z",
            "files": [{
                "url": format!("{}/cdn/sodium-0.6.0.jar", server.uri()),
                "filename": "sodium-0.6.0.jar",
                "primary": true,
                "size": jar_bytes.len(),
                "hashes": { "sha512": sha512 }
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/project/AANobbMI"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "title": "Sodium"
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/sodium-0.6.0.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(jar_bytes.as_slice()))
        .mount(&server)
        .await;

    let cancel = CancellationToken::new();
    let search = content
        .search_mods(
            ModSearchQuery {
                query: "sodium".to_string(),
                minecraft_version: "1.21.4".to_string(),
                loader: LoaderKind::Fabric,
                offset: 0,
                limit: 25,
                sort: ModSearchSort::Relevance,
                categories: vec![],
                environment: None,
                open_source_only: false,
                kind: Default::default(),
                shader_loader: None,
            },
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(search.hits.len(), 1);
    assert_eq!(search.hits[0].title, "Sodium");

    let installed = content
        .install_mod(&inst.id, "ver1", "t1", |_| {}, &cancel)
        .await
        .unwrap();
    assert_eq!(installed.file_name, "sodium-0.6.0.jar");
    assert!(installed.enabled);

    let mods_dir = core.paths.instance_game_root(&inst.id).join("mods");
    assert!(mods_dir.join("sodium-0.6.0.jar").is_file());
    // Ensure zero .pw.toml sidecars inside minecraft/mods/
    assert!(!mods_dir.join(".index").exists());

    // Toggle off -> renames to .disabled
    let disabled = content
        .toggle_mod(&inst.id, &installed.id, false)
        .unwrap();
    assert!(!disabled.enabled);
    assert!(mods_dir.join("sodium-0.6.0.jar.disabled").is_file());
    assert!(!mods_dir.join("sodium-0.6.0.jar").exists());

    // Toggle back on
    let reenabled = content.toggle_mod(&inst.id, &installed.id, true).unwrap();
    assert!(reenabled.enabled);
    assert!(mods_dir.join("sodium-0.6.0.jar").is_file());

    // Remove deletes file and SQLite record
    content.remove_mod(&inst.id, &installed.id).unwrap();
    assert!(!mods_dir.join("sodium-0.6.0.jar").exists());
    assert!(content.list_installed_mods(&inst.id).unwrap().is_empty());
}

#[tokio::test]
async fn updater_check_download_sha256_and_running_instance_guard() {
    assert_eq!(
        parse_release_version("v0.2.0").unwrap().to_string(),
        "0.2.0"
    );
    assert!(parse_release_version("not-a-semver").is_none());

    let installer_bytes = b"fake-nsis-installer-payload-v0.2.0";
    let installer_sha = hex::encode(Sha256::digest(installer_bytes));
    let sums_txt = format!("{installer_sha}  Onyx Launcher_0.2.0_x64-setup.exe\n");
    assert_eq!(
        parse_sha256sums(&sums_txt, "Onyx Launcher_0.2.0_x64-setup.exe").as_deref(),
        Some(installer_sha.as_str())
    );

    let now = chrono::Utc::now();
    assert!(should_auto_check(&UpdateSettings::default(), now));
    assert!(!should_auto_check(
        &UpdateSettings {
            auto_check: true,
            check_interval_hours: 24,
            include_prerelease: false,
            skipped_version: None,
            last_checked_at_utc: Some(now.to_rfc3339()),
        },
        now
    ));

    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();

    Mock::given(method("GET"))
        .and(path("/repos/Cl0udShifter/Onyx-Launcher/releases"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("ETag", "\"rel-v1\"")
                .set_body_json(serde_json::json!([
                    {
                        "tag_name": "v0.3.0-beta.1",
                        "name": "v0.3.0 Beta 1",
                        "body": "Beta notes",
                        "draft": false,
                        "prerelease": true,
                        "published_at": "2026-12-01T12:00:00Z",
                        "html_url": "https://github.com/Cl0udShifter/Onyx-Launcher/releases/tag/v0.3.0-beta.1",
                        "assets": [{
                            "name": "Onyx Launcher_0.3.0-beta.1_x64-setup.exe",
                            "browser_download_url": format!("{}/dl/beta.exe", server.uri()),
                            "size": 100
                        }]
                    },
                    {
                        "tag_name": "v0.2.0",
                        "name": "Onyx Launcher 0.2.0",
                        "body": "Stable release notes",
                        "draft": false,
                        "prerelease": false,
                        "published_at": "2026-11-29T12:00:00Z",
                        "html_url": "https://github.com/Cl0udShifter/Onyx-Launcher/releases/tag/v0.2.0",
                        "assets": [
                            {
                                "name": "Onyx Launcher_0.2.0_x64-setup.exe",
                                "browser_download_url": format!("{}/dl/setup.exe", server.uri()),
                                "size": installer_bytes.len()
                            },
                            {
                                "name": "SHA256SUMS.txt",
                                "browser_download_url": format!("{}/dl/SHA256SUMS.txt", server.uri()),
                                "size": sums_txt.len()
                            }
                        ]
                    },
                    {
                        "tag_name": "v0.9.0",
                        "name": "Draft",
                        "draft": true,
                        "prerelease": false,
                        "assets": []
                    }
                ])),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/dl/SHA256SUMS.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_string(sums_txt))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/dl/setup.exe"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(installer_bytes.as_slice()))
        .mount(&server)
        .await;

    let updater = UpdaterService::with_config(
        core.paths.clone(),
        core.net.clone(),
        core.instances.clone(),
        server.uri(),
        "Cl0udShifter/Onyx-Launcher".to_string(),
        "0.1.0".to_string(),
    );

    let cancel = CancellationToken::new();

    // Stable channel ignores prerelease and draft, picks v0.2.0 with SHA-256.
    let check = updater
        .check_for_updates(false, None, &cancel)
        .await
        .unwrap();
    assert!(check.update_available);
    assert!(!check.skipped);
    let release = check.release.expect("release");
    assert_eq!(release.version, "0.2.0");
    assert_eq!(release.sha256.as_deref(), Some(installer_sha.as_str()));

    // Skipped version flag is reported accurately.
    let skipped_check = updater
        .check_for_updates(false, Some("0.2.0"), &cancel)
        .await
        .unwrap();
    assert!(skipped_check.skipped);

    // Prerelease channel picks v0.3.0-beta.1.
    let pre_check = updater
        .check_for_updates(true, None, &cancel)
        .await
        .unwrap();
    assert_eq!(pre_check.release.unwrap().version, "0.3.0-beta.1");

    // Download verifies SHA-256 and works even while an instance is running.
    core.instances
        .set_run_state("inst-running", InstanceRunState::Running);
    let mut progress_events = 0usize;
    let downloaded = updater
        .download_update(
            &release,
            "upd-1",
            |_| {
                progress_events += 1;
            },
            &cancel,
        )
        .await
        .unwrap();
    assert!(downloaded.sha256_verified);
    assert!(progress_events >= 2);
    assert!(PathBuf::from(&downloaded.installer_path).is_file());

    // Installing while a Minecraft instance is running fails with Conflict.
    let conflict = updater
        .launch_installer(&downloaded.installer_path)
        .unwrap_err();
    assert!(matches!(conflict, CoreError::Conflict { .. }));

    // Installing an arbitrary path outside updates_dir fails with Validation.
    core.instances
        .set_run_state("inst-running", InstanceRunState::Idle);
    let outside = core.paths.root().join("outside.exe");
    std::fs::write(&outside, b"nope").unwrap();
    let invalid = updater
        .launch_installer(&outside.to_string_lossy())
        .unwrap_err();
    assert!(matches!(invalid, CoreError::Validation { .. }));
}

#[tokio::test]
async fn meta_fabric_resolves_intermediary_matching_minecraft_version() {
    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();
    let meta = MetaService::with_base_url(core.paths.clone(), core.net.clone(), server.uri());

    let mc_ver_json = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "uid": "net.minecraft",
        "name": "Minecraft",
        "version": "26.3",
        "type": "release",
        "mainClass": "net.minecraft.client.main.Main",
        "compatibleJavaMajors": [21]
    }))
    .unwrap();
    let mc_ver_sha = hex::encode(Sha256::digest(&mc_ver_json));

    let mc_idx_json = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "uid": "net.minecraft",
        "name": "Minecraft",
        "versions": [
            { "version": "26.4-pre-2", "type": "snapshot", "sha256": "unused" },
            { "version": "26.3", "type": "release", "recommended": true, "sha256": mc_ver_sha }
        ]
    }))
    .unwrap();
    let mc_idx_sha = hex::encode(Sha256::digest(&mc_idx_json));

    let inter_26_3_json = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "uid": "net.fabricmc.intermediary",
        "name": "Intermediary Mappings",
        "version": "26.3",
        "requires": [{ "uid": "net.minecraft", "equals": "26.3" }]
    }))
    .unwrap();
    let inter_26_3_sha = hex::encode(Sha256::digest(&inter_26_3_json));

    // Newer snapshot 26.4-pre-2 appears FIRST in intermediary index, reproducing the real Prism Meta layout.
    let inter_idx_json = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "uid": "net.fabricmc.intermediary",
        "name": "Intermediary Mappings",
        "versions": [
            {
                "version": "26.4-pre-2",
                "sha256": "unused",
                "requires": [{ "uid": "net.minecraft", "equals": "26.4-pre-2" }]
            },
            {
                "version": "26.3",
                "sha256": inter_26_3_sha,
                "requires": [{ "uid": "net.minecraft", "equals": "26.3" }]
            }
        ]
    }))
    .unwrap();
    let inter_idx_sha = hex::encode(Sha256::digest(&inter_idx_json));

    // Fabric Loader requires intermediary without equals/suggests.
    let fabric_ver_json = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "uid": "net.fabricmc.fabric-loader",
        "name": "Fabric Loader",
        "version": "0.16.10",
        "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
        "requires": [{ "uid": "net.fabricmc.intermediary" }]
    }))
    .unwrap();
    let fabric_ver_sha = hex::encode(Sha256::digest(&fabric_ver_json));

    let fabric_idx_json = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "uid": "net.fabricmc.fabric-loader",
        "name": "Fabric Loader",
        "versions": [
            { "version": "0.16.10", "recommended": true, "sha256": fabric_ver_sha }
        ]
    }))
    .unwrap();
    let fabric_idx_sha = hex::encode(Sha256::digest(&fabric_idx_json));

    let root_json = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "packages": [
            { "uid": "net.minecraft", "name": "Minecraft", "sha256": mc_idx_sha },
            { "uid": "net.fabricmc.intermediary", "name": "Intermediary", "sha256": inter_idx_sha },
            { "uid": "net.fabricmc.fabric-loader", "name": "Fabric Loader", "sha256": fabric_idx_sha }
        ]
    }))
    .unwrap();

    for (p, body) in [
        ("/index.json", root_json),
        ("/net.minecraft/index.json", mc_idx_json),
        ("/net.minecraft/26.3.json", mc_ver_json),
        ("/net.fabricmc.intermediary/index.json", inter_idx_json),
        ("/net.fabricmc.intermediary/26.3.json", inter_26_3_json),
        ("/net.fabricmc.fabric-loader/index.json", fabric_idx_json),
        ("/net.fabricmc.fabric-loader/0.16.10.json", fabric_ver_json),
    ] {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .mount(&server)
            .await;
    }

    let cancel = CancellationToken::new();
    let components = meta
        .resolve_components("26.3", LoaderKind::Fabric, Some("0.16.10"), &cancel)
        .await
        .unwrap();

    let pairs: Vec<(&str, &str)> = components
        .iter()
        .map(|c| (c.uid.as_str(), c.version.as_str()))
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("net.minecraft", "26.3"),
            ("net.fabricmc.intermediary", "26.3"),
            ("net.fabricmc.fabric-loader", "0.16.10"),
        ]
    );
}

#[tokio::test]
async fn meta_package_index_revalidates_stale_root_index_before_checksum() {
    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();
    let meta = MetaService::with_base_url(core.paths.clone(), core.net.clone(), server.uri());
    let cancel = CancellationToken::new();

    // v1 index cached locally with a 7-day TTL.
    let forge_v1 = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "uid": "net.minecraftforge",
        "name": "Forge",
        "versions": [{ "version": "47.2.0", "recommended": true, "sha256": "aaa" }]
    }))
    .unwrap();
    let forge_v1_sha = hex::encode(Sha256::digest(&forge_v1));
    let root_v1 = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "packages": [{ "uid": "net.minecraftforge", "name": "Forge", "sha256": forge_v1_sha }]
    }))
    .unwrap();

    Mock::given(method("GET"))
        .and(path("/index.json"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(root_v1))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/net.minecraftforge/index.json"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(forge_v1))
        .mount(&server)
        .await;

    let initial = meta
        .fetch_package_index("net.minecraftforge", &cancel)
        .await
        .unwrap();
    assert_eq!(initial.versions[0].version, "47.2.0");

    // Upstream updates both root index and Forge package index before TTL expires.
    server.reset().await;
    let forge_v2 = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "uid": "net.minecraftforge",
        "name": "Forge",
        "versions": [
            { "version": "47.3.0", "recommended": true, "sha256": "bbb" },
            { "version": "47.2.0", "recommended": false, "sha256": "aaa" }
        ]
    }))
    .unwrap();
    let forge_v2_sha = hex::encode(Sha256::digest(&forge_v2));
    let root_v2 = serde_json::to_vec(&serde_json::json!({
        "formatVersion": 1,
        "packages": [{ "uid": "net.minecraftforge", "name": "Forge", "sha256": forge_v2_sha }]
    }))
    .unwrap();

    Mock::given(method("GET"))
        .and(path("/index.json"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(root_v2))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/net.minecraftforge/index.json"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(forge_v2))
        .mount(&server)
        .await;

    // Must revalidate root index instead of comparing v2 Forge index against cached v1 SHA-256.
    let updated = meta
        .fetch_package_index("net.minecraftforge", &cancel)
        .await
        .expect("fetch_package_index should revalidate stale root index");
    assert_eq!(updated.versions[0].version, "47.3.0");
}

#[test]
fn merge_version_files_preserves_windows_jna_when_macos_entry_follows() {
    let win_jna = Library {
        name: "net.java.dev.jna:jna:5.12.1".to_string(),
        downloads: None,
        natives: Default::default(),
        rules: vec![
            LibraryRule {
                action: "allow".to_string(),
                os: None,
            },
            LibraryRule {
                action: "disallow".to_string(),
                os: Some(LibraryOsRule {
                    name: Some("osx".to_string()),
                }),
            },
            LibraryRule {
                action: "disallow".to_string(),
                os: Some(LibraryOsRule {
                    name: Some("osx-arm64".to_string()),
                }),
            },
        ],
        url: None,
        extract: None,
        mmc_hint: None,
        mmc_absolute_url: None,
    };
    let mac_jna = Library {
        name: "net.java.dev.jna:jna:5.13.0".to_string(),
        downloads: None,
        natives: Default::default(),
        rules: vec![
            LibraryRule {
                action: "allow".to_string(),
                os: Some(LibraryOsRule {
                    name: Some("osx".to_string()),
                }),
            },
            LibraryRule {
                action: "allow".to_string(),
                os: Some(LibraryOsRule {
                    name: Some("osx-arm64".to_string()),
                }),
            },
        ],
        url: None,
        extract: None,
        mmc_hint: None,
        mmc_absolute_url: None,
    };

    let mc_vf = VersionFile {
        format_version: 1,
        uid: "net.minecraft".to_string(),
        name: "Minecraft".to_string(),
        version: "1.20.1".to_string(),
        release_type: "release".to_string(),
        main_class: Some("net.minecraft.client.main.Main".to_string()),
        minecraft_arguments: None,
        compatible_java_majors: vec![17],
        compatible_java_name: None,
        main_jar: None,
        libraries: vec![win_jna, mac_jna],
        maven_files: Vec::new(),
        asset_index: None,
        addn_jvm_args: Vec::new(),
        addn_tweakers: Vec::new(),
        addn_traits: Vec::new(),
        requires: Vec::new(),
        conflicts: Vec::new(),
    };

    let profile = merge_version_files(&[mc_vf]).unwrap();
    let windows_libs: Vec<&str> = profile
        .libraries
        .iter()
        .filter(|lib| library_allowed_on_windows(&lib.rules, "x64"))
        .map(|lib| lib.name.as_str())
        .collect();
    assert_eq!(windows_libs, vec!["net.java.dev.jna:jna:5.12.1"]);
}

#[tokio::test]
async fn msa_loopback_authorize_url_contains_scope_and_pkce() {
    let (_dir, core) = setup_test_core();
    let cancel = CancellationToken::new();
    let cancel_clone = cancel.clone();

    let captured = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let captured_clone = captured.clone();

    let res = core
        .auth
        .login_msa_loopback(
            Some(Box::new(move |url| {
                *captured_clone.lock().unwrap() = url.to_string();
                cancel_clone.cancel();
            })),
            &cancel,
        )
        .await;

    assert!(matches!(res, Err(CoreError::Cancelled)));

    let url_str = captured.lock().unwrap().clone();
    let parsed = url::Url::parse(&url_str).expect("valid authorize url");
    let params: std::collections::HashMap<String, String> = parsed
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();

    assert_eq!(
        params.get("scope").map(String::as_str),
        Some("XboxLive.SignIn XboxLive.offline_access")
    );
    assert_eq!(params.get("response_type").map(String::as_str), Some("code"));
    assert_eq!(
        params.get("code_challenge_method").map(String::as_str),
        Some("S256")
    );
    assert_eq!(
        params.get("prompt").map(String::as_str),
        Some("select_account")
    );
    assert!(params.contains_key("client_id"));
    let redirect = params.get("redirect_uri").expect("redirect_uri");
    assert!(
        redirect.starts_with("http://127.0.0.1:") && redirect.ends_with('/'),
        "redirect_uri must use root loopback path '/': got {redirect}"
    );
    assert!(
        !redirect.ends_with("/callback"),
        "redirect_uri must not append /callback: got {redirect}"
    );
    assert!(params.contains_key("state"));
    assert!(params.contains_key("code_challenge"));
}

#[tokio::test]
async fn launch_pipeline_emits_live_preparation_logs() {
    use onyx_core::launch::{
        InstanceStateChangedEvent, LaunchObserver, LogEntry, TaskProgressEvent,
    };

    struct CapturingObserver {
        logs: std::sync::Mutex<Vec<LogEntry>>,
    }

    impl LaunchObserver for CapturingObserver {
        fn on_progress(&self, _event: TaskProgressEvent) {}
        fn on_logs(&self, entries: Vec<LogEntry>) {
            self.logs.lock().unwrap().extend(entries);
        }
        fn on_state_changed(&self, _event: InstanceStateChangedEvent) {}
    }

    let (_dir, core) = setup_test_core();
    let acc = core.auth.add_offline_account("LogTester").unwrap();
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "LogTestInst".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Vanilla,
            loader_version: None,
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let observer = std::sync::Arc::new(CapturingObserver {
        logs: std::sync::Mutex::new(Vec::new()),
    });
    let cancel = CancellationToken::new();
    cancel.cancel();

    let _ = core
        .launch
        .launch_instance(
            LaunchRequest {
                instance_id: inst.id.clone(),
                account_id: Some(acc.id),
                mode: LaunchMode::Offline,
                quick_play_server: None,
                quick_play_world: None,
                ignore_low_mem_warning: None,
                enforce_low_mem_check: None,
            },
            "task-logs-1".to_string(),
            core.get_settings().unwrap(),
            observer.clone(),
            cancel,
        )
        .await;

    let streamed = observer.logs.lock().unwrap();
    assert!(
        streamed.iter().any(|e| e.level == LogLevel::Launcher && e.message.contains("Preparing instance")),
        "expected live Launcher log entry during preparation, got: {:?}",
        *streamed
    );
    let stored = core.launch.get_recent_logs(&inst.id, 50).unwrap();
    assert!(!stored.is_empty());
}

#[tokio::test]
async fn updater_revalidates_etag_and_discovers_new_release_immediately() {
    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();

    let installer_bytes = b"fake-nsis-installer-v0.1.3";
    let installer_sha = hex::encode(Sha256::digest(installer_bytes));
    // Deliberately use space in SHA256SUMS.txt while GitHub asset name has dot.
    let sums_txt = format!("{installer_sha}  Onyx Launcher_0.1.3_x64-setup.exe\n");

    // 1st check: only v0.1.2 exists (returns ETag "etag-v12").
    Mock::given(method("GET"))
        .and(path("/repos/Cl0udShifter/Onyx-Launcher/releases"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("ETag", "\"etag-v12\"")
                .set_body_json(serde_json::json!([
                    {
                        "tag_name": "v0.1.2",
                        "name": "Onyx Launcher v0.1.2",
                        "draft": false,
                        "prerelease": false,
                        "assets": [{
                            "name": "Onyx.Launcher_0.1.2_x64-setup.exe",
                            "browser_download_url": format!("{}/dl/012.exe", server.uri()),
                            "size": 100
                        }]
                    }
                ])),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;

    // 2nd check: must send If-None-Match: "etag-v12" and receive newly published v0.1.3.
    Mock::given(method("GET"))
        .and(path("/repos/Cl0udShifter/Onyx-Launcher/releases"))
        .and(header("if-none-match", "\"etag-v12\""))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("ETag", "\"etag-v13\"")
                .set_body_json(serde_json::json!([
                    {
                        "tag_name": "v0.1.3",
                        "name": "Onyx Launcher v0.1.3",
                        "body": "Bug fixes",
                        "draft": false,
                        "prerelease": false,
                        "assets": [
                            {
                                "name": "Onyx.Launcher_0.1.3_x64-setup.exe",
                                "browser_download_url": format!("{}/dl/013.exe", server.uri()),
                                "size": installer_bytes.len()
                            },
                            {
                                "name": "SHA256SUMS.txt",
                                "browser_download_url": format!("{}/dl/SHA256SUMS.txt", server.uri()),
                                "size": sums_txt.len()
                            }
                        ]
                    }
                ])),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/dl/SHA256SUMS.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_string(sums_txt))
        .mount(&server)
        .await;

    let updater = UpdaterService::with_config(
        core.paths.clone(),
        core.net.clone(),
        core.instances.clone(),
        server.uri(),
        "Cl0udShifter/Onyx-Launcher".to_string(),
        "0.1.2".to_string(),
    );
    let cancel = CancellationToken::new();

    let first = updater
        .check_for_updates(false, None, &cancel)
        .await
        .unwrap();
    assert!(!first.update_available);

    // Immediately re-checking must NOT be blocked by 7-day cache TTL.
    let second = updater
        .check_for_updates(false, None, &cancel)
        .await
        .unwrap();
    assert!(second.update_available);
    let rel = second.release.expect("v0.1.3 release");
    assert_eq!(rel.version, "0.1.3");
    assert_eq!(rel.sha256.as_deref(), Some(installer_sha.as_str()));
}

#[tokio::test]
async fn modrinth_recursive_exact_deps_quilt_override_and_cycle_guard() {
    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();

    // Quilt instance to verify Fabric API -> QFAPI override + exact pinned deps + cycle protection.
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "QuiltDeps".to_string(),
            minecraft_version: "1.21.1".to_string(),
            loader: LoaderKind::Quilt,
            loader_version: Some("0.26.4".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        server.uri(),
    );

    let root_bytes = b"root-mod-jar";
    let root_sha = hex::encode(Sha512::digest(root_bytes));
    let pinned_bytes = b"pinned-dep-jar";
    let pinned_sha = hex::encode(Sha512::digest(pinned_bytes));
    let qfapi_bytes = b"qfapi-jar";
    let qfapi_sha = hex::encode(Sha512::digest(qfapi_bytes));

    // Root mod depends on:
    // 1. Exact pinned dep `depA` version `ver_depA_exact` (required)
    // 2. Fabric API `P7dR8mSH` (required, should be overridden to QFAPI `qvIfYCYJ` on Quilt!)
    // 3. Optional mod `optB` (must NOT be downloaded)
    Mock::given(method("GET"))
        .and(path("/version/ver_root"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_root",
            "project_id": "proj_root",
            "name": "RootMod 1.0",
            "version_number": "1.0.0",
            "version_type": "release",
            "date_published": "2025-01-01T00:00:00Z",
            "files": [{
                "url": format!("{}/cdn/root.jar", server.uri()),
                "filename": "root.jar",
                "primary": true,
                "size": root_bytes.len(),
                "hashes": { "sha512": root_sha }
            }],
            "dependencies": [
                { "project_id": "proj_depA", "version_id": "ver_depA_exact", "dependency_type": "required" },
                { "project_id": "P7dR8mSH", "version_id": null, "dependency_type": "required" },
                { "project_id": "proj_optB", "version_id": null, "dependency_type": "optional" }
            ]
        })))
        .mount(&server)
        .await;

    // Pinned depA has a cyclic required dependency back to proj_root (must not loop!).
    Mock::given(method("GET"))
        .and(path("/version/ver_depA_exact"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_depA_exact",
            "project_id": "proj_depA",
            "name": "DepA Exact 2.1",
            "version_number": "2.1.0",
            "version_type": "release",
            "date_published": "2025-01-01T00:00:00Z",
            "files": [{
                "url": format!("{}/cdn/depA.jar", server.uri()),
                "filename": "depA-2.1.0.jar",
                "primary": true,
                "size": pinned_bytes.len(),
                "hashes": { "sha512": pinned_sha }
            }],
            "dependencies": [
                { "project_id": "proj_root", "version_id": "ver_root", "dependency_type": "required" }
            ]
        })))
        .mount(&server)
        .await;

    // QFAPI override versions: has a newer beta and an older release -> must prefer release!
    Mock::given(method("GET"))
        .and(path("/project/qvIfYCYJ/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "id": "ver_qfapi_beta",
                "project_id": "qvIfYCYJ",
                "name": "QFAPI Beta",
                "version_number": "9.0.0-beta.1",
                "version_type": "beta",
                "date_published": "2025-02-01T00:00:00Z",
                "files": [{
                    "url": format!("{}/cdn/qfapi-beta.jar", server.uri()),
                    "filename": "qfapi-beta.jar",
                    "primary": true,
                    "size": 10,
                    "hashes": { "sha512": "unused" }
                }],
                "dependencies": []
            },
            {
                "id": "ver_qfapi_rel",
                "project_id": "qvIfYCYJ",
                "name": "QFAPI Release",
                "version_number": "8.0.0",
                "version_type": "release",
                "date_published": "2025-01-15T00:00:00Z",
                "files": [{
                    "url": format!("{}/cdn/qfapi.jar", server.uri()),
                    "filename": "qfapi-8.0.0.jar",
                    "primary": true,
                    "size": qfapi_bytes.len(),
                    "hashes": { "sha512": qfapi_sha }
                }],
                "dependencies": []
            }
        ])))
        .mount(&server)
        .await;

    for (pid, title) in [
        ("proj_root", "RootMod"),
        ("proj_depA", "DepA"),
        ("qvIfYCYJ", "QFAPI"),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/project/{pid}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": pid,
                "slug": pid,
                "title": title,
                "description": "Desc",
                "body": "# Markdown"
            })))
            .mount(&server)
            .await;
    }

    for (p, bytes) in [
        ("/cdn/root.jar", root_bytes.as_slice()),
        ("/cdn/depA.jar", pinned_bytes.as_slice()),
        ("/cdn/qfapi.jar", qfapi_bytes.as_slice()),
    ] {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
            .mount(&server)
            .await;
    }

    let cancel = CancellationToken::new();
    let result = content
        .install_mod_with_deps(&inst.id, "ver_root", "t-deps", |_| {}, &cancel)
        .await
        .unwrap();

    assert_eq!(result.primary.file_name, "root.jar");
    assert_eq!(result.dependencies.len(), 2);

    let dep_ids: HashSet<String> = result
        .dependencies
        .iter()
        .filter_map(|d| d.project_id.clone())
        .collect();
    assert!(dep_ids.contains("proj_depA"));
    assert!(dep_ids.contains("qvIfYCYJ"));
    assert!(!dep_ids.contains("P7dR8mSH"));
    assert!(!dep_ids.contains("proj_optB"));

    let mods_dir = core.paths.instance_game_root(&inst.id).join("mods");
    assert!(mods_dir.join("root.jar").is_file());
    assert!(mods_dir.join("depA-2.1.0.jar").is_file());
    assert!(mods_dir.join("qfapi-8.0.0.jar").is_file());

    // Installing again skips already-installed dependencies.
    let second = content
        .install_mod_with_deps(&inst.id, "ver_root", "t-deps-2", |_| {}, &cancel)
        .await
        .unwrap();
    assert!(second.dependencies.is_empty());
    assert!(second.skipped_already_installed.contains(&"proj_depA".to_string()));
    assert!(second.skipped_already_installed.contains(&"qvIfYCYJ".to_string()));
}

#[tokio::test]
async fn modrinth_project_page_categories_cache_and_nonblocking_queue() {
    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "FastQueue".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        server.uri(),
    );

    // Categories endpoint hit only ONCE thanks to in-memory cache.
    Mock::given(method("GET"))
        .and(path("/tag/category"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            { "name": "optimization", "icon": "<svg/>", "header": "categories", "project_type": "mod" },
            { "name": "shader-cat", "icon": "<svg/>", "header": "categories", "project_type": "shader" }
        ])))
        .expect(1)
        .mount(&server)
        .await;

    // Project page endpoint hit only ONCE thanks to in-memory cache.
    Mock::given(method("GET"))
        .and(path("/project/AANobbMI"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "AANobbMI",
            "slug": "sodium",
            "title": "Sodium",
            "description": "Fast renderer",
            "body": "# Sodium\nFull markdown page.",
            "icon_url": "https://cdn.modrinth.com/icon.png",
            "categories": ["optimization"],
            "client_side": "required",
            "server_side": "unsupported",
            "downloads": 50000000,
            "followers": 90000,
            "license": { "id": "LGPL-3.0-only", "url": "https://opensource.org" },
            "source_url": "https://github.com/CaffeineMC/sodium",
            "published": "2020-01-01T00:00:00Z",
            "updated": "2025-01-01T00:00:00Z",
            "game_versions": ["1.21.4"],
            "loaders": ["fabric"],
            "gallery": [{ "url": "https://cdn.modrinth.com/g1.png", "title": "FPS", "featured": true }],
            "versions": ["v1", "v2"]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let jar_bytes = b"sodium-fast-jar";
    let sha512 = hex::encode(Sha512::digest(jar_bytes));

    Mock::given(method("GET"))
        .and(path("/project/AANobbMI/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "id": "ver_sod_1",
                "project_id": "AANobbMI",
                "name": "Sodium 0.6.5",
                "version_number": "0.6.5",
                "version_type": "release",
                "date_published": "2025-02-01T00:00:00Z",
                "files": [{
                    "url": format!("{}/cdn/sodium-0.6.5.jar", server.uri()),
                    "filename": "sodium-0.6.5.jar",
                    "primary": true,
                    "size": jar_bytes.len(),
                    "hashes": { "sha512": sha512 }
                }],
                "dependencies": []
            }
        ])))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/sodium-0.6.5.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(jar_bytes.as_slice()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "hits": [],
            "total_hits": 0,
            "offset": 0,
            "limit": 25
        })))
        .mount(&server)
        .await;

    let cancel = CancellationToken::new();

    // Verify category filtering & caching.
    let cats1 = content.list_categories(&cancel).await.unwrap();
    let cats2 = content.list_categories(&cancel).await.unwrap();
    assert_eq!(cats1.len(), 1);
    assert_eq!(cats1[0].name, "optimization");
    assert_eq!(cats2.len(), 1);

    // Verify project detail & caching.
    let detail1 = content.get_project("AANobbMI", &cancel).await.unwrap();
    let detail2 = content.get_project("AANobbMI", &cancel).await.unwrap();
    assert_eq!(detail1.body, "# Sodium\nFull markdown page.");
    assert_eq!(detail1.gallery.len(), 1);
    assert_eq!(detail1.versions_count, 2);
    assert_eq!(detail2.title, "Sodium");

    // Verify filtered search succeeds with categories, environment, and open_source_only.
    let _ = content
        .search_mods(
            ModSearchQuery {
                query: "sodium".to_string(),
                minecraft_version: "1.21.4".to_string(),
                loader: LoaderKind::Fabric,
                offset: 0,
                limit: 25,
                sort: ModSearchSort::Downloads,
                categories: vec!["optimization".to_string()],
                environment: Some(ModEnvironmentFilter::Client),
                open_source_only: true,
                kind: Default::default(),
                shader_loader: None,
            },
            &cancel,
        )
        .await
        .unwrap();

    // Verify non-blocking queue: immediate enqueue, duplicate deduplication, and background completion.
    struct QueueSpy {
        events: std::sync::Mutex<Vec<ContentQueueUpdatedEvent>>,
    }
    impl ContentQueueObserver for QueueSpy {
        fn on_queue_updated(&self, event: ContentQueueUpdatedEvent) {
            self.events.lock().unwrap().push(event);
        }
    }

    let spy = std::sync::Arc::new(QueueSpy {
        events: std::sync::Mutex::new(Vec::new()),
    });
    let queue = ContentInstallQueue::new();

    let first_item = queue
        .enqueue(
            content.clone(),
            core.tasks.clone(),
            inst.id.clone(),
            "Sodium".to_string(),
            ContentInstallTarget::Latest {
                project_id: "AANobbMI".to_string(),
                preferred_channel: Some(ReleaseChannel::Release),
                content_kind: Default::default(),
                optional_version_ids: Vec::new(),
            },
            Some(spy.clone()),
        )
        .unwrap();

    // Pressing Enter twice on the same mod deduplicates while active.
    let dup_item = queue
        .enqueue(
            content.clone(),
            core.tasks.clone(),
            inst.id.clone(),
            "Sodium".to_string(),
            ContentInstallTarget::Latest {
                project_id: "AANobbMI".to_string(),
                preferred_channel: Some(ReleaseChannel::Release),
                content_kind: Default::default(),
                optional_version_ids: Vec::new(),
            },
            Some(spy.clone()),
        )
        .unwrap();
    assert_eq!(first_item.task_id, dup_item.task_id);

    // Wait briefly for background task to complete.
    let mut final_status = ContentQueueStatus::Queued;
    for _ in 0..40 {
        let items = queue.list(Some(&inst.id)).unwrap();
        if let Some(it) = items.iter().find(|i| i.task_id == first_item.task_id) {
            final_status = it.status;
            if !final_status.is_active() {
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert_eq!(final_status, ContentQueueStatus::Installed);
    assert!(!spy.events.lock().unwrap().is_empty());
    assert!(core
        .paths
        .instance_game_root(&inst.id)
        .join("mods")
        .join("sodium-0.6.5.jar")
        .is_file());

    queue.clear_finished(Some(&inst.id), Some(spy)).unwrap();
    assert!(queue.list(Some(&inst.id)).unwrap().is_empty());
}

#[test]
fn content_queue_enqueue_does_not_panic_outside_tokio_runtime() {
    let (_dir, core) = setup_test_core();
    let item = core
        .content_queue
        .enqueue(
            core.content.clone(),
            core.tasks.clone(),
            "nonexistent-instance".to_string(),
            "Sodium".to_string(),
            ContentInstallTarget::Latest {
                project_id: "AANobbMI".to_string(),
                preferred_channel: Some(ReleaseChannel::Release),
                content_kind: Default::default(),
                optional_version_ids: Vec::new(),
            },
            None,
        )
        .expect("enqueue outside Tokio runtime must not panic");

    // Wait briefly for the background fallback runtime to mark the item failed (missing instance).
    let mut final_status = item.status;
    for _ in 0..40 {
        let list = core.content_queue.list(Some("nonexistent-instance")).unwrap();
        if let Some(found) = list.iter().find(|i| i.task_id == item.task_id) {
            final_status = found.status;
            if !final_status.is_active() {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert_eq!(final_status, ContentQueueStatus::Failed);
}

#[test]
fn content_syncs_externally_added_toggled_and_deleted_mods() {
    let (_dir, core) = setup_test_core();
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "HotwireTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let mods_dir = core.paths.instance_game_root(&inst.id).join("mods");
    std::fs::create_dir_all(&mods_dir).unwrap();

    // 1. Simulate Hotwire dropping a Fabric mod JAR directly into minecraft/mods/
    let fabric_jar = mods_dir.join("hotwire-example-1.2.0.jar");
    {
        let f = std::fs::File::create(&fabric_jar).unwrap();
        let mut zip = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("fabric.mod.json", opts).unwrap();
        zip.write_all(
            br#"{"id":"hotwire_ex","name":"Hotwire Example","version":"1.2.0","icon":"assets/hotwire/icon.png"}"#,
        )
        .unwrap();
        zip.start_file("assets/hotwire/icon.png", opts).unwrap();
        zip.write_all(b"\x89PNG\r\n\x1a\nFAKEPNGICON").unwrap();
        zip.finish().unwrap();
    }

    // 2. Simulate manually dropping a disabled NeoForge JAR with ${file.jarVersion}
    let disabled_jar = mods_dir.join("manual-forge.jar.disabled");
    {
        let f = std::fs::File::create(&disabled_jar).unwrap();
        let mut zip = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("META-INF/neoforge.mods.toml", opts).unwrap();
        zip.write_all(b"[[mods]]\nmodId=\"manforge\"\ndisplayName=\"Manual Forge\"\nversion=\"${file.jarVersion}\"\n")
            .unwrap();
        zip.start_file("META-INF/MANIFEST.MF", opts).unwrap();
        zip.write_all(b"Manifest-Version: 1.0\nImplementation-Version: 3.4.5\n")
            .unwrap();
        zip.finish().unwrap();
    }

    let mods = core.content.list_installed_mods(&inst.id).unwrap();
    assert_eq!(mods.len(), 2);

    let hw = mods.iter().find(|m| m.file_name == "hotwire-example-1.2.0.jar").unwrap();
    assert_eq!(hw.name, "Hotwire Example");
    assert_eq!(hw.version.as_deref(), Some("1.2.0"));
    assert!(hw.enabled);
    assert!(hw.icon_base64.as_deref().is_some_and(|s| !s.is_empty()));

    let mf = mods.iter().find(|m| m.file_name == "manual-forge.jar").unwrap();
    assert_eq!(mf.name, "Manual Forge");
    assert_eq!(mf.version.as_deref(), Some("3.4.5"));
    assert!(!mf.enabled);
    assert!(mf.icon_base64.is_none());

    // 3. Toggle an externally discovered mod via Onyx Core
    let toggled = core.content.toggle_mod(&inst.id, &hw.id, false).unwrap();
    assert!(!toggled.enabled);
    assert!(toggled.icon_base64.is_some());
    assert!(mods_dir.join("hotwire-example-1.2.0.jar.disabled").is_file());

    // 4. Delete a mod externally on disk -> pruned from list_installed_mods
    std::fs::remove_file(&disabled_jar).unwrap();
    let after_delete = core.content.list_installed_mods(&inst.id).unwrap();
    assert_eq!(after_delete.len(), 1);
    assert_eq!(after_delete[0].file_name, "hotwire-example-1.2.0.jar");
}

#[tokio::test]
async fn content_queue_switches_mod_version_nonblocking_in_background() {
    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "SwitchQueue".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        server.uri(),
    );

    let v1_bytes = b"mod-version-1-jar";
    let v1_sha = hex::encode(Sha512::digest(v1_bytes));
    let v2_bytes = b"mod-version-2-jar";
    let v2_sha = hex::encode(Sha512::digest(v2_bytes));

    Mock::given(method("GET"))
        .and(path("/project/proj_sw"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "proj_sw",
            "slug": "switchmod",
            "title": "SwitchMod",
            "description": "Desc",
            "body": "Body"
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/version/ver_sw_1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_sw_1",
            "project_id": "proj_sw",
            "name": "SwitchMod 1.0",
            "version_number": "1.0.0",
            "version_type": "release",
            "date_published": "2025-01-01T00:00:00Z",
            "files": [{
                "url": format!("{}/cdn/switch-1.0.0.jar", server.uri()),
                "filename": "switch-1.0.0.jar",
                "primary": true,
                "size": v1_bytes.len(),
                "hashes": { "sha512": v1_sha }
            }],
            "dependencies": []
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/version/ver_sw_2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_sw_2",
            "project_id": "proj_sw",
            "name": "SwitchMod 2.0",
            "version_number": "2.0.0",
            "version_type": "release",
            "date_published": "2025-02-01T00:00:00Z",
            "files": [{
                "url": format!("{}/cdn/switch-2.0.0.jar", server.uri()),
                "filename": "switch-2.0.0.jar",
                "primary": true,
                "size": v2_bytes.len(),
                "hashes": { "sha512": v2_sha }
            }],
            "dependencies": []
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/switch-1.0.0.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(v1_bytes.as_slice()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/switch-2.0.0.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(v2_bytes.as_slice()))
        .mount(&server)
        .await;

    let cancel = CancellationToken::new();
    let installed_v1 = content
        .install_mod(&inst.id, "ver_sw_1", "t-sw1", |_| {}, &cancel)
        .await
        .unwrap();
    // Disable v1 to confirm background switch preserves disabled state.
    content
        .toggle_mod(&inst.id, &installed_v1.id, false)
        .unwrap();

    let queue = ContentInstallQueue::new();
    let queued = queue
        .enqueue(
            content.clone(),
            core.tasks.clone(),
            inst.id.clone(),
            "SwitchMod".to_string(),
            ContentInstallTarget::SwitchVersion {
                content_id: installed_v1.id.clone(),
                version_id: "ver_sw_2".to_string(),
                project_id: Some("proj_sw".to_string()),
            },
            None,
        )
        .unwrap();

    let mut final_status = queued.status;
    for _ in 0..40 {
        let list = queue.list(Some(&inst.id)).unwrap();
        if let Some(found) = list.iter().find(|i| i.task_id == queued.task_id) {
            final_status = found.status;
            if !final_status.is_active() {
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert_eq!(final_status, ContentQueueStatus::Installed);

    let mods_dir = core.paths.instance_game_root(&inst.id).join("mods");
    assert!(!mods_dir.join("switch-1.0.0.jar.disabled").exists());
    assert!(mods_dir.join("switch-2.0.0.jar.disabled").is_file());

    let mods = content.list_installed_mods(&inst.id).unwrap();
    assert_eq!(mods.len(), 1);
    assert_eq!(mods[0].version.as_deref(), Some("2.0.0"));
    assert!(!mods[0].enabled);
}

#[tokio::test]
async fn switch_mod_version_reuses_cached_version_and_skips_redundant_project_fetch() {
    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "FastSwitch".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        server.uri(),
    );

    let v1_bytes = b"fast-mod-v1";
    let v1_sha = hex::encode(Sha512::digest(v1_bytes));
    let v2_bytes = b"fast-mod-v2";
    let v2_sha = hex::encode(Sha512::digest(v2_bytes));

    // Initial install fetches project title ONCE; switching version must NOT call /project/proj_fast again.
    Mock::given(method("GET"))
        .and(path("/project/proj_fast"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "proj_fast",
            "slug": "fastmod",
            "title": "FastMod",
            "description": "Desc",
            "body": "Body"
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/version/ver_fast_1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_fast_1",
            "project_id": "proj_fast",
            "name": "FastMod 1.0",
            "version_number": "1.0.0",
            "version_type": "release",
            "date_published": "2025-01-01T00:00:00Z",
            "files": [{
                "url": format!("{}/cdn/fast-1.0.0.jar", server.uri()),
                "filename": "fast-1.0.0.jar",
                "primary": true,
                "size": v1_bytes.len(),
                "hashes": { "sha512": v1_sha }
            }],
            "dependencies": []
        })))
        .mount(&server)
        .await;

    // list_installed_mod_versions populates version_cache, so /version/ver_fast_2 must NEVER be hit.
    Mock::given(method("GET"))
        .and(path("/version/ver_fast_2"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/project/proj_fast/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "id": "ver_fast_2",
                "project_id": "proj_fast",
                "name": "FastMod 2.0",
                "version_number": "2.0.0",
                "version_type": "release",
                "date_published": "2025-02-01T00:00:00Z",
                "changelog": "Faster",
                "files": [{
                    "url": format!("{}/cdn/fast-2.0.0.jar", server.uri()),
                    "filename": "fast-2.0.0.jar",
                    "primary": true,
                    "size": v2_bytes.len(),
                    "hashes": { "sha512": v2_sha }
                }],
                "dependencies": []
            }
        ])))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/fast-1.0.0.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(v1_bytes.as_slice()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/fast-2.0.0.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(v2_bytes.as_slice()))
        .mount(&server)
        .await;

    let cancel = CancellationToken::new();
    let v1 = content
        .install_mod(&inst.id, "ver_fast_1", "t-f1", |_| {}, &cancel)
        .await
        .unwrap();

    // Open modal -> populates version_cache
    let list_res = content
        .list_installed_mod_versions(&inst.id, &v1.id, &cancel)
        .await
        .unwrap();
    assert_eq!(list_res.versions.len(), 1);

    // Switch version -> hits version_cache (0 calls to /version/ver_fast_2) and reuses known name (0 calls to /project/proj_fast)
    let switched = content
        .switch_mod_version(&inst.id, &v1.id, "ver_fast_2", "t-f2", |_| {}, &cancel)
        .await
        .unwrap();
    assert_eq!(switched.primary.version.as_deref(), Some("2.0.0"));
    assert_eq!(switched.primary.name, "FastMod");
}

#[tokio::test]
async fn updater_prefers_inplace_standalone_over_nsis_and_swaps_with_cleanup() {
    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();

    let exe_bytes = b"standalone-onyx-launcher-v0.2.0";
    let exe_sha = hex::encode(Sha256::digest(exe_bytes));
    let nsis_bytes = b"nsis-installer-v0.2.0";
    let nsis_sha = hex::encode(Sha256::digest(nsis_bytes));
    let sums_txt = format!(
        "{exe_sha}  Onyx-Launcher-x64.exe\n{nsis_sha}  Onyx.Launcher_0.2.0_x64-setup.exe\n"
    );

    Mock::given(method("GET"))
        .and(path("/repos/Cl0udShifter/Onyx-Launcher/releases"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "tag_name": "v0.2.0",
                "name": "Onyx Launcher v0.2.0",
                "body": "In-place update test",
                "draft": false,
                "prerelease": false,
                "assets": [
                    {
                        "name": "Onyx.Launcher_0.2.0_x64-setup.exe",
                        "browser_download_url": format!("{}/dl/setup.exe", server.uri()),
                        "size": nsis_bytes.len()
                    },
                    {
                        "name": "Onyx-Launcher-x64.exe",
                        "browser_download_url": format!("{}/dl/Onyx-Launcher-x64.exe", server.uri()),
                        "size": exe_bytes.len()
                    },
                    {
                        "name": "SHA256SUMS.txt",
                        "browser_download_url": format!("{}/dl/SHA256SUMS.txt", server.uri()),
                        "size": sums_txt.len()
                    }
                ]
            }
        ])))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/dl/SHA256SUMS.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_string(sums_txt))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/dl/Onyx-Launcher-x64.exe"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(exe_bytes.as_slice()))
        .mount(&server)
        .await;

    let updater = UpdaterService::with_config(
        core.paths.clone(),
        core.net.clone(),
        core.instances.clone(),
        server.uri(),
        "Cl0udShifter/Onyx-Launcher".to_string(),
        "0.1.0".to_string(),
    );
    let cancel = CancellationToken::new();

    let check = updater
        .check_for_updates(false, None, &cancel)
        .await
        .unwrap();
    let rel = check.release.expect("v0.2.0 release");
    assert_eq!(rel.asset_name, "Onyx-Launcher-x64.exe");
    assert_eq!(rel.update_mode, UpdateMode::InPlace);
    assert_eq!(rel.sha256.as_deref(), Some(exe_sha.as_str()));

    let downloaded = updater
        .download_update(&rel, "upd-inplace-1", |_| {}, &cancel)
        .await
        .unwrap();
    assert_eq!(downloaded.update_mode, UpdateMode::InPlace);
    assert!(downloaded.sha256_verified);

    // Test atomic in-place swap + .old cleanup in a temp directory.
    let swap_dir = TempDir::new().unwrap();
    let current_exe = swap_dir.path().join("Onyx-Launcher.exe");
    std::fs::write(&current_exe, b"old-binary-v0.1.0").unwrap();

    apply_in_place_swap(&current_exe, &PathBuf::from(&downloaded.installer_path)).unwrap();
    assert_eq!(std::fs::read(&current_exe).unwrap(), exe_bytes);
    let backup_exe = swap_dir.path().join("Onyx-Launcher.exe.old");
    assert_eq!(std::fs::read(&backup_exe).unwrap(), b"old-binary-v0.1.0");

    cleanup_old_executable(&current_exe);
    assert!(!backup_exe.exists());

    // Missing source binary must fail cleanly without touching current_exe.
    let missing = swap_dir.path().join("does-not-exist.exe");
    assert!(matches!(
        apply_in_place_swap(&current_exe, &missing),
        Err(CoreError::NotFound { .. })
    ));
    assert_eq!(std::fs::read(&current_exe).unwrap(), exe_bytes);
}


#[tokio::test]
async fn instance_overview_and_version_loader_update_with_running_guard() {
    use onyx_core::instance::{InstanceRunState, MemoryOverride, InstanceOverrides};
    use onyx_core::storage::PlaytimeSessionRecord;

    let (_dir, core) = setup_test_core();
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "OverviewTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    core.db
        .record_playtime(&PlaytimeSessionRecord {
            id: "sess_1".to_string(),
            instance_id: inst.id.clone(),
            started_at: 1_700_000_000,
            ended_at: 1_700_003_600,
            duration_secs: 3600,
        })
        .unwrap();

    // Update memory override + MC version while idle
    let updated = core
        .instances
        .update(
            &inst.id,
            UpdateInstanceInput {
                minecraft_version: Some("1.21.1".to_string()),
                loader: Some(LoaderKind::NeoForge),
                loader_version: Some(Some("21.1.92".to_string())),
                overrides: Some(InstanceOverrides {
                    memory: Some(MemoryOverride {
                        min_mb: 1024,
                        max_mb: 6144,
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.minecraft_version, "1.21.1");
    assert_eq!(updated.loader, LoaderKind::NeoForge);
    assert_eq!(updated.loader_version.as_deref(), Some("21.1.92"));
    assert_eq!(updated.components.len(), 2);

    // Changing MC version while running must return CoreError::Conflict
    core.instances.set_run_state(&inst.id, InstanceRunState::Running);
    let err = core
        .instances
        .update(
            &inst.id,
            UpdateInstanceInput {
                minecraft_version: Some("1.20.4".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err, CoreError::Conflict { .. }));
    core.instances.set_run_state(&inst.id, InstanceRunState::Idle);

    let settings = core.get_settings().unwrap();
    let overview = core.instances.get_overview(&inst.id, &settings).await.unwrap();
    assert!(overview.supports_quick_play);
    assert!(overview.memory_is_override);
    assert_eq!(overview.effective_memory.max_mb, 6144);
    assert_eq!(overview.recent_sessions.len(), 1);
    assert_eq!(overview.recent_sessions[0].duration_secs, 3600);
    assert!(overview.disk_usage_bytes > 0);
}

#[test]
fn worlds_nbt_corrupted_fallback_backup_duplicate_and_delete() {
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use onyx_core::instance::WorldGameMode;
    use onyx_core::storage::nbt::{NbtValue, write_nbt_raw};
    use std::collections::BTreeMap;
    use std::io::Write;

    let (_dir, core) = setup_test_core();
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "WorldsTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Vanilla,
            loader_version: None,
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let saves = core.paths.instance_game_root(&inst.id).join("saves");
    let valid_dir = saves.join("MySurvival");
    let corrupt_dir = saves.join("BrokenWorld");
    std::fs::create_dir_all(&valid_dir).unwrap();
    std::fs::create_dir_all(&corrupt_dir).unwrap();

    // Build valid gzipped level.dat
    let mut version_map = BTreeMap::new();
    version_map.insert("Name".to_string(), NbtValue::String("1.21.4".to_string()));
    let mut data_map = BTreeMap::new();
    data_map.insert("LevelName".to_string(), NbtValue::String("Survival Base".to_string()));
    data_map.insert("GameType".to_string(), NbtValue::Int(0));
    data_map.insert("hardcore".to_string(), NbtValue::Byte(1));
    data_map.insert("LastPlayed".to_string(), NbtValue::Long(1_730_000_000_000));
    data_map.insert("RandomSeed".to_string(), NbtValue::Long(424242));
    data_map.insert("Version".to_string(), NbtValue::Compound(version_map));
    let mut root = BTreeMap::new();
    root.insert("Data".to_string(), NbtValue::Compound(data_map));
    let raw = write_nbt_raw(&root).unwrap();
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(&raw).unwrap();
    std::fs::write(valid_dir.join("level.dat"), enc.finish().unwrap()).unwrap();
    std::fs::write(valid_dir.join("icon.png"), b"\x89PNG\r\n\x1a\nfake").unwrap();

    // Corrupted world
    std::fs::write(corrupt_dir.join("level.dat"), b"not-valid-nbt").unwrap();

    let list = core.instances.list_worlds(&inst.id).unwrap();
    assert_eq!(list.len(), 2);
    let ok_world = list.iter().find(|w| w.folder_name == "MySurvival").unwrap();
    assert_eq!(ok_world.name, "Survival Base");
    assert_eq!(ok_world.game_mode, WorldGameMode::Survival);
    assert!(ok_world.hardcore);
    assert_eq!(ok_world.minecraft_version.as_deref(), Some("1.21.4"));
    assert_eq!(ok_world.seed.as_deref(), Some("424242"));
    assert!(ok_world.icon_base64.is_some());
    assert!(!ok_world.corrupted);
    assert!(ok_world.supports_quick_play);

    let bad_world = list.iter().find(|w| w.folder_name == "BrokenWorld").unwrap();
    assert!(bad_world.corrupted);
    assert_eq!(bad_world.name, "BrokenWorld");

    // Backup to zip
    let backup = core.instances.backup_world(&inst.id, "MySurvival").unwrap();
    assert!(std::path::Path::new(&backup.backup_path).is_file());
    assert!(backup.size_bytes > 0);

    // Duplicate + Delete
    let dup = core
        .instances
        .duplicate_world(&inst.id, "MySurvival", "MySurvivalCopy")
        .unwrap();
    assert_eq!(dup.folder_name, "MySurvivalCopy");
    assert_eq!(core.instances.list_worlds(&inst.id).unwrap().len(), 3);

    core.instances
        .delete_world(&inst.id, "MySurvivalCopy", false)
        .unwrap();
    assert_eq!(core.instances.list_worlds(&inst.id).unwrap().len(), 2);
}

#[test]
fn servers_dat_nbt_crud_reorder_and_running_guard() {
    use onyx_core::instance::{InstanceRunState, SavedServerInput, ServerResourcePackPolicy};

    let (_dir, core) = setup_test_core();
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "ServersTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Vanilla,
            loader_version: None,
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    assert!(core.instances.list_servers(&inst.id).unwrap().is_empty());

    let s1 = core
        .instances
        .upsert_server(
            &inst.id,
            None,
            SavedServerInput {
                name: "Hypixel".to_string(),
                ip: "mc.hypixel.net".to_string(),
                resource_pack_policy: ServerResourcePackPolicy::Enabled,
            },
        )
        .unwrap();
    assert_eq!(s1.len(), 1);

    let s2 = core
        .instances
        .upsert_server(
            &inst.id,
            None,
            SavedServerInput {
                name: "Local SMP".to_string(),
                ip: "127.0.0.1:25565".to_string(),
                resource_pack_policy: ServerResourcePackPolicy::Disabled,
            },
        )
        .unwrap();
    assert_eq!(s2.len(), 2);

    let reordered = core.instances.reorder_server(&inst.id, 1, 0).unwrap();
    assert_eq!(reordered[0].name, "Local SMP");
    assert_eq!(reordered[0].resource_pack_policy, ServerResourcePackPolicy::Disabled);
    assert_eq!(reordered[1].name, "Hypixel");
    assert_eq!(reordered[1].resource_pack_policy, ServerResourcePackPolicy::Enabled);

    // Block mutation while running
    core.instances.set_run_state(&inst.id, InstanceRunState::Running);
    let err = core.instances.delete_server(&inst.id, 0).unwrap_err();
    assert!(matches!(err, CoreError::Conflict { .. }));
    core.instances.set_run_state(&inst.id, InstanceRunState::Idle);

    let after_del = core.instances.delete_server(&inst.id, 0).unwrap();
    assert_eq!(after_del.len(), 1);
    assert_eq!(after_del[0].name, "Hypixel");
}

#[test]
fn screenshots_png_ihdr_dimensions_rename_and_delete() {
    let (_dir, core) = setup_test_core();
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "ScreensTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Vanilla,
            loader_version: None,
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let dir = core.paths.instance_game_root(&inst.id).join("screenshots");
    std::fs::create_dir_all(&dir).unwrap();

    // Minimal valid 24-byte PNG signature + IHDR with 1920x1080 dimensions
    let mut png_header = Vec::new();
    png_header.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    png_header.extend_from_slice(&13u32.to_be_bytes());
    png_header.extend_from_slice(b"IHDR");
    png_header.extend_from_slice(&1920u32.to_be_bytes());
    png_header.extend_from_slice(&1080u32.to_be_bytes());
    std::fs::write(dir.join("2026-11-30_18.00.00.png"), &png_header).unwrap();

    let list = core.instances.list_screenshots(&inst.id).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].width, Some(1920));
    assert_eq!(list[0].height, Some(1080));

    let renamed = core
        .instances
        .rename_screenshot(&inst.id, "2026-11-30_18.00.00.png", "base-castle")
        .unwrap();
    assert_eq!(renamed.file_name, "base-castle.png");

    core.instances
        .delete_screenshot(&inst.id, "base-castle.png", false)
        .unwrap();
    assert!(core.instances.list_screenshots(&inst.id).unwrap().is_empty());
}

#[test]
fn historical_logs_plain_gzip_and_redaction() {
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use onyx_core::instance::LogFileKind;
    use std::io::Write;

    let (_dir, core) = setup_test_core();
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "LogsTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Vanilla,
            loader_version: None,
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let logs_dir = core.paths.instance_game_root(&inst.id).join("logs");
    let crash_dir = core.paths.instance_game_root(&inst.id).join("crash-reports");
    std::fs::create_dir_all(&logs_dir).unwrap();
    std::fs::create_dir_all(&crash_dir).unwrap();

    std::fs::write(
        logs_dir.join("latest.log"),
        "[12:00:00] [main/INFO]: User dir C:\\Users\\Daniel\\AppData (Session ID is token:secret123)\n",
    )
    .unwrap();

    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(b"[11:00:00] [main/INFO]: Archived log line\n")
        .unwrap();
    std::fs::write(logs_dir.join("2026-11-29-1.log.gz"), enc.finish().unwrap()).unwrap();
    std::fs::write(crash_dir.join("crash-2026.txt"), "---- Minecraft Crash Report ----\n").unwrap();

    let files = core.instances.list_log_files(&inst.id).unwrap();
    assert_eq!(files.len(), 3);

    let latest = core
        .instances
        .read_log_file(&inst.id, LogFileKind::Log, "latest.log", None)
        .unwrap();
    assert!(latest.contains("C:\\Users\\<USER>\\AppData"));
    assert!(latest.contains("(Session ID is <SESSION ID>)"));

    let archived = core
        .instances
        .read_log_file(&inst.id, LogFileKind::Log, "2026-11-29-1.log.gz", None)
        .unwrap();
    assert!(archived.contains("Archived log line"));
}

#[tokio::test]
async fn content_kind_resourcepacks_and_shaders_local_and_modrinth() {
    use onyx_core::content::ContentKind;
    use std::io::Write;

    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "PacksTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    // 1. Local resourcepack zip with pack.mcmeta + toggle + remove
    let rp_dir = core.paths.instance_game_root(&inst.id).join("resourcepacks");
    std::fs::create_dir_all(&rp_dir).unwrap();
    let rp_zip = rp_dir.join("Faithful.zip");
    {
        let f = std::fs::File::create(&rp_zip).unwrap();
        let mut zip = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("pack.mcmeta", opts).unwrap();
        zip.write_all(r#"{"pack":{"pack_format":46,"description":"§aClean 32x textures"}}"#.as_bytes())
            .unwrap();
        zip.finish().unwrap();
    }

    let packs = core
        .content
        .list_local_packs(&inst.id, ContentKind::Resourcepack)
        .unwrap();
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].name, "Faithful");
    assert_eq!(packs[0].pack_format, Some(46));
    assert_eq!(packs[0].description.as_deref(), Some("Clean 32x textures"));
    assert!(packs[0].enabled);

    let disabled = core
        .content
        .toggle_local_pack(&inst.id, ContentKind::Resourcepack, "Faithful.zip", false)
        .unwrap();
    assert!(!disabled.enabled);
    assert!(rp_dir.join("Faithful.zip.disabled").is_file());

    // 2. Modrinth shader install goes into shaderpacks/ and indexes under kind = "shader"
    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        server.uri(),
    );
    let shader_bytes = b"fake-shader-zip";
    let shader_sha = hex::encode(Sha512::digest(shader_bytes));

    Mock::given(method("GET"))
        .and(path("/project/proj_shader/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([{
            "id": "ver_shader_1",
            "project_id": "proj_shader",
            "name": "Complementary 5.3",
            "version_number": "5.3",
            "version_type": "release",
            "date_published": "2025-01-01T00:00:00Z",
            "files": [{
                "url": format!("{}/cdn/complementary.zip", server.uri()),
                "filename": "ComplementaryReimagined.zip",
                "primary": true,
                "size": shader_bytes.len(),
                "hashes": { "sha512": shader_sha }
            }],
            "dependencies": []
        }])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/project/proj_shader"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "proj_shader",
            "slug": "complementary",
            "title": "Complementary Shaders",
            "description": "High quality shaders"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/cdn/complementary.zip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(shader_bytes.to_vec()))
        .mount(&server)
        .await;

    let cancel = CancellationToken::new();
    content
        .install_latest_for_kind(
            &inst.id,
            "proj_shader",
            ContentKind::Shader,
            None,
            "t_shader",
            |_| {},
            &cancel,
        )
        .await
        .unwrap();

    let shaders = content
        .list_local_packs(&inst.id, ContentKind::Shader)
        .unwrap();
    assert_eq!(shaders.len(), 1);
    assert_eq!(shaders[0].name, "Complementary Shaders");
    assert_eq!(shaders[0].project_id.as_deref(), Some("proj_shader"));
    assert!(core
        .paths
        .instance_game_root(&inst.id)
        .join("shaderpacks")
        .join("ComplementaryReimagined.zip")
        .is_file());
}

#[tokio::test]
async fn mod_updates_manual_sha512_subfolders_selective_scope_and_channels() {
    use onyx_core::content::{ModUpdateStatus, ReleaseChannel};

    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "ModUpdatesTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let mods_dir = core.paths.instance_game_root(&inst.id).join("mods");
    std::fs::create_dir_all(&mods_dir).unwrap();

    // Subfolder inside mods/ must be ignored completely.
    let sub_dir = mods_dir.join("1.21.4");
    std::fs::create_dir_all(&sub_dir).unwrap();
    std::fs::write(sub_dir.join("subfolder-ignored.jar"), b"ignored-in-subfolder").unwrap();

    // 1. Manually dropped DISABLED Sodium 0.6.0 JAR (unlinked in SQLite initially).
    let sodium_060_bytes = b"manual-sodium-0.6.0-jar";
    let sodium_060_sha = hex::encode(Sha512::digest(sodium_060_bytes));
    std::fs::write(
        mods_dir.join("sodium-manual-0.6.0.jar.disabled"),
        sodium_060_bytes,
    )
    .unwrap();

    // 2. Manually dropped Lithium 0.14.7 JAR (already up to date).
    let lithium_bytes = b"manual-lithium-0.14.7-jar";
    let lithium_sha = hex::encode(Sha512::digest(lithium_bytes));
    std::fs::write(mods_dir.join("lithium-0.14.7.jar"), lithium_bytes).unwrap();

    // 3. Manually dropped private JAR (not on Modrinth -> Unrecognized).
    let private_bytes = b"private-homemade-mod-jar";
    std::fs::write(mods_dir.join("private-mod-1.0.jar"), private_bytes).unwrap();

    let sodium_065_bytes = b"modrinth-sodium-0.6.5-jar";
    let sodium_065_sha = hex::encode(Sha512::digest(sodium_065_bytes));
    let sodium_070_alpha_bytes = b"modrinth-sodium-0.7.0-alpha-jar";
    let sodium_070_alpha_sha = hex::encode(Sha512::digest(sodium_070_alpha_bytes));

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        server.uri(),
    );

    // Initial sync discovers the 3 root mods (ignoring subfolder).
    let initial_mods = content.list_installed_mods(&inst.id).unwrap();
    assert_eq!(initial_mods.len(), 3);
    let sodium_rec = initial_mods
        .iter()
        .find(|m| m.file_name == "sodium-manual-0.6.0.jar")
        .unwrap();
    assert!(!sodium_rec.enabled);
    assert!(sodium_rec.project_id.is_none());
    let private_rec = initial_mods
        .iter()
        .find(|m| m.file_name == "private-mod-1.0.jar")
        .unwrap();

    // Mock POST /version_files -> resolves Sodium 0.6.0 and Lithium 0.14.7, omits private-mod.
    let mut vf_map = serde_json::Map::new();
    vf_map.insert(
        sodium_060_sha.clone(),
        serde_json::json!({
            "id": "ver_sod_060",
            "project_id": "AANobbMI",
            "name": "Sodium 0.6.0",
            "version_number": "0.6.0+mc1.21.4",
            "version_type": "release",
            "date_published": "2025-01-01T00:00:00Z",
            "files": [{
                "url": format!("{}/cdn/sodium-060.jar", server.uri()),
                "filename": "sodium-0.6.0.jar",
                "primary": true,
                "size": sodium_060_bytes.len(),
                "hashes": { "sha512": sodium_060_sha }
            }],
            "dependencies": []
        }),
    );
    vf_map.insert(
        lithium_sha.clone(),
        serde_json::json!({
            "id": "ver_lit_0147",
            "project_id": "gvQqBUqZ",
            "name": "Lithium 0.14.7",
            "version_number": "0.14.7+mc1.21.4",
            "version_type": "release",
            "date_published": "2025-01-10T00:00:00Z",
            "files": [{
                "url": format!("{}/cdn/lithium.jar", server.uri()),
                "filename": "lithium-0.14.7.jar",
                "primary": true,
                "size": lithium_bytes.len(),
                "hashes": { "sha512": lithium_sha }
            }],
            "dependencies": []
        }),
    );
    Mock::given(method("POST"))
        .and(path("/version_files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vf_map))
        .mount(&server)
        .await;

    // Mock POST /version_files/update -> returns an ALPHA version (0.7.0-alpha.1) for Sodium
    // and the SAME version (0.14.7) for Lithium!
    let mut upd_map = serde_json::Map::new();
    upd_map.insert(
        sodium_060_sha.clone(),
        serde_json::json!({
            "id": "ver_sod_070_alpha",
            "project_id": "AANobbMI",
            "name": "Sodium 0.7.0 Alpha 1",
            "version_number": "0.7.0-alpha.1+mc1.21.4",
            "version_type": "alpha",
            "date_published": "2025-03-01T00:00:00Z",
            "changelog": "## Alpha Notes\n- Experimental Vulkan backend",
            "files": [{
                "url": format!("{}/cdn/sodium-070-alpha.jar", server.uri()),
                "filename": "sodium-0.7.0-alpha.1.jar",
                "primary": true,
                "size": sodium_070_alpha_bytes.len(),
                "hashes": { "sha512": sodium_070_alpha_sha }
            }],
            "dependencies": []
        }),
    );
    upd_map.insert(
        lithium_sha.clone(),
        serde_json::json!({
            "id": "ver_lit_0147",
            "project_id": "gvQqBUqZ",
            "name": "Lithium 0.14.7",
            "version_number": "0.14.7+mc1.21.4",
            "version_type": "release",
            "date_published": "2025-01-10T00:00:00Z",
            "files": [{
                "url": format!("{}/cdn/lithium.jar", server.uri()),
                "filename": "lithium-0.14.7.jar",
                "primary": true,
                "size": lithium_bytes.len(),
                "hashes": { "sha512": lithium_sha }
            }],
            "dependencies": []
        }),
    );
    Mock::given(method("POST"))
        .and(path("/version_files/update"))
        .respond_with(ResponseTemplate::new(200).set_body_json(upd_map))
        .mount(&server)
        .await;

    // Mock GET /project/AANobbMI/version -> has 0.7.0-alpha.1, 0.6.5 (release), and 0.6.0 (release).
    Mock::given(method("GET"))
        .and(path("/project/AANobbMI/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "id": "ver_sod_070_alpha",
                "project_id": "AANobbMI",
                "name": "Sodium 0.7.0 Alpha 1",
                "version_number": "0.7.0-alpha.1+mc1.21.4",
                "version_type": "alpha",
                "date_published": "2025-03-01T00:00:00Z",
                "changelog": "## Alpha Notes\n- Experimental Vulkan backend",
                "files": [{
                    "url": format!("{}/cdn/sodium-070-alpha.jar", server.uri()),
                    "filename": "sodium-0.7.0-alpha.1.jar",
                    "primary": true,
                    "size": sodium_070_alpha_bytes.len(),
                    "hashes": { "sha512": sodium_070_alpha_sha }
                }],
                "dependencies": []
            },
            {
                "id": "ver_sod_065",
                "project_id": "AANobbMI",
                "name": "Sodium 0.6.5",
                "version_number": "0.6.5+mc1.21.4",
                "version_type": "release",
                "date_published": "2025-02-15T00:00:00Z",
                "changelog": "## Fixes\n- Fixed chunk border culling",
                "files": [{
                    "url": format!("{}/cdn/sodium-065.jar", server.uri()),
                    "filename": "sodium-0.6.5.jar",
                    "primary": true,
                    "size": sodium_065_bytes.len(),
                    "hashes": { "sha512": sodium_065_sha }
                }],
                "dependencies": []
            }
        ])))
        .mount(&server)
        .await;

    let cancel = CancellationToken::new();

    // A. Selective check on ONLY the unrecognized private mod:
    let selective = content
        .check_mod_updates(
            &inst.id,
            Some(std::slice::from_ref(&private_rec.id)),
            None,
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(selective.checked_count, 1);
    assert_eq!(selective.unrecognized_count, 1);
    assert_eq!(selective.items[0].status, ModUpdateStatus::Unrecognized);

    // list_installed_mod_versions on unrecognized manual mod returns recognized = false cleanly.
    let unrec_vers = content
        .list_installed_mod_versions(&inst.id, &private_rec.id, &cancel)
        .await
        .unwrap();
    assert!(!unrec_vers.recognized);
    assert!(unrec_vers.versions.is_empty());

    // B. Full check on all mods with default Release channel:
    // Must NOT downgrade stability to 0.7.0-alpha.1, instead picking 0.6.5 (release) with changelog!
    let full = content
        .check_mod_updates(&inst.id, None, None, &cancel)
        .await
        .unwrap();
    assert_eq!(full.checked_count, 3);
    assert_eq!(full.updates_available_count, 1);
    assert_eq!(full.unrecognized_count, 1);

    let sod_item = full
        .items
        .iter()
        .find(|i| i.content_id == sodium_rec.id)
        .unwrap();
    assert_eq!(sod_item.status, ModUpdateStatus::UpdateAvailable);
    assert!(!sod_item.enabled);
    assert_eq!(sod_item.project_id.as_deref(), Some("AANobbMI"));
    let latest_rel = sod_item.latest_version.as_ref().unwrap();
    assert_eq!(latest_rel.version_id, "ver_sod_065");
    assert_eq!(latest_rel.release_type, "release");
    assert_eq!(
        latest_rel.changelog.as_deref(),
        Some("## Fixes\n- Fixed chunk border culling")
    );

    let lit_item = full
        .items
        .iter()
        .find(|i| i.file_name == "lithium-0.14.7.jar")
        .unwrap();
    assert_eq!(lit_item.status, ModUpdateStatus::UpToDate);

    // C. Selective check on Sodium with Alpha channel explicitly requested -> returns 0.7.0-alpha.1!
    let alpha_check = content
        .check_mod_updates(
            &inst.id,
            Some(std::slice::from_ref(&sodium_rec.id)),
            Some(ReleaseChannel::Alpha),
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(alpha_check.updates_available_count, 1);
    assert_eq!(
        alpha_check.items[0]
            .latest_version
            .as_ref()
            .unwrap()
            .version_id,
        "ver_sod_070_alpha"
    );
}

#[tokio::test]
async fn mod_switch_version_preserves_disabled_deps_batch_ops_and_running_guard() {
    use onyx_core::content::ModUpdateApplyInput;

    let server = MockServer::start().await;
    let (_dir, core) = setup_test_core();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "ModSwitchTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let mods_dir = core.paths.instance_game_root(&inst.id).join("mods");
    std::fs::create_dir_all(&mods_dir).unwrap();

    let v1_bytes = b"iris-1.8.0-jar";
    let v1_sha = hex::encode(Sha512::digest(v1_bytes));
    let v2_bytes = b"iris-1.8.4-jar";
    let v2_sha = hex::encode(Sha512::digest(v2_bytes));
    let dep_bytes = b"sodium-dep-0.6.5-jar";
    let dep_sha = hex::encode(Sha512::digest(dep_bytes));

    // Drop manual disabled Iris 1.8.0 JAR
    std::fs::write(mods_dir.join("iris-1.8.0.jar.disabled"), v1_bytes).unwrap();

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        server.uri(),
    );

    let initial = content.list_installed_mods(&inst.id).unwrap();
    assert_eq!(initial.len(), 1);
    let iris_id = initial[0].id.clone();
    assert!(!initial[0].enabled);

    let mut vf_map = serde_json::Map::new();
    vf_map.insert(
        v1_sha.clone(),
        serde_json::json!({
            "id": "ver_iris_180",
            "project_id": "YL57xq9U",
            "name": "Iris 1.8.0",
            "version_number": "1.8.0",
            "version_type": "release",
            "date_published": "2025-01-01T00:00:00Z",
            "files": [{
                "url": format!("{}/cdn/iris-180.jar", server.uri()),
                "filename": "iris-1.8.0.jar",
                "primary": true,
                "size": v1_bytes.len(),
                "hashes": { "sha512": v1_sha }
            }],
            "dependencies": []
        }),
    );
    Mock::given(method("POST"))
        .and(path("/version_files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vf_map))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/project/YL57xq9U/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "id": "ver_iris_184",
                "project_id": "YL57xq9U",
                "name": "Iris 1.8.4",
                "version_number": "1.8.4",
                "version_type": "release",
                "date_published": "2025-02-01T00:00:00Z",
                "changelog": "Added DH compatibility",
                "files": [{
                    "url": format!("{}/cdn/iris-184.jar", server.uri()),
                    "filename": "iris-1.8.4.jar",
                    "primary": true,
                    "size": v2_bytes.len(),
                    "hashes": { "sha512": v2_sha }
                }],
                "dependencies": [
                    { "project_id": "AANobbMI", "version_id": "ver_sod_dep", "dependency_type": "required" }
                ]
            }
        ])))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/version/ver_iris_184"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_iris_184",
            "project_id": "YL57xq9U",
            "name": "Iris 1.8.4",
            "version_number": "1.8.4",
            "version_type": "release",
            "date_published": "2025-02-01T00:00:00Z",
            "changelog": "Added DH compatibility",
            "files": [{
                "url": format!("{}/cdn/iris-184.jar", server.uri()),
                "filename": "iris-1.8.4.jar",
                "primary": true,
                "size": v2_bytes.len(),
                "hashes": { "sha512": v2_sha }
            }],
            "dependencies": [
                { "project_id": "AANobbMI", "version_id": "ver_sod_dep", "dependency_type": "required" }
            ]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/version/ver_sod_dep"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_sod_dep",
            "project_id": "AANobbMI",
            "name": "Sodium 0.6.5",
            "version_number": "0.6.5",
            "version_type": "release",
            "date_published": "2025-02-01T00:00:00Z",
            "files": [{
                "url": format!("{}/cdn/sodium-dep.jar", server.uri()),
                "filename": "sodium-0.6.5.jar",
                "primary": true,
                "size": dep_bytes.len(),
                "hashes": { "sha512": dep_sha }
            }],
            "dependencies": []
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/project/YL57xq9U"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "YL57xq9U",
            "slug": "iris",
            "title": "Iris Shaders",
            "description": "Shaders mod"
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/project/AANobbMI"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "AANobbMI",
            "slug": "sodium",
            "title": "Sodium",
            "description": "Renderer"
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/iris-184.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(v2_bytes.to_vec()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/sodium-dep.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(dep_bytes.to_vec()))
        .mount(&server)
        .await;

    let cancel = CancellationToken::new();

    // 1. Resolve versions + changelog for manual disabled Iris JAR
    let vers_resp = content
        .list_installed_mod_versions(&inst.id, &iris_id, &cancel)
        .await
        .unwrap();
    assert!(vers_resp.recognized);
    assert_eq!(vers_resp.mod_item.project_id.as_deref(), Some("YL57xq9U"));
    assert_eq!(vers_resp.versions.len(), 1);
    assert_eq!(
        vers_resp.versions[0].changelog.as_deref(),
        Some("Added DH compatibility")
    );

    // 2. Switch version to 1.8.4 -> preserves iris_id AND disabled state (.jar.disabled),
    // removes old iris-1.8.0.jar.disabled, and installs required dependency Sodium!
    let switched = content
        .switch_mod_version(
            &inst.id,
            &iris_id,
            "ver_iris_184",
            "task_switch",
            |_| {},
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(switched.primary.id, iris_id);
    assert!(!switched.primary.enabled);
    assert_eq!(switched.primary.file_name, "iris-1.8.4.jar");
    assert_eq!(switched.dependencies.len(), 1);
    assert!(mods_dir.join("iris-1.8.4.jar.disabled").is_file());
    assert!(!mods_dir.join("iris-1.8.0.jar.disabled").exists());
    assert!(mods_dir.join("sodium-0.6.5.jar").is_file());

    let dep_id = switched.dependencies[0].id.clone();

    // 3. Running instance guard -> CoreError::Conflict on mutations
    core.instances
        .set_run_state(&inst.id, InstanceRunState::Running);
    assert!(matches!(
        content.batch_toggle_mods(&inst.id, &[iris_id.clone(), dep_id.clone()], true),
        Err(CoreError::Conflict { .. })
    ));
    assert!(matches!(
        content.batch_remove_mods(&inst.id, std::slice::from_ref(&iris_id), false),
        Err(CoreError::Conflict { .. })
    ));
    assert!(matches!(
        content
            .switch_mod_version(&inst.id, &iris_id, "ver_iris_184", "t2", |_| {}, &cancel)
            .await,
        Err(CoreError::Conflict { .. })
    ));
    assert!(matches!(
        core.content_queue.enqueue_mod_updates(
            content.clone(),
            core.tasks.clone(),
            inst.id.clone(),
            vec![ModUpdateApplyInput {
                content_id: iris_id.clone(),
                title: "Iris".to_string(),
                project_id: "YL57xq9U".to_string(),
                target_version_id: "ver_iris_184".to_string(),
            }],
            None,
        ),
        Err(CoreError::Conflict { .. })
    ));
    core.instances
        .set_run_state(&inst.id, InstanceRunState::Idle);

    // 4. Batch toggle + batch remove
    let toggled = content
        .batch_toggle_mods(&inst.id, &[iris_id.clone(), dep_id.clone()], true)
        .unwrap();
    assert_eq!(toggled.len(), 2);
    assert!(toggled.iter().all(|m| m.enabled));
    assert!(mods_dir.join("iris-1.8.4.jar").is_file());

    let removed_count = content
        .batch_remove_mods(&inst.id, &[iris_id, dep_id], false)
        .unwrap();
    assert_eq!(removed_count, 2);
    assert!(content.list_installed_mods(&inst.id).unwrap().is_empty());
}

fn build_test_mrpack_bytes(
    index_json: &str,
    extra_entries: &[(&str, &[u8])],
) -> Vec<u8> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip.start_file("modrinth.index.json", opts).unwrap();
        zip.write_all(index_json.as_bytes()).unwrap();
        for (name, bytes) in extra_entries {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }
    cursor.into_inner()
}

#[test]
fn mrpack_security_rejects_path_traversal_and_untrusted_hosts() {
    use onyx_core::content::{sanitize_mrpack_rel_path, validate_mrpack_download_url};

    // Valid relative paths
    assert_eq!(
        sanitize_mrpack_rel_path("mods/sodium-0.6.jar").unwrap(),
        "mods/sodium-0.6.jar"
    );
    assert_eq!(
        sanitize_mrpack_rel_path("config\\sub\\app.toml").unwrap(),
        "config/sub/app.toml"
    );

    // Path traversal, absolute paths, drive letters, NUL bytes
    for bad in [
        "",
        "../escape.jar",
        "mods/../../escape.jar",
        "/etc/passwd",
        "\\Windows\\System32\\evil.dll",
        "C:/Windows/evil.exe",
        "mods/./sodium.jar",
        "mods/evil\0.jar",
    ] {
        assert!(
            matches!(sanitize_mrpack_rel_path(bad), Err(CoreError::Validation { .. })),
            "expected rejection for path '{bad}'"
        );
    }

    // Official Modrinth HTTPS whitelist
    for ok in [
        "https://cdn.modrinth.com/data/AANobbMI/versions/1/sodium.jar",
        "https://github.com/user/repo/releases/download/v1/mod.jar",
        "https://raw.githubusercontent.com/user/repo/main/mod.jar",
        "https://gitlab.com/user/repo/-/raw/main/mod.jar",
    ] {
        assert!(
            validate_mrpack_download_url(ok, None).is_ok(),
            "expected allowed URL '{ok}'"
        );
    }

    // Reject HTTP and untrusted hosts
    for bad_url in [
        "http://cdn.modrinth.com/data/AANobbMI/sodium.jar",
        "https://evil.example.com/sodium.jar",
        "file:///C:/Windows/win.ini",
    ] {
        assert!(
            matches!(
                validate_mrpack_download_url(bad_url, None),
                Err(CoreError::Validation { .. })
            ),
            "expected rejected URL '{bad_url}'"
        );
    }

    // Reject archive containing path traversal in overrides/
    let (dir, core) = setup_test_core();
    let bad_index = serde_json::json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": "1.0.0",
        "name": "EvilPack",
        "files": [],
        "dependencies": { "minecraft": "1.21.4" }
    })
    .to_string();
    let bad_mrpack = build_test_mrpack_bytes(&bad_index, &[("overrides/../outside.txt", b"pwn")]);
    let bad_path = dir.path().join("evil.mrpack");
    std::fs::write(&bad_path, bad_mrpack).unwrap();

    let err = core
        .content
        .mrpack_inspect_file(&bad_path.to_string_lossy())
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { .. }));
}

#[tokio::test]
async fn mrpack_import_env_client_overrides_and_incremental_update_preserves_user_files() {
    use onyx_core::content::{
        ContentService, MrpackImportInput, MrpackOptionalPolicy, MrpackUpdateInput, ReleaseChannel,
    };
    use onyx_core::instance::InstanceRunState;
    use sha2::{Digest, Sha512};

    let (dir, core) = setup_test_core();
    let server = MockServer::start().await;
    let base = server.uri();

    let sodium_bytes = b"sodium-v1-jar-bytes";
    let zoomify_bytes = b"zoomify-optional-jar-bytes";
    let lithium_bytes = b"lithium-v2-jar-bytes";
    let sodium_sha512 = hex::encode(Sha512::digest(sodium_bytes));
    let zoomify_sha512 = hex::encode(Sha512::digest(zoomify_bytes));
    let lithium_sha512 = hex::encode(Sha512::digest(lithium_bytes));

    let v1_index = serde_json::json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": "1.0.0",
        "name": "Onyx Pack",
        "summary": "Pack v1",
        "files": [
            {
                "path": "mods/sodium.jar",
                "hashes": { "sha512": sodium_sha512 },
                "env": { "client": "required", "server": "unsupported" },
                "downloads": [format!("{base}/cdn/sodium.jar")],
                "fileSize": sodium_bytes.len()
            },
            {
                "path": "mods/zoomify.jar",
                "hashes": { "sha512": zoomify_sha512 },
                "env": { "client": "optional", "server": "unsupported" },
                "downloads": [format!("{base}/cdn/zoomify.jar")],
                "fileSize": zoomify_bytes.len()
            },
            {
                "path": "mods/server-only.jar",
                "hashes": { "sha512": lithium_sha512 },
                "env": { "client": "unsupported", "server": "required" },
                "downloads": [format!("{base}/cdn/server-only.jar")],
                "fileSize": 10
            }
        ],
        "dependencies": {
            "minecraft": "1.21.1",
            "fabric-loader": "0.16.5"
        }
    })
    .to_string();

    let v1_mrpack = build_test_mrpack_bytes(
        &v1_index,
        &[
            ("overrides/config/shared.toml", b"from=overrides-v1"),
            ("client-overrides/config/shared.toml", b"from=client-overrides-v1"),
            ("overrides/config/v1-only.toml", b"legacy=true"),
        ],
    );
    let v1_mrpack_sha512 = hex::encode(Sha512::digest(&v1_mrpack));

    // Also verify mrpack_inspect_file on local file
    let v1_local = dir.path().join("pack-v1.mrpack");
    std::fs::write(&v1_local, &v1_mrpack).unwrap();

    let v2_index = serde_json::json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": "2.0.0",
        "name": "Onyx Pack",
        "summary": "Pack v2",
        "files": [
            {
                "path": "mods/sodium.jar",
                "hashes": { "sha512": sodium_sha512 },
                "env": { "client": "required", "server": "unsupported" },
                "downloads": [format!("{base}/cdn/sodium.jar")],
                "fileSize": sodium_bytes.len()
            },
            {
                "path": "mods/lithium.jar",
                "hashes": { "sha512": lithium_sha512 },
                "env": { "client": "required", "server": "required" },
                "downloads": [format!("{base}/cdn/lithium.jar")],
                "fileSize": lithium_bytes.len()
            }
        ],
        "dependencies": {
            "minecraft": "1.21.4",
            "fabric-loader": "0.16.10"
        }
    })
    .to_string();

    let v2_mrpack = build_test_mrpack_bytes(
        &v2_index,
        &[("overrides/config/shared.toml", b"from=overrides-v2")],
    );
    let v2_mrpack_sha512 = hex::encode(Sha512::digest(&v2_mrpack));

    Mock::given(method("GET"))
        .and(path("/cdn/sodium.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(sodium_bytes.to_vec()))
        .expect(1) // Downloaded only once (v1); v2 reuses unchanged file!
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/zoomify.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(zoomify_bytes.to_vec()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/lithium.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(lithium_bytes.to_vec()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/pack-v1.mrpack"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(v1_mrpack.clone()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/pack-v2.mrpack"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(v2_mrpack.clone()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/version/ver_pack_1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_pack_1",
            "project_id": "proj_onyx_pack",
            "version_number": "1.0.0",
            "files": [{
                "url": format!("{base}/cdn/pack-v1.mrpack"),
                "filename": "onyx-pack-1.0.0.mrpack",
                "primary": true,
                "hashes": { "sha512": v1_mrpack_sha512 }
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/version/ver_pack_2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_pack_2",
            "project_id": "proj_onyx_pack",
            "version_number": "2.0.0",
            "files": [{
                "url": format!("{base}/cdn/pack-v2.mrpack"),
                "filename": "onyx-pack-2.0.0.mrpack",
                "primary": true,
                "hashes": { "sha512": v2_mrpack_sha512 }
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/project/proj_onyx_pack/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "id": "ver_pack_2",
                "project_id": "proj_onyx_pack",
                "version_number": "2.0.0",
                "name": "Onyx Pack 2.0.0",
                "version_type": "release",
                "date_published": "2026-06-01T00:00:00Z",
                "changelog": "Updated to 1.21.4 and added Lithium.",
                "dependencies": [],
                "files": [{
                    "url": format!("{base}/cdn/pack-v2.mrpack"),
                    "filename": "onyx-pack-2.0.0.mrpack",
                    "primary": true,
                    "size": v2_mrpack.len(),
                    "hashes": { "sha512": v2_mrpack_sha512 }
                }]
            },
            {
                "id": "ver_pack_1",
                "project_id": "proj_onyx_pack",
                "version_number": "1.0.0",
                "name": "Onyx Pack 1.0.0",
                "version_type": "release",
                "date_published": "2026-05-01T00:00:00Z",
                "changelog": "Initial release.",
                "dependencies": [],
                "files": [{
                    "url": format!("{base}/cdn/pack-v1.mrpack"),
                    "filename": "onyx-pack-1.0.0.mrpack",
                    "primary": true,
                    "size": v1_mrpack.len(),
                    "hashes": { "sha512": v1_mrpack_sha512 }
                }]
            }
        ])))
        .mount(&server)
        .await;

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        format!("{base}/v2"),
    )
    .with_mrpack_test_allowed_host("127.0.0.1");

    // 1. Inspect local .mrpack
    let inspected = content
        .mrpack_inspect_file(&v1_local.to_string_lossy())
        .unwrap();
    assert_eq!(inspected.name, "Onyx Pack");
    assert_eq!(inspected.minecraft_version, "1.21.1");
    assert_eq!(inspected.loader, LoaderKind::Fabric);
    assert_eq!(inspected.loader_version.as_deref(), Some("0.16.5"));
    assert_eq!(inspected.required_files_count, 1);
    assert_eq!(inspected.optional_files.len(), 1);
    assert_eq!(inspected.unsupported_files_count, 1);
    assert_eq!(inspected.overrides_count, 3);

    // 2. Install directly from Modrinth with optionalPolicy = Disable
    let imported = content
        .mrpack_install_from_modrinth(
            "proj_onyx_pack",
            Some("ver_pack_1"),
            MrpackImportInput {
                optional_policy: Some(MrpackOptionalPolicy::Disable),
                ..Default::default()
            },
            "task-mrpack-import",
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();

    let inst_id = imported.manifest.id.clone();
    let game_root = core.paths.instance_game_root(&inst_id);
    assert_eq!(imported.files_downloaded, 2);
    assert_eq!(imported.unsupported_skipped, 1);
    assert_eq!(imported.overrides_applied, 3);
    assert!(game_root.join("mods/sodium.jar").is_file());
    assert!(game_root.join("mods/zoomify.jar.disabled").is_file());
    assert!(!game_root.join("mods/server-only.jar").exists());
    // client-overrides must win over overrides
    assert_eq!(
        std::fs::read_to_string(game_root.join("config/shared.toml")).unwrap(),
        "from=client-overrides-v1"
    );
    assert!(game_root.join("config/v1-only.toml").is_file());
    let managed = imported.manifest.managed_pack.as_ref().unwrap();
    assert_eq!(managed.project_id.as_deref(), Some("proj_onyx_pack"));
    assert_eq!(managed.version_id.as_deref(), Some("ver_pack_1"));

    // 3. User manually adds a custom mod and custom config
    std::fs::write(game_root.join("mods/user-custom.jar"), b"my-custom-mod").unwrap();
    std::fs::write(game_root.join("config/user-custom.txt"), b"keep-me").unwrap();

    // 4. Check for modpack update
    let check = content
        .mrpack_check_update(&inst_id, Some(ReleaseChannel::Release), &CancellationToken::new())
        .await
        .unwrap();
    assert!(check.update_available);
    assert_eq!(
        check.latest_version.as_ref().unwrap().version_id,
        "ver_pack_2"
    );

    // 5. Running guard blocks update
    core.instances
        .set_run_state(&inst_id, InstanceRunState::Running);
    let conflict = content
        .mrpack_update_instance(
            &inst_id,
            MrpackUpdateInput::default(),
            "task-mrpack-conflict",
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(matches!(conflict, CoreError::Conflict { .. }));
    core.instances
        .set_run_state(&inst_id, InstanceRunState::Idle);

    // 6. Incremental update to v2
    let updated = content
        .mrpack_update_instance(
            &inst_id,
            MrpackUpdateInput {
                target_version_id: Some("ver_pack_2".to_string()),
                ..Default::default()
            },
            "task-mrpack-update",
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();

    assert_eq!(updated.unchanged_count, 1); // sodium.jar reused without re-downloading
    assert_eq!(updated.added_count, 1); // lithium.jar added
    assert_eq!(updated.removed_count, 2); // zoomify.jar.disabled + config/v1-only.toml removed
    assert!(game_root.join("mods/sodium.jar").is_file());
    assert!(game_root.join("mods/lithium.jar").is_file());
    assert!(!game_root.join("mods/zoomify.jar.disabled").exists());
    assert!(!game_root.join("config/v1-only.toml").exists());
    assert_eq!(
        std::fs::read_to_string(game_root.join("config/shared.toml")).unwrap(),
        "from=overrides-v2"
    );
    // User-added files MUST remain untouched
    assert!(game_root.join("mods/user-custom.jar").is_file());
    assert_eq!(
        std::fs::read_to_string(game_root.join("config/user-custom.txt")).unwrap(),
        "keep-me"
    );
    assert_eq!(updated.manifest.minecraft_version, "1.21.4");
    assert_eq!(updated.manifest.loader_version.as_deref(), Some("0.16.10"));
    assert_eq!(
        updated.manifest.managed_pack.as_ref().unwrap().version_number,
        "2.0.0"
    );
}

#[tokio::test]
async fn mrpack_search_and_export_instance_resolves_modrinth_and_packs_overrides() {
    use onyx_core::content::{
        ContentService, ModSearchSort, ModpackSearchQuery, MrpackExportInput,
    };
    use sha2::{Digest, Sha512};
    use std::io::Read;

    let (dir, core) = setup_test_core();
    let server = MockServer::start().await;
    let base = server.uri();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "ExportPack".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: Some("Custom Fabric pack".to_string()),
        })
        .unwrap();

    let game_root = core.paths.instance_game_root(&inst.id);
    let sodium_bytes = b"export-sodium-bytes";
    let sodium_sha512 = hex::encode(Sha512::digest(sodium_bytes));
    std::fs::create_dir_all(game_root.join("mods")).unwrap();
    std::fs::create_dir_all(game_root.join("config")).unwrap();
    std::fs::create_dir_all(game_root.join("logs")).unwrap();
    std::fs::write(game_root.join("mods/sodium.jar"), sodium_bytes).unwrap();
    std::fs::write(game_root.join("mods/custom-local.jar"), b"private-mod").unwrap();
    std::fs::write(game_root.join("config/my-pack.toml"), b"enabled=true").unwrap();
    std::fs::write(game_root.join("logs/latest.log"), b"should-be-excluded").unwrap();

    Mock::given(method("GET"))
        .and(path("/v2/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "hits": [{
                "project_id": "1KVo5zza",
                "slug": "fabulously-optimized",
                "title": "Fabulously Optimized",
                "description": "Fast Fabric modpack",
                "icon_url": null,
                "author": "robotkoer",
                "downloads": 9000000,
                "categories": ["optimization"]
            }],
            "total_hits": 1,
            "offset": 0,
            "limit": 20
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/v2/version_files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            sodium_sha512.clone(): {
                "files": [{
                    "url": "https://cdn.modrinth.com/data/AANobbMI/versions/1/sodium.jar",
                    "hashes": { "sha512": sodium_sha512.clone() }
                }]
            }
        })))
        .mount(&server)
        .await;

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        format!("{base}/v2"),
    );

    // Search modpacks
    let search = content
        .mrpack_search_modpacks(
            &ModpackSearchQuery {
                query: "fabulously".to_string(),
                minecraft_version: Some("1.21.4".to_string()),
                loader: Some(LoaderKind::Fabric),
                offset: 0,
                limit: 20,
                sort: ModSearchSort::Downloads,
                categories: Vec::new(),
                open_source_only: false,
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(search.hits.len(), 1);
    assert_eq!(search.hits[0].slug, "fabulously-optimized");

    // Export instance to .mrpack
    let out_file = dir.path().join("exported.mrpack");
    let exported = content
        .mrpack_export_instance(
            &inst.id,
            MrpackExportInput {
                output_path: out_file.to_string_lossy().to_string(),
                name: Some("ExportPack".to_string()),
                version_id: "1.0.0".to_string(),
                summary: None,
                include_paths: None,
                exclude_paths: None,
            },
            "task-mrpack-export",
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();

    assert_eq!(exported.indexed_files_count, 1);
    assert_eq!(exported.overrides_files_count, 2); // custom-local.jar + config/my-pack.toml
    assert!(exported.total_size_bytes > 0);

    // Inspect exported zip contents
    let file = std::fs::File::open(&out_file).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let mut idx_raw = String::new();
    zip.by_name("modrinth.index.json")
        .unwrap()
        .read_to_string(&mut idx_raw)
        .unwrap();
    let idx: serde_json::Value = serde_json::from_str(&idx_raw).unwrap();
    assert_eq!(idx["formatVersion"], 1);
    assert_eq!(idx["dependencies"]["minecraft"], "1.21.4");
    assert_eq!(idx["dependencies"]["fabric-loader"], "0.16.10");
    assert_eq!(idx["files"].as_array().unwrap().len(), 1);
    assert_eq!(idx["files"][0]["path"], "mods/sodium.jar");
    assert!(zip.by_name("overrides/mods/custom-local.jar").is_ok());
    assert!(zip.by_name("overrides/config/my-pack.toml").is_ok());
    assert!(zip.by_name("overrides/logs/latest.log").is_err());
}

fn make_test_png(width: u32, height: u32, fill: [u8; 4]) -> Vec<u8> {
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for chunk in rgba.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&fill);
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&rgba).unwrap();
    }
    out
}

#[tokio::test]
async fn skins_png_validation_legacy_conversion_previews_and_local_library() {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64_STD;
    use onyx_core::auth::{SkinVariant, normalize_skin_png};

    let (dir, core) = setup_test_core();

    // 1. Validate dimensions & legacy 64x32 -> 64x64 conversion
    let bad_png = make_test_png(32, 32, [255, 0, 0, 255]);
    assert!(matches!(
        normalize_skin_png(&bad_png),
        Err(CoreError::Validation { .. })
    ));

    let modern_png = make_test_png(64, 64, [30, 144, 255, 255]);
    let norm_modern = normalize_skin_png(&modern_png).unwrap();
    assert!(!norm_modern.converted_from_legacy);
    assert_eq!(norm_modern.rgba64.len(), 64 * 64 * 4);

    let legacy_png = make_test_png(64, 32, [10, 200, 120, 255]);
    let norm_legacy = normalize_skin_png(&legacy_png).unwrap();
    assert!(norm_legacy.converted_from_legacy);
    assert_eq!(norm_legacy.rgba64.len(), 64 * 64 * 4);
    // Left arm front region (36, 52) must have been populated by mirroring right arm
    let idx = ((52 * 64 + 36) * 4) as usize;
    assert_eq!(&norm_legacy.rgba64[idx..idx + 4], &[10, 200, 120, 255]);

    // 2. Preview file (returns textureBase64, avatarBase64, previewFrontBase64)
    let legacy_file = dir.path().join("legacy_steve.png");
    std::fs::write(&legacy_file, &legacy_png).unwrap();
    let preview = core
        .auth
        .preview_skin_file(&legacy_file, SkinVariant::Slim)
        .unwrap();
    assert!(preview.converted_from_legacy);
    assert_eq!(preview.variant, SkinVariant::Slim);
    assert!(BASE64_STD.decode(&preview.texture_base64).unwrap().starts_with(b"\x89PNG"));
    assert!(BASE64_STD.decode(&preview.avatar_base64).unwrap().starts_with(b"\x89PNG"));
    assert!(BASE64_STD.decode(&preview.preview_front_base64).unwrap().starts_with(b"\x89PNG"));

    // 3. Local skin library CRUD
    let added = core
        .auth
        .add_local_skin("Retro Steve", &legacy_file, SkinVariant::Classic)
        .unwrap();
    assert_eq!(added.name, "Retro Steve");
    assert!(added.converted_from_legacy);
    assert!(std::path::Path::new(&added.file_path).is_file());

    let listed = core.auth.list_local_skins().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, added.id);

    let updated = core
        .auth
        .update_local_skin(&added.id, Some("Retro Alex"), Some(SkinVariant::Slim))
        .unwrap();
    assert_eq!(updated.name, "Retro Alex");
    assert_eq!(updated.variant, SkinVariant::Slim);

    // 4. Offline account visual skin association + rejection of Mojang API calls
    let offline = core.auth.add_offline_account("SteveLocal").unwrap();
    let with_skin = core
        .auth
        .set_offline_account_skin(&offline.id, Some(&legacy_file), SkinVariant::Slim)
        .unwrap();
    assert!(with_skin.skin_path.is_some());
    assert_eq!(with_skin.skin_variant, SkinVariant::Slim);

    let visuals = core
        .auth
        .get_account_visuals(&offline.id, &CancellationToken::new())
        .await
        .unwrap();
    assert!(visuals.skin_preview.is_some());

    assert!(matches!(
        core.auth
            .upload_skin(
                &offline.id,
                &legacy_file,
                SkinVariant::Classic,
                &CancellationToken::new(),
            )
            .await,
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        core.auth
            .reset_skin(&offline.id, &CancellationToken::new())
            .await,
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        core.auth
            .set_cape(&offline.id, Some("cape1"), &CancellationToken::new())
            .await,
        Err(CoreError::Validation { .. })
    ));

    let cleared = core
        .auth
        .set_offline_account_skin(&offline.id, None, SkinVariant::Classic)
        .unwrap();
    assert!(cleared.skin_path.is_none());

    core.auth.remove_local_skin(&added.id).unwrap();
    assert!(core.auth.list_local_skins().unwrap().is_empty());
}

#[tokio::test]
async fn skins_and_capes_mojang_upload_reset_equip_remove_and_visuals() {
    use onyx_core::auth::{AuthEndpoints, AuthService, SkinVariant};

    let (dir, core) = setup_test_core();
    let server = MockServer::start().await;
    let base = server.uri();

    let skin_v1_png = make_test_png(64, 64, [80, 120, 220, 255]);
    let skin_v2_png = make_test_png(64, 32, [220, 80, 100, 255]);
    let cape_png = make_test_png(64, 32, [240, 200, 40, 255]);

    Mock::given(method("POST"))
        .and(path("/devicecode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "device_code": "dev1",
            "user_code": "SKIN-1234",
            "verification_uri": "https://microsoft.com/link",
            "expires_in": 900,
            "interval": 1
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "msa_tok",
            "refresh_token": "msa_ref",
            "expires_in": 3600
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/xbl"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "Token": "xbl_tok",
            "DisplayClaims": { "xui": [{ "uhs": "uhs_skin" }] }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/xsts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "Token": "xsts_tok",
            "DisplayClaims": { "xui": [{ "uhs": "uhs_skin" }] }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/mc_login"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "mc_jwt_skin",
            "expires_in": 86400
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/entitlements"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "items": [{ "name": "product_minecraft" }, { "name": "game_minecraft" }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/textures/skin_v1.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(skin_v1_png.clone()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/textures/skin_v2.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(skin_v2_png.clone()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/textures/cape_migrator.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(cape_png.clone()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/textures/cape_pan.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(cape_png.clone()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/profile"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "abcdef0123456789abcdef0123456789",
            "name": "SkinTester",
            "skins": [{
                "state": "ACTIVE",
                "url": format!("{base}/textures/skin_v1.png"),
                "variant": "CLASSIC"
            }],
            "capes": [
                {
                    "id": "cape_migrator",
                    "state": "INACTIVE",
                    "url": format!("{base}/textures/cape_migrator.png"),
                    "alias": "Migrator"
                },
                {
                    "id": "cape_pan",
                    "state": "ACTIVE",
                    "url": format!("{base}/textures/cape_pan.png"),
                    "alias": "Pan"
                }
            ]
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/profile/skins"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "abcdef0123456789abcdef0123456789",
            "name": "SkinTester",
            "skins": [{
                "state": "ACTIVE",
                "url": format!("{base}/textures/skin_v2.png"),
                "variant": "SLIM"
            }],
            "capes": [
                {
                    "id": "cape_migrator",
                    "state": "INACTIVE",
                    "url": format!("{base}/textures/cape_migrator.png"),
                    "alias": "Migrator"
                },
                {
                    "id": "cape_pan",
                    "state": "ACTIVE",
                    "url": format!("{base}/textures/cape_pan.png"),
                    "alias": "Pan"
                }
            ]
        })))
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path("/profile/capes/active"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "abcdef0123456789abcdef0123456789",
            "name": "SkinTester",
            "skins": [{
                "state": "ACTIVE",
                "url": format!("{base}/textures/skin_v2.png"),
                "variant": "SLIM"
            }],
            "capes": [
                {
                    "id": "cape_migrator",
                    "state": "ACTIVE",
                    "url": format!("{base}/textures/cape_migrator.png"),
                    "alias": "Migrator"
                },
                {
                    "id": "cape_pan",
                    "state": "INACTIVE",
                    "url": format!("{base}/textures/cape_pan.png"),
                    "alias": "Pan"
                }
            ]
        })))
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/profile/capes/active"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "abcdef0123456789abcdef0123456789",
            "name": "SkinTester",
            "skins": [{
                "state": "ACTIVE",
                "url": format!("{base}/textures/skin_v2.png"),
                "variant": "SLIM"
            }],
            "capes": [
                {
                    "id": "cape_migrator",
                    "state": "INACTIVE",
                    "url": format!("{base}/textures/cape_migrator.png"),
                    "alias": "Migrator"
                },
                {
                    "id": "cape_pan",
                    "state": "INACTIVE",
                    "url": format!("{base}/textures/cape_pan.png"),
                    "alias": "Pan"
                }
            ]
        })))
        .mount(&server)
        .await;

    Mock::given(method("DELETE"))
        .and(path("/profile/skins/active"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;

    let auth = AuthService::with_endpoints(
        core.paths.clone(),
        core.secrets.clone(),
        core.net.clone(),
        "test-client".to_string(),
        AuthEndpoints {
            msa_authorize_url: format!("{base}/authorize"),
            msa_token_url: format!("{base}/token"),
            msa_device_code_url: format!("{base}/devicecode"),
            xbox_user_auth_url: format!("{base}/xbl"),
            xbox_xsts_auth_url: format!("{base}/xsts"),
            mc_launcher_login_url: format!("{base}/mc_login"),
            mc_entitlements_url: format!("{base}/entitlements"),
            mc_profile_url: format!("{base}/profile"),
            ..AuthEndpoints::default()
        },
    );

    let acc = auth
        .login_msa_device_code(|_| {}, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(acc.capes.len(), 2);
    assert_eq!(acc.active_cape_id.as_deref(), Some("cape_pan"));

    // Upload legacy 64x32 skin as Slim
    let upload_file = dir.path().join("upload_slim.png");
    std::fs::write(&upload_file, &skin_v2_png).unwrap();
    let after_upload = auth
        .upload_skin(
            &acc.id,
            &upload_file,
            SkinVariant::Slim,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(after_upload.skin_variant, SkinVariant::Slim);
    assert!(after_upload.skin_path.is_some());

    // Equip Migrator cape
    let after_equip = auth
        .set_cape(&acc.id, Some("cape_migrator"), &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(after_equip.active_cape_id.as_deref(), Some("cape_migrator"));

    // Remove cape
    let after_remove = auth
        .set_cape(&acc.id, None, &CancellationToken::new())
        .await
        .unwrap();
    assert!(after_remove.active_cape_id.is_none());

    // Reset skin (204 fallback -> GET /profile)
    let after_reset = auth
        .reset_skin(&acc.id, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(after_reset.skin_variant, SkinVariant::Classic);

    // Account visuals include both skin and cape previews
    let visuals = auth
        .get_account_visuals(&acc.id, &CancellationToken::new())
        .await
        .unwrap();
    assert!(visuals.skin_preview.is_some());
    assert_eq!(visuals.capes.len(), 2);
    assert!(visuals.capes[0].texture_base64.is_some());
    assert!(visuals.capes[0].preview_base64.is_some());
}

#[tokio::test]
async fn skins_online_catalog_player_lookup_https_guard_import_and_apply() {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64_STD;
    use onyx_core::auth::{
        AuthEndpoints, AuthService, OnlineSkinSearchQuery, OnlineSkinSort, SkinVariant,
        validate_online_skin_url,
    };

    // 1. Strict HTTPS validation in production mode
    assert!(
        validate_online_skin_url("https://textures.minecraft.net/texture/abc123", false).is_ok()
    );
    for bad in [
        "",
        "http://textures.minecraft.net/texture/abc123",
        "file:///C:/skin.png",
        "not-a-url",
    ] {
        assert!(
            matches!(
                validate_online_skin_url(bad, false),
                Err(CoreError::Validation { .. })
            ),
            "expected HTTPS guard rejection for '{bad}'"
        );
    }

    let (_dir, core) = setup_test_core();
    let server = MockServer::start().await;
    let base = server.uri();

    let knight_png = make_test_png(64, 64, [180, 180, 210, 255]);
    let notch_legacy_png = make_test_png(64, 32, [210, 160, 120, 255]);

    Mock::given(method("GET"))
        .and(path("/v2/skins/popular"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "skins": [
                {
                    "uuid": "skin_uuid_knight",
                    "shortId": "kni123",
                    "name": "Silver Knight",
                    "texture": "hash_knight",
                    "timestamp": 1796141750265u64
                },
                {
                    "uuid": "skin_uuid_unnamed",
                    "shortId": "unm456",
                    "name": null,
                    "texture": "hash_unnamed",
                    "timestamp": 1796141750000u64
                }
            ],
            "pagination": { "next": { "after": "skin_uuid_unnamed" } }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/skins/skin_uuid_knight"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "skin": {
                "uuid": "skin_uuid_knight",
                "shortId": "kni123",
                "name": "Silver Knight",
                "variant": "slim",
                "texture": {
                    "hash": { "skin": "hash_knight" },
                    "url": { "skin": format!("{base}/textures/knight.png") }
                },
                "tags": [{ "tag": "armor" }, { "tag": "medieval" }],
                "views": 420
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/textures/knight.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(knight_png.clone()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/textures/notch.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(notch_legacy_png.clone()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/users/profiles/minecraft/Notch"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "069a79f444e94726a5befca90e38aaf5",
            "name": "Notch"
        })))
        .mount(&server)
        .await;

    let textures_payload = BASE64_STD.encode(
        serde_json::json!({
            "textures": {
                "SKIN": {
                    "url": format!("{base}/textures/notch.png"),
                    "metadata": { "model": "classic" }
                },
                "CAPE": {
                    "url": format!("{base}/textures/notch_cape.png")
                }
            }
        })
        .to_string(),
    );

    Mock::given(method("GET"))
        .and(path(
            "/session/minecraft/profile/069a79f444e94726a5befca90e38aaf5",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "069a79f444e94726a5befca90e38aaf5",
            "name": "Notch",
            "properties": [{
                "name": "textures",
                "value": textures_payload
            }]
        })))
        .mount(&server)
        .await;

    let auth = AuthService::with_endpoints(
        core.paths.clone(),
        core.secrets.clone(),
        core.net.clone(),
        "test-client".to_string(),
        AuthEndpoints {
            mineskin_base_url: format!("{base}/v2"),
            mojang_api_base_url: base.clone(),
            mojang_session_base_url: base.clone(),
            allow_http_skin_urls_for_tests: true,
            ..AuthEndpoints::default()
        },
    );

    // 2. Catalog search with namedOnly = true filters out null-named skin
    let search = auth
        .search_online_skins(
            &OnlineSkinSearchQuery {
                query: Some("knight".to_string()),
                sort: OnlineSkinSort::Popular,
                after: None,
                limit: 24,
                named_only: true,
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(search.skins.len(), 1);
    assert_eq!(search.skins[0].uuid, "skin_uuid_knight");
    assert_eq!(
        search.skins[0].texture_url,
        "https://textures.minecraft.net/texture/hash_knight"
    );
    assert_eq!(search.next_cursor.as_deref(), Some("skin_uuid_unnamed"));

    // 3. Online skin detail + preview
    let detail = auth
        .get_online_skin_detail("skin_uuid_knight", &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(detail.variant, SkinVariant::Slim);
    assert_eq!(detail.views, 420);
    assert_eq!(detail.tags, vec!["armor".to_string(), "medieval".to_string()]);
    assert!(!detail.preview.avatar_base64.is_empty());
    assert!(!detail.preview.preview_front_base64.is_empty());

    // 4. Mojang player lookup (Notch with legacy 64x32 auto-converted)
    let player = auth
        .lookup_player_skin("Notch", &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(player.username, "Notch");
    assert_eq!(player.uuid, "069a79f444e94726a5befca90e38aaf5");
    assert_eq!(player.variant, SkinVariant::Classic);
    assert!(player.cape_url.is_some());
    assert!(player.preview.converted_from_legacy);

    // 5. Import online skin directly into local library
    let imported = auth
        .import_online_skin_to_library(
            "Silver Knight",
            &format!("{base}/textures/knight.png"),
            SkinVariant::Slim,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(imported.name, "Silver Knight");
    assert_eq!(imported.variant, SkinVariant::Slim);
    assert!(std::path::Path::new(&imported.file_path).is_file());

    // 6. Apply online skin directly to Offline account + save to library in one call
    let offline = auth.add_offline_account("KnightLocal").unwrap();
    let applied = auth
        .apply_online_skin_to_account(
            &offline.id,
            &format!("{base}/textures/notch.png"),
            SkinVariant::Classic,
            true,
            Some("Notch Copy"),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(applied.account.skin_path.is_some());
    assert_eq!(
        applied.saved_skin.as_ref().unwrap().name,
        "Notch Copy"
    );
    assert_eq!(auth.list_local_skins().unwrap().len(), 2);
}

#[tokio::test]
async fn mod_dependency_analysis_bidirectional_conflicts_optional_install_and_instance_audit() {
    use onyx_core::content::{
        ContentInstallTarget, ContentKind, ContentQueueStatus, ContentService,
        ModConflictDirection, ReleaseChannel,
    };
    use sha2::{Digest, Sha512};

    let (_dir, core) = setup_test_core();
    let server = MockServer::start().await;
    let base = server.uri();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "DepsConflictTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let mod_a_bytes = b"mod-a-bytes";
    let mod_b_bytes = b"mod-b-bytes";
    let req_lib_bytes = b"req-lib-bytes";
    let opt_addon_bytes = b"opt-addon-bytes";
    let opt_req_bytes = b"opt-req-bytes";

    let mod_a_sha = hex::encode(Sha512::digest(mod_a_bytes));
    let mod_b_sha = hex::encode(Sha512::digest(mod_b_bytes));
    let req_lib_sha = hex::encode(Sha512::digest(req_lib_bytes));
    let opt_addon_sha = hex::encode(Sha512::digest(opt_addon_bytes));
    let opt_req_sha = hex::encode(Sha512::digest(opt_req_bytes));

    // Installed Mod A declares incompatibility with Mod B
    Mock::given(method("GET"))
        .and(path("/v2/version/ver_a"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_a",
            "project_id": "proj_a",
            "version_number": "1.0.0",
            "name": "Mod A 1.0",
            "version_type": "release",
            "date_published": "2026-01-01T00:00:00Z",
            "dependencies": [
                { "project_id": "proj_b", "version_id": null, "dependency_type": "incompatible" }
            ],
            "files": [{
                "url": format!("{base}/cdn/mod-a.jar"),
                "filename": "mod-a-1.0.jar",
                "primary": true,
                "size": mod_a_bytes.len(),
                "hashes": { "sha512": mod_a_sha }
            }]
        })))
        .mount(&server)
        .await;

    // Incoming Mod B requires req_lib, suggests opt_addon, and is mutually incompatible with Mod A
    Mock::given(method("GET"))
        .and(path("/v2/version/ver_b"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_b",
            "project_id": "proj_b",
            "version_number": "2.0.0",
            "name": "Mod B 2.0",
            "version_type": "release",
            "date_published": "2026-02-01T00:00:00Z",
            "dependencies": [
                { "project_id": "proj_req", "version_id": "ver_req", "dependency_type": "required" },
                { "project_id": "proj_opt", "version_id": "ver_opt", "dependency_type": "optional" },
                { "project_id": "proj_a", "version_id": null, "dependency_type": "incompatible" }
            ],
            "files": [{
                "url": format!("{base}/cdn/mod-b.jar"),
                "filename": "mod-b-2.0.jar",
                "primary": true,
                "size": mod_b_bytes.len(),
                "hashes": { "sha512": mod_b_sha }
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/version/ver_req"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_req",
            "project_id": "proj_req",
            "version_number": "1.1.0",
            "name": "Required Lib 1.1",
            "version_type": "release",
            "date_published": "2026-01-10T00:00:00Z",
            "dependencies": [],
            "files": [{
                "url": format!("{base}/cdn/req-lib.jar"),
                "filename": "req-lib-1.1.jar",
                "primary": true,
                "size": req_lib_bytes.len(),
                "hashes": { "sha512": req_lib_sha }
            }]
        })))
        .mount(&server)
        .await;

    // Optional addon has its own required dependency (proj_opt_req)
    Mock::given(method("GET"))
        .and(path("/v2/version/ver_opt"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_opt",
            "project_id": "proj_opt",
            "version_number": "0.9.0",
            "name": "Optional Addon 0.9",
            "version_type": "release",
            "date_published": "2026-01-15T00:00:00Z",
            "dependencies": [
                { "project_id": "proj_opt_req", "version_id": "ver_opt_req", "dependency_type": "required" }
            ],
            "files": [{
                "url": format!("{base}/cdn/opt-addon.jar"),
                "filename": "opt-addon-0.9.jar",
                "primary": true,
                "size": opt_addon_bytes.len(),
                "hashes": { "sha512": opt_addon_sha }
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/version/ver_opt_req"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_opt_req",
            "project_id": "proj_opt_req",
            "version_number": "1.0.0",
            "name": "Opt Required Core",
            "version_type": "release",
            "date_published": "2026-01-12T00:00:00Z",
            "dependencies": [],
            "files": [{
                "url": format!("{base}/cdn/opt-req.jar"),
                "filename": "opt-req-1.0.jar",
                "primary": true,
                "size": opt_req_bytes.len(),
                "hashes": { "sha512": opt_req_sha }
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/projects"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            { "id": "proj_a", "title": "Mod A", "description": "Alpha", "icon_url": null },
            { "id": "proj_b", "title": "Mod B", "description": "Beta", "icon_url": null },
            { "id": "proj_req", "title": "Required Lib", "description": "Core lib", "icon_url": null },
            { "id": "proj_opt", "title": "Optional Addon", "description": "Nice extra", "icon_url": "https://cdn.modrinth.com/icon.png" }
        ])))
        .mount(&server)
        .await;

    for (p, body) in [
        ("/cdn/mod-a.jar", mod_a_bytes.as_slice()),
        ("/cdn/mod-b.jar", mod_b_bytes.as_slice()),
        ("/cdn/req-lib.jar", req_lib_bytes.as_slice()),
        ("/cdn/opt-addon.jar", opt_addon_bytes.as_slice()),
        ("/cdn/opt-req.jar", opt_req_bytes.as_slice()),
    ] {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.to_vec()))
            .mount(&server)
            .await;
    }

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        format!("{base}/v2"),
    );

    // 1. Install Mod A first
    let installed_a = content
        .install_mod(&inst.id, "ver_a", "t-install-a", |_| {}, &CancellationToken::new())
        .await
        .unwrap();

    // 2. Analyze installing Mod B while Mod A is active -> mutual conflict + 1 required + 1 optional
    let analysis = content
        .analyze_mod_install(
            &inst.id,
            None,
            Some("ver_b"),
            Some(ReleaseChannel::Release),
            false,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(analysis.has_conflicts);
    assert_eq!(analysis.conflicts.len(), 1);
    assert_eq!(analysis.conflicts[0].direction, ModConflictDirection::Mutual);
    assert_eq!(analysis.conflicts[0].target_project_id, "proj_a");
    assert_eq!(analysis.required_dependencies.len(), 1);
    assert_eq!(analysis.required_dependencies[0].project_id, "proj_req");
    assert_eq!(analysis.optional_dependencies.len(), 1);
    assert_eq!(analysis.optional_dependencies[0].project_id, "proj_opt");
    assert_eq!(analysis.optional_dependencies[0].title, "Optional Addon");

    // 3. Disable Mod A -> default analysis (include_disabled=false) reports no active conflict
    content.toggle_mod(&inst.id, &installed_a.id, false).unwrap();
    let analysis_no_disabled = content
        .analyze_mod_install(&inst.id, None, Some("ver_b"), None, false, &CancellationToken::new())
        .await
        .unwrap();
    assert!(!analysis_no_disabled.has_conflicts);

    let analysis_with_disabled = content
        .analyze_mod_install(&inst.id, None, Some("ver_b"), None, true, &CancellationToken::new())
        .await
        .unwrap();
    assert!(analysis_with_disabled.has_conflicts);

    // 4. Enqueue Mod B + selected optionalVersionIds = ["ver_opt"]
    let q_item = core
        .content_queue
        .enqueue(
            content.clone(),
            core.tasks.clone(),
            inst.id.clone(),
            "Mod B".to_string(),
            ContentInstallTarget::ExactVersion {
                version_id: "ver_b".to_string(),
                project_id: Some("proj_b".to_string()),
                content_kind: ContentKind::Mod,
                optional_version_ids: vec!["ver_opt".to_string()],
            },
            None,
        )
        .unwrap();

    for _ in 0..100 {
        let items = core.content_queue.list(Some(&inst.id)).unwrap();
        if let Some(it) = items.iter().find(|i| i.task_id == q_item.task_id)
            && !it.status.is_active()
        {
            assert_eq!(it.status, ContentQueueStatus::Installed);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    let mods_now = content.list_installed_mods(&inst.id).unwrap();
    // Should contain Mod A (disabled), Mod B, req_lib, opt_addon, opt_req
    assert_eq!(mods_now.len(), 5);
    assert!(mods_now.iter().any(|m| m.project_id.as_deref() == Some("proj_opt")));
    assert!(mods_now.iter().any(|m| m.project_id.as_deref() == Some("proj_opt_req")));

    // 5. Re-enable Mod A and disable req_lib -> instance pre-launch audit catches BOTH conflict and disabled required dep!
    content.toggle_mod(&inst.id, &installed_a.id, true).unwrap();
    let req_mod = mods_now
        .iter()
        .find(|m| m.project_id.as_deref() == Some("proj_req"))
        .unwrap();
    content.toggle_mod(&inst.id, &req_mod.id, false).unwrap();

    let report = content
        .check_instance_conflicts(&inst.id, false, &CancellationToken::new())
        .await
        .unwrap();
    assert!(report.has_issues);
    assert_eq!(report.conflicts.len(), 1);
    assert_eq!(report.conflicts[0].direction, ModConflictDirection::Mutual);
    assert_eq!(report.missing_required.len(), 1);
    assert_eq!(report.missing_required[0].missing_project_id, "proj_req");
    assert_eq!(
        report.missing_required[0].disabled_content_id.as_deref(),
        Some(req_mod.id.as_str())
    );
}

#[tokio::test]
async fn analyze_mod_install_reuses_cached_versions_and_skips_redundant_projects_fetch() {
    use onyx_core::content::{ContentKind, ContentService, ReleaseChannel};
    use sha2::{Digest, Sha512};

    let (_dir, core) = setup_test_core();
    let server = MockServer::start().await;
    let base = server.uri();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "FastEnterTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let bytes = b"fast-mod-jar";
    let sha = hex::encode(Sha512::digest(bytes));

    Mock::given(method("GET"))
        .and(path("/v2/project/proj_fast/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([{
            "id": "ver_fast_1",
            "project_id": "proj_fast",
            "version_number": "1.0.0",
            "name": "Fast Mod 1.0",
            "version_type": "release",
            "date_published": "2026-03-01T00:00:00Z",
            "dependencies": [],
            "files": [{
                "url": format!("{base}/cdn/fast.jar"),
                "filename": "fast-1.0.jar",
                "primary": true,
                "size": bytes.len(),
                "hashes": { "sha512": sha }
            }]
        }])))
        .expect(1) // Must be fetched ONCE (by list_versions_for_kind) and reused by analyze_mod_install!
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/projects"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
        .expect(0) // Must NOT be called when there are no optionals or conflicts!
        .mount(&server)
        .await;

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        format!("{base}/v2"),
    );

    let versions = content
        .list_versions_for_kind(
            "proj_fast",
            "1.21.4",
            LoaderKind::Fabric,
            ContentKind::Mod,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(versions.len(), 1);

    let analysis = content
        .analyze_mod_install(
            &inst.id,
            Some("proj_fast"),
            None,
            Some(ReleaseChannel::Release),
            false,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(analysis.version_id, "ver_fast_1");
    assert!(!analysis.has_conflicts);
    assert!(analysis.optional_dependencies.is_empty());
}

#[tokio::test]
async fn account_current_skin_is_automatically_synced_to_library_without_duplicates() {
    use onyx_core::auth::SkinVariant;

    let (dir, core) = setup_test_core();
    let offline = core.auth.add_offline_account("CloudShifter").unwrap();

    let skin_png = make_test_png(64, 64, [42, 160, 95, 255]);
    let skin_file = dir.path().join("current_skin.png");
    std::fs::write(&skin_file, &skin_png).unwrap();

    core.auth
        .set_offline_account_skin(&offline.id, Some(&skin_file), SkinVariant::Slim)
        .unwrap();

    // Library starts empty before visuals are loaded
    assert!(core.auth.list_local_skins().unwrap().is_empty());

    // First visuals fetch auto-syncs the current account skin into the local library
    let visuals = core
        .auth
        .get_account_visuals(&offline.id, &CancellationToken::new())
        .await
        .unwrap();
    assert!(visuals.skin_preview.is_some());

    let lib = core.auth.list_local_skins().unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].name, "CloudShifter");
    assert_eq!(lib[0].variant, SkinVariant::Slim);

    // Calling get_account_visuals again must deduplicate by SHA-256 (no duplicate entries)
    let _ = core
        .auth
        .get_account_visuals(&offline.id, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(core.auth.list_local_skins().unwrap().len(), 1);

    // Changing the account's skin body variant must update both Account and matching library entry
    let switched = core
        .auth
        .set_account_skin_variant(&offline.id, SkinVariant::Classic, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(switched.skin_variant, SkinVariant::Classic);
    let lib_after = core.auth.list_local_skins().unwrap();
    assert_eq!(lib_after.len(), 1);
    assert_eq!(lib_after[0].variant, SkinVariant::Classic);

    // Switching back to Slim persists in both places
    let switched_back = core
        .auth
        .set_account_skin_variant(&offline.id, SkinVariant::Slim, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(switched_back.skin_variant, SkinVariant::Slim);
    assert_eq!(
        core.auth.list_local_skins().unwrap()[0].variant,
        SkinVariant::Slim
    );
}

#[tokio::test]
async fn mod_dependents_impact_transitive_batch_disabled_and_cycle_guard() {
    use onyx_core::content::{ContentService, ModImpactAction};

    let (_dir, core) = setup_test_core();
    let server = MockServer::start().await;
    let base = server.uri();
    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        base.clone(),
    );

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "DepsImpactTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    // Helper to mock a Modrinth version + jar download
    let mock_mod = |vid: &str, pid: &str, fname: &str, deps: serde_json::Value| {
        let jar_bytes = format!("fake-jar-{fname}").into_bytes();
        let sha512 = hex::encode(Sha512::digest(&jar_bytes));
        let ver_json = serde_json::json!({
            "id": vid,
            "project_id": pid,
            "version_number": "1.0.0",
            "name": format!("{pid} 1.0.0"),
            "version_type": "release",
            "date_published": "2026-01-01T00:00:00Z",
            "dependencies": deps,
            "files": [{
                "url": format!("{base}/files/{fname}"),
                "filename": fname,
                "primary": true,
                "size": jar_bytes.len(),
                "hashes": { "sha512": sha512 }
            }]
        });
        (jar_bytes, ver_json)
    };

    // Chain:
    // - lib_base (no deps)
    // - mod_mid (requires lib_base)
    // - mod_top (requires mod_mid) -> transitive dependent of lib_base!
    // - mod_disabled (requires lib_base, but will be disabled)
    // - mod_optional (optional dep on lib_base -> must be ignored)
    let (b_base, v_base) = mock_mod("v_base", "p_base", "base.jar", serde_json::json!([]));
    let (b_mid, v_mid) = mock_mod(
        "v_mid",
        "p_mid",
        "mid.jar",
        serde_json::json!([{ "project_id": "p_base", "dependency_type": "required" }]),
    );
    let (b_top, v_top) = mock_mod(
        "v_top",
        "p_top",
        "top.jar",
        serde_json::json!([{ "project_id": "p_mid", "dependency_type": "required" }]),
    );
    let (b_dis, v_dis) = mock_mod(
        "v_dis",
        "p_dis",
        "disabled_dep.jar",
        serde_json::json!([{ "project_id": "p_base", "dependency_type": "required" }]),
    );
    let (b_opt, v_opt) = mock_mod(
        "v_opt",
        "p_opt",
        "opt_dep.jar",
        serde_json::json!([{ "project_id": "p_base", "dependency_type": "optional" }]),
    );

    for (vid, fname, bytes, vjson) in [
        ("v_base", "base.jar", b_base, v_base),
        ("v_mid", "mid.jar", b_mid, v_mid),
        ("v_top", "top.jar", b_top, v_top),
        ("v_dis", "disabled_dep.jar", b_dis, v_dis),
        ("v_opt", "opt_dep.jar", b_opt, v_opt),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/version/{vid}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(vjson))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/files/{fname}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
            .mount(&server)
            .await;
    }

    let cancel = CancellationToken::new();
    let m_base = content
        .install_mod(&inst.id, "v_base", "t1", |_| {}, &cancel)
        .await
        .unwrap();
    let m_mid = content
        .install_mod(&inst.id, "v_mid", "t2", |_| {}, &cancel)
        .await
        .unwrap();
    let m_top = content
        .install_mod(&inst.id, "v_top", "t3", |_| {}, &cancel)
        .await
        .unwrap();
    let m_dis = content
        .install_mod(&inst.id, "v_dis", "t4", |_| {}, &cancel)
        .await
        .unwrap();
    let _m_opt = content
        .install_mod(&inst.id, "v_opt", "t5", |_| {}, &cancel)
        .await
        .unwrap();

    // Disable m_dis
    content.toggle_mod(&inst.id, &m_dis.id, false).unwrap();

    // 1. Disable impact on m_base: detects m_mid (direct) and m_top (indirect), excludes m_dis & m_opt
    let disable_impact = content
        .check_mod_dependents_impact(
            &inst.id,
            std::slice::from_ref(&m_base.id),
            ModImpactAction::Disable,
            &cancel,
        )
        .await
        .unwrap();
    assert!(disable_impact.has_dependents);
    assert_eq!(disable_impact.dependents.len(), 2);
    assert_eq!(disable_impact.dependents[0].content_id, m_mid.id);
    assert!(disable_impact.dependents[0].direct);
    assert_eq!(disable_impact.dependents[1].content_id, m_top.id);
    assert!(!disable_impact.dependents[1].direct);

    // 2. Remove impact on m_base: also includes disabled dependent m_dis (total 3)
    let remove_impact = content
        .check_mod_dependents_impact(
            &inst.id,
            std::slice::from_ref(&m_base.id),
            ModImpactAction::Remove,
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(remove_impact.dependents.len(), 3);
    assert!(
        remove_impact
            .dependents
            .iter()
            .any(|d| d.content_id == m_dis.id && !d.enabled)
    );

    // 3. Batch disable [m_base, m_mid]: m_mid is already in targets, so only m_top is reported!
    let batch_impact = content
        .check_mod_dependents_impact(
            &inst.id,
            &[m_base.id.clone(), m_mid.id.clone()],
            ModImpactAction::Disable,
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(batch_impact.dependents.len(), 1);
    assert_eq!(batch_impact.dependents[0].content_id, m_top.id);
    assert!(batch_impact.dependents[0].direct);
}

#[tokio::test]
async fn mod_dependents_impact_detects_local_jar_fabric_mod_json_offline() {
    use onyx_core::content::ModImpactAction;
    use std::io::Write;

    let (_dir, core) = setup_test_core();
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "OfflineJarDepsTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let mods_dir = core
        .paths
        .instance_dir(&inst.id)
        .join("minecraft")
        .join("mods");
    std::fs::create_dir_all(&mods_dir).unwrap();

    let write_fabric_jar = |file_name: &str, json: &str| {
        let path = mods_dir.join(file_name);
        let file = std::fs::File::create(&path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("fabric.mod.json", opts).unwrap();
        zip.write_all(json.as_bytes()).unwrap();
        zip.finish().unwrap();
    };

    write_fabric_jar(
        "cloth-config-17.0.jar",
        r#"{"schemaVersion":1,"id":"cloth-config","version":"17.0","name":"Cloth Config API","provides":["cloth-config2"]}"#,
    );
    write_fabric_jar(
        "cool-hud-1.0.jar",
        r#"{"schemaVersion":1,"id":"cool-hud","version":"1.0","name":"Cool HUD","depends":{"fabricloader":">=0.16","minecraft":"1.21.4","cloth-config2":">=15.0"}}"#,
    );

    let installed = core.content.list_installed_mods(&inst.id).unwrap();
    let cloth = installed
        .iter()
        .find(|m| m.file_name == "cloth-config-17.0.jar")
        .unwrap();
    let hud = installed
        .iter()
        .find(|m| m.file_name == "cool-hud-1.0.jar")
        .unwrap();

    // Even with NO projectId/versionId and NO network calls, local fabric.mod.json detects Cool HUD!
    let impact = core
        .content
        .check_mod_dependents_impact(
            &inst.id,
            std::slice::from_ref(&cloth.id),
            ModImpactAction::Disable,
            &CancellationToken::new(),
        )
        .await
        .unwrap();

    assert!(impact.has_dependents);
    assert_eq!(impact.dependents.len(), 1);
    assert_eq!(impact.dependents[0].content_id, hud.id);
    assert!(impact.dependents[0].direct);
}

fn build_test_datapack_zip(description: &str, pack_format: i32, include_data: bool) -> Vec<u8> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mcmeta = serde_json::json!({
            "pack": {
                "pack_format": pack_format,
                "description": description
            }
        })
        .to_string();
        zip.start_file("pack.mcmeta", opts).unwrap();
        zip.write_all(mcmeta.as_bytes()).unwrap();
        zip.start_file("pack.png", opts).unwrap();
        zip.write_all(b"\x89PNG\r\n\x1a\nfakeicon").unwrap();
        if include_data {
            zip.start_file("data/terralith/worldgen/biome/test.json", opts)
                .unwrap();
            zip.write_all(b"{}").unwrap();
        }
        zip.finish().unwrap();
    }
    cursor.into_inner()
}

#[tokio::test]
async fn datapacks_world_and_global_crud_custom_path_modrinth_install_copy_and_running_guard() {
    use onyx_core::content::{
        ContentKind, ContentQueueStatus, ContentService, DataPackScope, ModSearchQuery,
        ModSearchSort, ReleaseChannel,
    };
    use onyx_core::instance::{InstanceOverrides, InstanceRunState, UpdateInstanceInput};
    use sha2::{Digest, Sha512};

    let (dir, core) = setup_test_core();
    let server = MockServer::start().await;
    let base = server.uri();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "DataPacksTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    // Create a world folder under saves/Survival
    let world_dir = core
        .paths
        .instance_game_root(&inst.id)
        .join("saves")
        .join("Survival");
    std::fs::create_dir_all(&world_dir).unwrap();

    let global_zip = build_test_datapack_zip("Global Terralith Pack", 61, true);
    let disabled_zip = build_test_datapack_zip("Disabled Global Pack", 61, true);
    let modrinth_dp_zip = build_test_datapack_zip("Modrinth Incendium", 61, true);
    let modrinth_dp_sha = hex::encode(Sha512::digest(&modrinth_dp_zip));

    let src_global = dir.path().join("terralith.zip");
    let src_disabled = dir.path().join("extra-disabled.zip");
    std::fs::write(&src_global, &global_zip).unwrap();
    std::fs::write(&src_disabled, &disabled_zip).unwrap();

    // 1. Import into Global scope (default <gameRoot>/datapacks/)
    let imported = core
        .content
        .import_datapack(&inst.id, &DataPackScope::Global, &src_global)
        .unwrap();
    assert_eq!(imported.file_name, "terralith.zip");
    assert_eq!(imported.pack_format, Some(61));
    assert_eq!(
        imported.description.as_deref(),
        Some("Global Terralith Pack")
    );
    assert!(imported.icon_base64.is_some());
    assert!(imported.has_data_dir);
    assert!(imported.enabled);

    // Import second pack and disable it
    core.content
        .import_datapack(&inst.id, &DataPackScope::Global, &src_disabled)
        .unwrap();
    let toggled_off = core
        .content
        .toggle_datapack(&inst.id, &DataPackScope::Global, "extra-disabled.zip", false)
        .unwrap();
    assert!(!toggled_off.enabled);

    // 2. Copy enabled global datapacks to world (skips disabled, skips already existing on second call)
    let copied = core
        .content
        .copy_global_datapacks_to_world(&inst.id, "Survival", None)
        .unwrap();
    assert_eq!(copied.copied_count, 1);
    assert_eq!(copied.skipped_existing, 0);
    assert!(world_dir.join("datapacks/terralith.zip").is_file());
    assert!(!world_dir.join("datapacks/extra-disabled.zip").exists());

    let copied_again = core
        .content
        .copy_global_datapacks_to_world(&inst.id, "Survival", None)
        .unwrap();
    assert_eq!(copied_again.copied_count, 0);
    assert_eq!(copied_again.skipped_existing, 1);

    // 3. Running guard blocks mutations
    core.instances
        .set_run_state(&inst.id, InstanceRunState::Running);
    assert!(matches!(
        core.content
            .toggle_datapack(&inst.id, &DataPackScope::Global, "terralith.zip", false),
        Err(CoreError::Conflict { .. })
    ));
    core.instances
        .set_run_state(&inst.id, InstanceRunState::Idle);

    // 4. Custom globalDataPacksPath in InstanceOverrides (+ path traversal guard)
    core.instances
        .update(
            &inst.id,
            UpdateInstanceInput {
                overrides: Some(InstanceOverrides {
                    global_data_packs_enabled: Some(true),
                    global_data_packs_path: Some("../escape".to_string()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(matches!(
        core.content.list_datapacks(&inst.id, &DataPackScope::Global),
        Err(CoreError::Validation { .. })
    ));

    core.instances
        .update(
            &inst.id,
            UpdateInstanceInput {
                overrides: Some(InstanceOverrides {
                    global_data_packs_enabled: Some(true),
                    global_data_packs_path: Some("config/paxi/datapacks".to_string()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    let custom_imported = core
        .content
        .import_datapack(&inst.id, &DataPackScope::Global, &src_global)
        .unwrap();
    assert_eq!(custom_imported.file_name, "terralith.zip");
    assert!(
        core.paths
            .instance_game_root(&inst.id)
            .join("config/paxi/datapacks/terralith.zip")
            .is_file()
    );
    core.content
        .remove_datapack(&inst.id, &DataPackScope::Global, "terralith.zip", false)
        .unwrap();
    assert!(
        core.content
            .list_datapacks(&inst.id, &DataPackScope::Global)
            .unwrap()
            .is_empty()
    );

    // 5. Modrinth search + versions + background queue install into World scope
    Mock::given(method("GET"))
        .and(path("/v2/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "hits": [{
                "project_id": "proj_incendium",
                "slug": "incendium",
                "title": "Incendium",
                "description": "Nether overhaul datapack",
                "icon_url": null,
                "author": "StardustLabs",
                "downloads": 5000000,
                "categories": ["worldgen"]
            }],
            "total_hits": 1,
            "offset": 0,
            "limit": 20
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/project/proj_incendium/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([{
            "id": "ver_incendium_1",
            "project_id": "proj_incendium",
            "version_number": "5.4.4",
            "name": "Incendium 5.4.4",
            "version_type": "release",
            "date_published": "2026-04-01T00:00:00Z",
            "dependencies": [],
            "files": [{
                "url": format!("{base}/cdn/incendium-5.4.4.zip"),
                "filename": "incendium-5.4.4.zip",
                "primary": true,
                "size": modrinth_dp_zip.len(),
                "hashes": { "sha512": modrinth_dp_sha }
            }]
        }])))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/incendium-5.4.4.zip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(modrinth_dp_zip))
        .mount(&server)
        .await;

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        format!("{base}/v2"),
    );

    let search = content
        .search_mods(
            ModSearchQuery {
                query: "incendium".to_string(),
                minecraft_version: "1.21.4".to_string(),
                loader: LoaderKind::Fabric,
                offset: 0,
                limit: 20,
                sort: ModSearchSort::Downloads,
                categories: Vec::new(),
                environment: None,
                open_source_only: false,
                kind: ContentKind::Datapack,
                shader_loader: None,
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(search.hits.len(), 1);

    let world_scope = DataPackScope::World {
        world_folder: "Survival".to_string(),
    };
    let q_item = core
        .content_queue
        .enqueue_datapack(
            content.clone(),
            core.tasks.clone(),
            inst.id.clone(),
            world_scope.clone(),
            "Incendium".to_string(),
            Some("proj_incendium".to_string()),
            None,
            Some(ReleaseChannel::Release),
            None,
        )
        .unwrap();

    for _ in 0..100 {
        let items = core.content_queue.list(Some(&inst.id)).unwrap();
        if let Some(it) = items.iter().find(|i| i.task_id == q_item.task_id)
            && !it.status.is_active()
        {
            assert_eq!(it.status, ContentQueueStatus::Installed);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    let world_packs = content.list_datapacks(&inst.id, &world_scope).unwrap();
    assert_eq!(world_packs.len(), 2); // terralith.zip + incendium-5.4.4.zip
    let inc = world_packs
        .iter()
        .find(|p| p.file_name == "incendium-5.4.4.zip")
        .unwrap();
    assert_eq!(inc.project_id.as_deref(), Some("proj_incendium"));
    assert_eq!(inc.version.as_deref(), Some("5.4.4"));
    assert!(inc.has_data_dir);
}

#[tokio::test]
async fn instance_archive_inspect_import_prism_onyx_curseforge_and_export_with_sanitization() {
    use onyx_core::content::{
        InstanceArchiveFormat, InstanceExportZipInput, InstanceImportArchiveInput,
    };
    use onyx_core::instance::{InstanceOverrides, InstanceRunState, UpdateInstanceInput};
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    let (dir, core) = setup_test_core();

    // 1. Create an Onyx instance with playtime, local javaPath, accountId, and mixed folders
    let orig = core
        .instances
        .create(CreateInstanceInput {
            name: "OnyxExportSource".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: Some("crystal".to_string()),
            group_id: None,
            notes: Some("Portable notes".to_string()),
        })
        .unwrap();
    core.instances
        .update(
            &orig.id,
            UpdateInstanceInput {
                overrides: Some(InstanceOverrides {
                    java_path: Some("C:\\Users\\Secret\\jdk-21\\bin\\javaw.exe".to_string()),
                    account_id: Some("acct_secret_123".to_string()),
                    jvm_args: Some(vec!["-XX:+UseG1GC".to_string()]),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    core.instances.mark_launched(&orig.id, 7200).unwrap();

    let game_root = core.paths.instance_game_root(&orig.id);
    std::fs::create_dir_all(game_root.join("mods")).unwrap();
    std::fs::create_dir_all(game_root.join("config")).unwrap();
    std::fs::create_dir_all(game_root.join("saves/World1")).unwrap();
    std::fs::create_dir_all(game_root.join("screenshots")).unwrap();
    std::fs::create_dir_all(game_root.join("logs")).unwrap();
    std::fs::write(game_root.join("mods/sodium.jar"), b"sodium-bytes").unwrap();
    std::fs::write(game_root.join("config/app.toml"), b"fps=true").unwrap();
    std::fs::write(game_root.join("options.txt"), b"fov:90").unwrap();
    std::fs::write(game_root.join("saves/World1/level.dat"), b"world").unwrap();
    std::fs::write(game_root.join("screenshots/s1.png"), b"png").unwrap();
    std::fs::write(game_root.join("logs/latest.log"), b"log").unwrap();

    // Running guard blocks export
    let export_path = dir.path().join("onyx-export.zip");
    core.instances
        .set_run_state(&orig.id, InstanceRunState::Running);
    assert!(matches!(
        core.content.export_instance_zip(
            &orig.id,
            InstanceExportZipInput {
                output_path: export_path.to_string_lossy().to_string(),
                include_mods: true,
                include_config: true,
                include_resourcepacks: true,
                include_shaderpacks: true,
                include_datapacks: true,
                include_saves: false,
                include_screenshots: false,
                include_options_txt: true,
                include_servers_dat: false,
                include_logs: false,
                exclude_paths: None,
            },
            "t-exp-conflict",
            &CancellationToken::new(),
            |_| {},
        ),
        Err(CoreError::Conflict { .. })
    ));
    core.instances
        .set_run_state(&orig.id, InstanceRunState::Idle);

    // Export cleanly
    let exported = core
        .content
        .export_instance_zip(
            &orig.id,
            InstanceExportZipInput {
                output_path: export_path.to_string_lossy().to_string(),
                include_mods: true,
                include_config: true,
                include_resourcepacks: true,
                include_shaderpacks: true,
                include_datapacks: true,
                include_saves: false,
                include_screenshots: false,
                include_options_txt: true,
                include_servers_dat: false,
                include_logs: false,
                exclude_paths: None,
            },
            "t-exp-ok",
            &CancellationToken::new(),
            |_| {},
        )
        .unwrap();
    assert_eq!(exported.files_packed, 4); // instance.json + mods/sodium.jar + config/app.toml + options.txt
    assert!(exported.total_size_bytes > 0);

    // Inspect and re-import Onyx .zip
    let onyx_inspect = core
        .content
        .inspect_instance_archive(&export_path.to_string_lossy())
        .unwrap();
    assert_eq!(onyx_inspect.format, InstanceArchiveFormat::Onyx);
    assert!(onyx_inspect.supported);
    assert_eq!(onyx_inspect.minecraft_version, "1.21.4");
    assert_eq!(onyx_inspect.loader, LoaderKind::Fabric);

    let reimported = core
        .content
        .import_instance_archive(
            &export_path.to_string_lossy(),
            InstanceImportArchiveInput {
                name: Some("OnyxReimported".to_string()),
                ..Default::default()
            },
            "t-imp-onyx",
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(reimported.format, InstanceArchiveFormat::Onyx);
    assert_ne!(reimported.manifest.id, orig.id);
    assert_eq!(reimported.manifest.total_playtime_secs, 0);
    assert!(reimported.manifest.last_launched_at_utc.is_none());
    assert!(reimported.manifest.overrides.java_path.is_none());
    assert!(reimported.manifest.overrides.account_id.is_none());
    assert_eq!(
        reimported.manifest.overrides.jvm_args.as_deref(),
        Some(&["-XX:+UseG1GC".to_string()][..])
    );
    let re_root = core.paths.instance_game_root(&reimported.manifest.id);
    assert!(re_root.join("mods/sodium.jar").is_file());
    assert!(re_root.join("config/app.toml").is_file());
    assert!(re_root.join("options.txt").is_file());
    assert!(!re_root.join("saves/World1/level.dat").exists());
    assert!(!re_root.join("screenshots/s1.png").exists());
    assert!(!re_root.join("logs/latest.log").exists());

    // 2. Build & import Prism/MultiMC .zip wrapped in subfolder with legacy `.minecraft/`
    let prism_zip_path = dir.path().join("prism-pack.zip");
    {
        let f = std::fs::File::create(&prism_zip_path).unwrap();
        let mut z = ZipWriter::new(f);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let cfg = "\
name=Prism NeoForge Pack
notes=Line1\\nLine2
OverrideMemory=true
MinMemAlloc=1024
MaxMemAlloc=6144
OverrideJavaArgs=true
JvmArgs=-XX:+UseZGC -XX:+ZGenerational
JavaPath=C:/Users/OldUser/java/bin/javaw.exe
";
        let mmc_pack = serde_json::json!({
            "formatVersion": 1,
            "components": [
                { "uid": "net.minecraft", "version": "1.21.1" },
                { "uid": "net.neoforged", "version": "21.1.92" }
            ]
        })
        .to_string();
        z.start_file("MyPrismPack/instance.cfg", opts).unwrap();
        z.write_all(cfg.as_bytes()).unwrap();
        z.start_file("MyPrismPack/mmc-pack.json", opts).unwrap();
        z.write_all(mmc_pack.as_bytes()).unwrap();
        z.start_file("MyPrismPack/.minecraft/mods/create.jar", opts)
            .unwrap();
        z.write_all(b"create-mod-bytes").unwrap();
        z.start_file("MyPrismPack/.minecraft/config/create.toml", opts)
            .unwrap();
        z.write_all(b"kinetic=true").unwrap();
        z.finish().unwrap();
    }

    let prism_inspect = core
        .content
        .inspect_instance_archive(&prism_zip_path.to_string_lossy())
        .unwrap();
    assert_eq!(prism_inspect.format, InstanceArchiveFormat::Prism);
    assert!(prism_inspect.supported);
    assert_eq!(prism_inspect.root_prefix.as_deref(), Some("MyPrismPack"));
    assert_eq!(prism_inspect.minecraft_version, "1.21.1");
    assert_eq!(prism_inspect.loader, LoaderKind::NeoForge);
    assert_eq!(prism_inspect.loader_version.as_deref(), Some("21.1.92"));

    let prism_imported = core
        .content
        .import_instance_archive(
            &prism_zip_path.to_string_lossy(),
            InstanceImportArchiveInput::default(),
            "t-imp-prism",
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(prism_imported.format, InstanceArchiveFormat::Prism);
    assert_eq!(prism_imported.manifest.name, "Prism NeoForge Pack");
    assert_eq!(
        prism_imported.manifest.overrides.memory.as_ref().unwrap().max_mb,
        6144
    );
    assert!(prism_imported.manifest.overrides.java_path.is_none());
    let p_root = core.paths.instance_game_root(&prism_imported.manifest.id);
    assert!(p_root.join("mods/create.jar").is_file());
    assert!(p_root.join("config/create.toml").is_file());
    assert_eq!(
        core.content
            .list_installed_mods(&prism_imported.manifest.id)
            .unwrap()
            .len(),
        1
    );

    // 3. CurseForge manifest.json is detected clearly and rejected on import until CF API is enabled
    let cf_zip_path = dir.path().join("cf-pack.zip");
    {
        let f = std::fs::File::create(&cf_zip_path).unwrap();
        let mut z = ZipWriter::new(f);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let cf_manifest = serde_json::json!({
            "manifestType": "minecraftModpack",
            "manifestVersion": 1,
            "name": "All The Mods",
            "version": "1.2.3",
            "minecraft": {
                "version": "1.21.1",
                "modLoaders": [{ "id": "neoforge-21.1.92", "primary": true }]
            },
            "files": []
        })
        .to_string();
        z.start_file("manifest.json", opts).unwrap();
        z.write_all(cf_manifest.as_bytes()).unwrap();
        z.finish().unwrap();
    }

    let cf_inspect = core
        .content
        .inspect_instance_archive(&cf_zip_path.to_string_lossy())
        .unwrap();
    assert_eq!(cf_inspect.format, InstanceArchiveFormat::Curseforge);
    if core.content.curseforge_get_api_key_status().unwrap().configured {
        assert!(cf_inspect.supported);
        assert!(cf_inspect.unsupported_reason.is_none());
    } else {
        assert!(!cf_inspect.supported);
        assert!(cf_inspect.unsupported_reason.is_some());

        assert!(matches!(
            core.content
                .import_instance_archive(
                    &cf_zip_path.to_string_lossy(),
                    InstanceImportArchiveInput::default(),
                    "t-imp-cf",
                    &CancellationToken::new(),
                    |_| {},
                )
                .await,
            Err(CoreError::Validation { .. })
        ));
    }
}

#[tokio::test]
async fn pack_updates_shader_txt_preservation_iris_filter_disabled_state_and_running_guard() {
    use onyx_core::content::{
        ContentKind, ContentQueueStatus, ContentService, ModSearchQuery, ModSearchSort,
        ModUpdateStatus, PackUpdateApplyInput, ReleaseChannel, ShaderLoaderFilter,
    };
    use onyx_core::instance::InstanceRunState;
    use sha2::{Digest, Sha512};

    let (_dir, core) = setup_test_core();
    let server = MockServer::start().await;
    let base = server.uri();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "PackUpdatesTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let game_root = core.paths.instance_game_root(&inst.id);
    let shaders_dir = game_root.join("shaderpacks");
    let rp_dir = game_root.join("resourcepacks");
    std::fs::create_dir_all(&shaders_dir).unwrap();
    std::fs::create_dir_all(&rp_dir).unwrap();

    let shader_v1 = b"complementary-r5.2-zip-bytes";
    let shader_v2 = b"complementary-r5.3-zip-bytes";
    let shader_v1_sha = hex::encode(Sha512::digest(shader_v1));
    let shader_v2_sha = hex::encode(Sha512::digest(shader_v2));

    let rp_v1 = b"faithful-v1-zip-bytes";
    let rp_v2 = b"faithful-v2-zip-bytes";
    let rp_v1_sha = hex::encode(Sha512::digest(rp_v1));
    let rp_v2_sha = hex::encode(Sha512::digest(rp_v2));

    // Manual disabled shader pack with custom .txt config + a stale destination .txt
    std::fs::write(shaders_dir.join("Complementary_r5.2.zip.disabled"), shader_v1).unwrap();
    std::fs::write(
        shaders_dir.join("Complementary_r5.2.zip.txt"),
        b"SHADOW_QUALITY=3\nBLOOM=true\n",
    )
    .unwrap();
    std::fs::write(
        shaders_dir.join("Complementary_r5.3.zip.txt"),
        b"SHADOW_QUALITY=1\n",
    )
    .unwrap();

    // Active resourcepack + custom unrecognized resourcepack
    std::fs::write(rp_dir.join("Faithful_1.0.zip"), rp_v1).unwrap();
    std::fs::write(rp_dir.join("CustomPrivate.zip"), b"private-rp-bytes").unwrap();

    // 1. Mock Iris shader search checking facets includes categories:iris
    Mock::given(method("GET"))
        .and(path("/v2/search"))
        .and(wiremock::matchers::query_param("facets", r#"[["project_type:shader"],["versions:1.21.4"],["categories:iris"]]"#))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "hits": [{
                "project_id": "proj_comp",
                "slug": "complementary-reimagined",
                "title": "Complementary Reimagined",
                "description": "Iris shaderpack",
                "icon_url": null,
                "author": "EminGT",
                "downloads": 12000000,
                "categories": ["iris", "realistic"]
            }],
            "total_hits": 1,
            "offset": 0,
            "limit": 20
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/v2/version_files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            shader_v1_sha.clone(): {
                "id": "ver_comp_52",
                "project_id": "proj_comp",
                "version_number": "r5.2",
                "name": "Complementary r5.2",
                "version_type": "release",
                "date_published": "2026-01-01T00:00:00Z",
                "dependencies": [],
                "files": [{
                    "url": format!("{base}/cdn/Complementary_r5.2.zip"),
                    "filename": "Complementary_r5.2.zip",
                    "primary": true,
                    "size": shader_v1.len(),
                    "hashes": { "sha512": shader_v1_sha.clone() }
                }]
            },
            rp_v1_sha.clone(): {
                "id": "ver_rp_1",
                "project_id": "proj_rp",
                "version_number": "1.0",
                "name": "Faithful 1.0",
                "version_type": "release",
                "date_published": "2026-01-01T00:00:00Z",
                "dependencies": [],
                "files": [{
                    "url": format!("{base}/cdn/Faithful_1.0.zip"),
                    "filename": "Faithful_1.0.zip",
                    "primary": true,
                    "size": rp_v1.len(),
                    "hashes": { "sha512": rp_v1_sha.clone() }
                }]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/v2/version_files/update"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            shader_v1_sha.clone(): {
                "id": "ver_comp_53",
                "project_id": "proj_comp",
                "version_number": "r5.3",
                "name": "Complementary r5.3",
                "version_type": "release",
                "date_published": "2026-02-01T00:00:00Z",
                "changelog": "Improved water reflections.",
                "dependencies": [],
                "files": [{
                    "url": format!("{base}/cdn/Complementary_r5.3.zip"),
                    "filename": "Complementary_r5.3.zip",
                    "primary": true,
                    "size": shader_v2.len(),
                    "hashes": { "sha512": shader_v2_sha.clone() }
                }]
            },
            rp_v1_sha.clone(): {
                "id": "ver_rp_2",
                "project_id": "proj_rp",
                "version_number": "2.0",
                "name": "Faithful 2.0",
                "version_type": "release",
                "date_published": "2026-02-01T00:00:00Z",
                "changelog": "1.21.4 textures.",
                "dependencies": [],
                "files": [{
                    "url": format!("{base}/cdn/Faithful_2.0.zip"),
                    "filename": "Faithful_2.0.zip",
                    "primary": true,
                    "size": rp_v2.len(),
                    "hashes": { "sha512": rp_v2_sha.clone() }
                }]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/project/proj_comp/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "id": "ver_comp_53",
                "project_id": "proj_comp",
                "version_number": "r5.3",
                "name": "Complementary r5.3",
                "version_type": "release",
                "date_published": "2026-02-01T00:00:00Z",
                "changelog": "Improved water reflections.",
                "dependencies": [],
                "files": [{
                    "url": format!("{base}/cdn/Complementary_r5.3.zip"),
                    "filename": "Complementary_r5.3.zip",
                    "primary": true,
                    "size": shader_v2.len(),
                    "hashes": { "sha512": shader_v2_sha.clone() }
                }]
            }
        ])))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/version/ver_comp_53"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_comp_53",
            "project_id": "proj_comp",
            "version_number": "r5.3",
            "name": "Complementary r5.3",
            "version_type": "release",
            "date_published": "2026-02-01T00:00:00Z",
            "dependencies": [],
            "files": [{
                "url": format!("{base}/cdn/Complementary_r5.3.zip"),
                "filename": "Complementary_r5.3.zip",
                "primary": true,
                "size": shader_v2.len(),
                "hashes": { "sha512": shader_v2_sha.clone() }
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/version/ver_rp_2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ver_rp_2",
            "project_id": "proj_rp",
            "version_number": "2.0",
            "name": "Faithful 2.0",
            "version_type": "release",
            "date_published": "2026-02-01T00:00:00Z",
            "dependencies": [],
            "files": [{
                "url": format!("{base}/cdn/Faithful_2.0.zip"),
                "filename": "Faithful_2.0.zip",
                "primary": true,
                "size": rp_v2.len(),
                "hashes": { "sha512": rp_v2_sha.clone() }
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/Complementary_r5.3.zip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(shader_v2.to_vec()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/Faithful_2.0.zip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(rp_v2.to_vec()))
        .mount(&server)
        .await;

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        format!("{base}/v2"),
    );

    // 1. Search shaders with Iris quick filter
    let iris_search = content
        .search_mods(
            ModSearchQuery {
                query: "complementary".to_string(),
                minecraft_version: "1.21.4".to_string(),
                loader: LoaderKind::Fabric,
                offset: 0,
                limit: 20,
                sort: ModSearchSort::Downloads,
                categories: Vec::new(),
                environment: None,
                open_source_only: false,
                kind: ContentKind::Shader,
                shader_loader: Some(ShaderLoaderFilter::Iris),
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(iris_search.hits.len(), 1);

    // 2. List versions for manual disabled shader via SHA-512 recognition
    let vers = content
        .list_local_pack_versions(
            &inst.id,
            ContentKind::Shader,
            "Complementary_r5.2.zip",
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(vers.recognized);
    assert_eq!(vers.versions.len(), 1);
    assert_eq!(vers.versions[0].version_id, "ver_comp_53");

    // 3. Check updates for shaders (Iris filter) and resourcepacks (1 update + 1 unrecognized)
    let shader_check = content
        .check_pack_updates(
            &inst.id,
            ContentKind::Shader,
            None,
            Some(ReleaseChannel::Release),
            Some(ShaderLoaderFilter::Iris),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(shader_check.updates_available_count, 1);

    let rp_check = content
        .check_pack_updates(
            &inst.id,
            ContentKind::Resourcepack,
            None,
            Some(ReleaseChannel::Release),
            None,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(rp_check.updates_available_count, 1);
    assert_eq!(rp_check.unrecognized_count, 1);
    assert!(rp_check
        .items
        .iter()
        .any(|i| i.file_name == "CustomPrivate.zip" && i.status == ModUpdateStatus::Unrecognized));

    // 4. Running guard blocks switch and enqueue
    core.instances
        .set_run_state(&inst.id, InstanceRunState::Running);
    assert!(matches!(
        content
            .switch_pack_version(
                &inst.id,
                ContentKind::Shader,
                "Complementary_r5.2.zip",
                "ver_comp_53",
                "t-conflict",
                |_| {},
                &CancellationToken::new(),
            )
            .await,
        Err(CoreError::Conflict { .. })
    ));
    core.instances
        .set_run_state(&inst.id, InstanceRunState::Idle);

    // 5. Switch shader version preserves `.disabled` AND migrates `<old>.txt` -> `<new>.txt` overwriting stale
    let switched = content
        .switch_pack_version(
            &inst.id,
            ContentKind::Shader,
            "Complementary_r5.2.zip",
            "ver_comp_53",
            "t-switch-shader",
            |_| {},
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(switched.shader_config_preserved);
    assert!(!switched.pack_item.enabled);
    assert_eq!(switched.pack_item.file_name, "Complementary_r5.3.zip");
    assert!(shaders_dir.join("Complementary_r5.3.zip.disabled").is_file());
    assert!(!shaders_dir.join("Complementary_r5.2.zip.disabled").exists());
    assert!(!shaders_dir.join("Complementary_r5.2.zip.txt").exists());
    assert_eq!(
        std::fs::read_to_string(shaders_dir.join("Complementary_r5.3.zip.txt")).unwrap(),
        "SHADOW_QUALITY=3\nBLOOM=true\n"
    );

    // 6. Enqueue resourcepack update in background queue
    let enqueued = core
        .content_queue
        .enqueue_pack_updates(
            content.clone(),
            core.tasks.clone(),
            inst.id.clone(),
            ContentKind::Resourcepack,
            vec![PackUpdateApplyInput {
                file_name: "Faithful_1.0.zip".to_string(),
                title: "Faithful".to_string(),
                project_id: "proj_rp".to_string(),
                target_version_id: "ver_rp_2".to_string(),
            }],
            None,
        )
        .unwrap();
    assert_eq!(enqueued.len(), 1);
    for _ in 0..100 {
        let items = core.content_queue.list(Some(&inst.id)).unwrap();
        if let Some(it) = items.iter().find(|i| i.task_id == enqueued[0].task_id)
            && !it.status.is_active()
        {
            assert_eq!(it.status, ContentQueueStatus::Installed);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(rp_dir.join("Faithful_2.0.zip").is_file());
    assert!(!rp_dir.join("Faithful_1.0.zip").exists());
}

#[tokio::test]
async fn prism_import_sanitizes_quoted_jvm_args_and_hydrates_modrinth_ids() {
    use onyx_core::content::{ContentService, InstanceImportArchiveInput};
    use onyx_core::launch::validate_custom_jvm_args;
    use sha2::{Digest, Sha512};
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    let (dir, core) = setup_test_core();
    let server = MockServer::start().await;
    let base = server.uri();

    let create_jar_bytes = b"prism-create-mod-jar-bytes";
    let create_sha512 = hex::encode(Sha512::digest(create_jar_bytes));

    Mock::given(method("POST"))
        .and(path("/v2/version_files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            create_sha512.clone(): {
                "id": "ver_create_1",
                "project_id": "proj_create",
                "version_number": "6.0.2",
                "name": "Create 6.0.2",
                "version_type": "release",
                "date_published": "2026-01-10T00:00:00Z",
                "dependencies": [],
                "files": [{
                    "url": format!("{base}/cdn/create.jar"),
                    "filename": "create.jar",
                    "primary": true,
                    "size": create_jar_bytes.len(),
                    "hashes": { "sha512": create_sha512 }
                }]
            }
        })))
        .mount(&server)
        .await;

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        format!("{base}/v2"),
    );

    let prism_zip_path = dir.path().join("prism-quoted-args.zip");
    {
        let f = std::fs::File::create(&prism_zip_path).unwrap();
        let mut z = ZipWriter::new(f);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let cfg = "\
name=\"Prism Quoted Pack\"
OverrideJavaArgs=true
JvmArgs=\"-Xms2G -Xmx6G -XX:+UseG1GC -Dcustom.prop=\\\"hello world\\\" -XX:+UnlockExperimentalVMOptions\"
";
        let mmc_pack = serde_json::json!({
            "formatVersion": 1,
            "components": [
                { "uid": "net.minecraft", "version": "1.21.1" },
                { "uid": "net.neoforged", "version": "21.1.92" }
            ]
        })
        .to_string();
        z.start_file("instance.cfg", opts).unwrap();
        z.write_all(cfg.as_bytes()).unwrap();
        z.start_file("mmc-pack.json", opts).unwrap();
        z.write_all(mmc_pack.as_bytes()).unwrap();
        z.start_file(".minecraft/mods/create.jar", opts).unwrap();
        z.write_all(create_jar_bytes).unwrap();
        z.finish().unwrap();
    }

    let imported = content
        .import_instance_archive(
            &prism_zip_path.to_string_lossy(),
            InstanceImportArchiveInput::default(),
            "t-imp-prism-quoted",
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();

    assert_eq!(imported.manifest.name, "Prism Quoted Pack");
    let jvm_args = imported
        .manifest
        .overrides
        .jvm_args
        .as_deref()
        .expect("jvm_args should be present");
    assert_eq!(
        jvm_args,
        &[
            "-XX:+UseG1GC".to_string(),
            "-Dcustom.prop=hello world".to_string(),
            "-XX:+UnlockExperimentalVMOptions".to_string(),
        ]
    );
    assert!(validate_custom_jvm_args(jvm_args).is_ok());

    let mods = content
        .list_installed_mods(&imported.manifest.id)
        .unwrap();
    assert_eq!(mods.len(), 1);
    assert_eq!(mods[0].provider.as_deref(), Some("modrinth"));
    assert_eq!(mods[0].project_id.as_deref(), Some("proj_create"));
    assert_eq!(mods[0].version_id.as_deref(), Some("ver_create_1"));
    assert_eq!(mods[0].version.as_deref(), Some("6.0.2"));
}

#[tokio::test]
async fn curseforge_murmur2_api_search_modrinth_fallback_watch_import_and_export() {
    use onyx_core::content::{
        ContentService, CurseforgeApiKeySource, CurseforgeContentKind,
        CurseforgeExportModpackInput, CurseforgeSearchQuery, CurseforgeSearchSort,
        InstanceArchiveFormat, InstanceImportArchiveInput, compute_curseforge_murmur2,
    };
    use sha1::{Digest as _, Sha1};
    use std::io::Read;

    let sha1_hex = |bytes: &[u8]| hex::encode(Sha1::digest(bytes));

    // 1. Murmur2 whitespace-skipping verification (0x09, 0x0A, 0x0D, 0x20)
    let clean_bytes = b"CurseForgeMurmur2Payload1234567890!";
    let dirty_bytes = b" \tCurseForge\r\nMurmur2 \tPayload\n1234567890! \r";
    let h_clean = compute_curseforge_murmur2(clean_bytes);
    let h_dirty = compute_curseforge_murmur2(dirty_bytes);
    assert_eq!(h_clean, h_dirty);
    assert_ne!(h_clean, 0);
    assert_eq!(
        compute_curseforge_murmur2(b""),
        compute_curseforge_murmur2(b" \t\r\n ")
    );

    let (dir, core) = setup_test_core();
    let cf_server = MockServer::start().await;
    let mr_server = MockServer::start().await;

    let content = ContentService::with_base_url(
        core.paths.clone(),
        core.db.clone(),
        core.net.clone(),
        core.instances.clone(),
        mr_server.uri(),
    )
    .with_curseforge_base_url(cf_server.uri());

    // 2. DPAPI API key storage and status
    let initial_status = content.curseforge_get_api_key_status().unwrap();
    if initial_status.source == CurseforgeApiKeySource::None {
        assert!(!initial_status.configured);
    }
    let set_status = content
        .curseforge_set_api_key(Some("cf-test-key-123"))
        .unwrap();
    assert!(set_status.configured);
    assert_eq!(set_status.source, CurseforgeApiKeySource::Dpapi);

    // 3. Search, project detail, and file listing
    Mock::given(method("GET"))
        .and(path("/mods/search"))
        .and(header("x-api-key", "cf-test-key-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{
                "id": 238222,
                "slug": "jei",
                "name": "Just Enough Items (JEI)",
                "summary": "View Items and Recipes",
                "downloadCount": 350000000,
                "classId": 6,
                "logo": { "url": "https://media.forgecdn.net/jei.png" },
                "links": { "websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/jei" },
                "authors": [{ "name": "mezz" }],
                "categories": [{ "name": "Map and Information" }]
            }],
            "pagination": { "index": 0, "pageSize": 20, "resultCount": 1, "totalCount": 1 }
        })))
        .mount(&cf_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/mods/238222"))
        .and(header("x-api-key", "cf-test-key-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {
                "id": 238222,
                "slug": "jei",
                "name": "Just Enough Items (JEI)",
                "summary": "View Items and Recipes",
                "downloadCount": 350000000,
                "classId": 6,
                "authors": [{ "name": "mezz" }],
                "categories": []
            }
        })))
        .mount(&cf_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/mods/238222/description"))
        .and(header("x-api-key", "cf-test-key-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": "<p>JEI description HTML</p>"
        })))
        .mount(&cf_server)
        .await;

    let search = content
        .curseforge_search(
            &CurseforgeSearchQuery {
                query: "jei".to_string(),
                kind: CurseforgeContentKind::Mod,
                minecraft_version: Some("1.20.1".to_string()),
                loader: Some(LoaderKind::NeoForge),
                offset: 0,
                limit: 20,
                sort: CurseforgeSearchSort::Popularity,
                category_id: None,
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(search.hits.len(), 1);
    assert_eq!(search.hits[0].mod_id, 238222);
    assert_eq!(search.hits[0].author, "mezz");

    let detail = content
        .curseforge_get_project(238222, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(detail.description_html, "<p>JEI description HTML</p>");

    // 4. Modpack import: 1 direct file, 1 blocked resolved via Modrinth SHA-1, 1 blocked manual
    let direct_bytes = b"PK\x03\x04direct-cf-mod-jar-bytes".to_vec();
    let direct_sha1 = sha1_hex(&direct_bytes);
    let direct_fp = compute_curseforge_murmur2(&direct_bytes);

    let fallback_bytes = b"PK\x03\x04modrinth-fallback-mod-bytes".to_vec();
    let fallback_sha1 = sha1_hex(&fallback_bytes);

    let manual_bytes = b"PK\x03\x04manual-blocked-mod-bytes".to_vec();
    let manual_sha1 = sha1_hex(&manual_bytes);

    Mock::given(method("POST"))
        .and(path("/mods/files"))
        .and(header("x-api-key", "cf-test-key-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [
                {
                    "id": 1001,
                    "modId": 101,
                    "displayName": "DirectMod 1.0",
                    "fileName": "direct-mod.jar",
                    "releaseType": 1,
                    "fileDate": "2026-01-01T00:00:00Z",
                    "fileLength": direct_bytes.len(),
                    "downloadUrl": format!("{}/cdn/direct-mod.jar", cf_server.uri()),
                    "fileFingerprint": direct_fp,
                    "hashes": [{ "value": direct_sha1, "algo": 1 }],
                    "gameVersions": ["1.20.1", "NeoForge"],
                    "dependencies": []
                },
                {
                    "id": 1002,
                    "modId": 102,
                    "displayName": "FallbackMod 1.0",
                    "fileName": "fallback-mod.jar",
                    "releaseType": 1,
                    "fileDate": "2026-01-01T00:00:00Z",
                    "fileLength": fallback_bytes.len(),
                    "downloadUrl": null,
                    "fileFingerprint": compute_curseforge_murmur2(&fallback_bytes),
                    "hashes": [{ "value": fallback_sha1, "algo": 1 }],
                    "gameVersions": ["1.20.1", "NeoForge"],
                    "dependencies": []
                },
                {
                    "id": 1003,
                    "modId": 103,
                    "displayName": "ManualMod 1.0",
                    "fileName": "manual-mod.jar",
                    "releaseType": 1,
                    "fileDate": "2026-01-01T00:00:00Z",
                    "fileLength": manual_bytes.len(),
                    "downloadUrl": null,
                    "fileFingerprint": compute_curseforge_murmur2(&manual_bytes),
                    "hashes": [{ "value": manual_sha1, "algo": 1 }],
                    "gameVersions": ["1.20.1", "NeoForge"],
                    "dependencies": []
                }
            ]
        })))
        .mount(&cf_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/direct-mod.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(direct_bytes.clone()))
        .mount(&cf_server)
        .await;

    // Modrinth SHA-1 batch fallback returns only fallback_sha1, not manual_sha1
    Mock::given(method("POST"))
        .and(path("/version_files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            fallback_sha1.clone(): {
                "id": "mr-ver-fallback",
                "project_id": "mr-proj-fallback",
                "files": [{
                    "url": format!("{}/cdn/fallback-mod.jar", mr_server.uri()),
                    "filename": "fallback-mod.jar",
                    "primary": true,
                    "hashes": { "sha1": fallback_sha1.clone() }
                }]
            }
        })))
        .mount(&mr_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cdn/fallback-mod.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(fallback_bytes.clone()))
        .mount(&mr_server)
        .await;

    // Mock /mods for blocked file website URL lookup
    Mock::given(method("POST"))
        .and(path("/mods"))
        .and(header("x-api-key", "cf-test-key-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{
                "id": 103,
                "slug": "manual-mod",
                "name": "Manual Mod",
                "summary": "Restricted",
                "downloadCount": 1000,
                "classId": 6,
                "links": { "websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/manual-mod" },
                "authors": [{ "name": "author" }],
                "categories": []
            }]
        })))
        .mount(&cf_server)
        .await;

    // Create a CurseForge modpack .zip with neoforge-1.20.1-47.1.106
    let cf_zip_path = dir.path().join("cf-pack.zip");
    {
        let f = std::fs::File::create(&cf_zip_path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        let manifest_json = serde_json::json!({
            "minecraft": {
                "version": "1.20.1",
                "modLoaders": [{ "id": "neoforge-1.20.1-47.1.106", "primary": true }]
            },
            "manifestType": "minecraftModpack",
            "manifestVersion": 1,
            "name": "CF NeoPack",
            "version": "1.2.0",
            "author": "Daniel",
            "files": [
                { "projectID": 101, "fileID": 1001, "required": true },
                { "projectID": 102, "fileID": 1002, "required": true },
                { "projectID": 103, "fileID": 1003, "required": true }
            ],
            "overrides": "overrides"
        });
        z.start_file("manifest.json", opts).unwrap();
        z.write_all(manifest_json.to_string().as_bytes()).unwrap();
        z.start_file("overrides/config/cf-pack.toml", opts).unwrap();
        z.write_all(b"enabled = true\n").unwrap();
        z.finish().unwrap();
    }

    // Unified inspect_instance_archive must now report supported == true
    let inspected = content
        .inspect_instance_archive(&cf_zip_path.to_string_lossy())
        .unwrap();
    assert_eq!(inspected.format, InstanceArchiveFormat::Curseforge);
    assert!(inspected.supported);
    assert_eq!(inspected.loader, LoaderKind::NeoForge);
    assert_eq!(inspected.loader_version.as_deref(), Some("47.1.106"));

    // Unified import_instance_archive delegates to curseforge_import_modpack
    let imported = content
        .import_instance_archive(
            &cf_zip_path.to_string_lossy(),
            InstanceImportArchiveInput::default(),
            "t-cf-import",
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(imported.format, InstanceArchiveFormat::Curseforge);
    assert_eq!(imported.manifest.name, "CF NeoPack");
    assert_eq!(imported.manifest.loader, LoaderKind::NeoForge);
    assert_eq!(imported.manifest.loader_version.as_deref(), Some("47.1.106"));
    assert_eq!(imported.blocked_files.len(), 1);
    assert_eq!(imported.blocked_files[0].mod_id, 103);
    assert_eq!(imported.blocked_files[0].file_id, 1003);
    assert_eq!(
        imported.blocked_files[0].download_page_url,
        "https://www.curseforge.com/minecraft/mc-mods/manual-mod/download/1003"
    );

    let game_root = core.paths.instance_game_root(&imported.manifest.id);
    assert!(game_root.join("mods/direct-mod.jar").is_file());
    assert!(game_root.join("mods/fallback-mod.jar").is_file());
    assert!(!game_root.join("mods/manual-mod.jar").exists());
    assert!(game_root.join("config/cf-pack.toml").is_file());

    // 5. Watch manual Downloads folder for the blocked file
    let downloads_dir = dir.path().join("fake-downloads");
    std::fs::create_dir_all(&downloads_dir).unwrap();
    // Place an ignored partial file and the real file
    std::fs::write(downloads_dir.join("manual-mod.jar.crdownload"), b"partial").unwrap();
    std::fs::write(downloads_dir.join("manual-mod.jar"), &manual_bytes).unwrap();

    let watch_res = content
        .curseforge_watch_manual_downloads(
            &imported.manifest.id,
            imported.blocked_files.clone(),
            Some(downloads_dir.as_path()),
            "t-cf-watch",
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(watch_res.resolved_files, vec!["manual-mod.jar".to_string()]);
    assert!(watch_res.remaining_blocked.is_empty());
    assert!(game_root.join("mods/manual-mod.jar").is_file());

    // 6. Export CurseForge modpack via /fingerprints/432
    Mock::given(method("POST"))
        .and(path("/fingerprints/432"))
        .and(header("x-api-key", "cf-test-key-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {
                "exactMatches": [{
                    "id": 101,
                    "file": {
                        "id": 1001,
                        "modId": 101,
                        "isAvailable": true,
                        "fileName": "direct-mod.jar",
                        "fileFingerprint": direct_fp
                    }
                }]
            }
        })))
        .mount(&cf_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/mods"))
        .and(header("x-api-key", "cf-test-key-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{
                "id": 101,
                "slug": "direct-mod",
                "name": "Direct Mod",
                "summary": "Direct",
                "downloadCount": 500,
                "classId": 6,
                "links": { "websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/direct-mod" },
                "authors": [{ "name": "DirectAuthor" }],
                "categories": []
            }]
        })))
        .mount(&cf_server)
        .await;

    let exported_zip = dir.path().join("exported-cf-pack.zip");
    let export_res = content
        .curseforge_export_modpack(
            &imported.manifest.id,
            CurseforgeExportModpackInput {
                output_path: exported_zip.to_string_lossy().to_string(),
                name: Some("Exported CF Pack".to_string()),
                version: "2.0.0".to_string(),
                author: Some("Daniel".to_string()),
                include_paths: None,
                exclude_paths: None,
            },
            "t-cf-export",
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(export_res.indexed_files_count, 1);
    assert!(export_res.overrides_files_count >= 3); // fallback-mod.jar, manual-mod.jar, config/cf-pack.toml
    assert!(export_res.total_size_bytes > 0);

    let exported_file = std::fs::File::open(&exported_zip).unwrap();
    let mut ez = zip::ZipArchive::new(exported_file).unwrap();
    let mut exported_manifest_str = String::new();
    ez.by_name("manifest.json")
        .unwrap()
        .read_to_string(&mut exported_manifest_str)
        .unwrap();
    let exported_manifest: serde_json::Value =
        serde_json::from_str(&exported_manifest_str).unwrap();
    assert_eq!(exported_manifest["name"], "Exported CF Pack");
    assert_eq!(
        exported_manifest["minecraft"]["modLoaders"][0]["id"],
        "neoforge-1.20.1-47.1.106"
    );
    assert_eq!(exported_manifest["files"].as_array().unwrap().len(), 1);
    assert_eq!(exported_manifest["files"][0]["projectID"], 101);
    assert_eq!(exported_manifest["files"][0]["fileID"], 1001);
    assert!(ez.by_name("modlist.html").is_ok());
    assert!(ez.by_name("overrides/config/cf-pack.toml").is_ok());
    assert!(ez.by_name("overrides/mods/fallback-mod.jar").is_ok());
    assert!(ez.by_name("overrides/mods/manual-mod.jar").is_ok());
    assert!(ez.by_name("overrides/mods/direct-mod.jar").is_err());

    // Clean up DPAPI key
    let cleared = content.curseforge_set_api_key(None).unwrap();
    assert_ne!(cleared.source, CurseforgeApiKeySource::Dpapi);
}

#[tokio::test]
async fn instance_clone_granular_filters_playtime_metadata_and_running_instance() {
    use onyx_core::instance::{
        CloneInstanceInput, InstanceOverrides, InstanceRunState, ManagedPackMetadata,
        MemoryOverride, UpdateInstanceInput,
    };
    use onyx_core::storage::{ContentIndexRecord, PlaytimeSessionRecord};

    let (_dir, core) = setup_test_core();

    // 1. Create source instance with overrides, managedPack, playtime, content_index, and full file tree
    let src = core
        .instances
        .create(CreateInstanceInput {
            name: "Base Survival".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: Some("emerald".to_string()),
            group_id: Some("grp_main".to_string()),
            notes: Some("My survival pack".to_string()),
        })
        .unwrap();

    core.instances
        .update(
            &src.id,
            UpdateInstanceInput {
                overrides: Some(InstanceOverrides {
                    memory: Some(MemoryOverride {
                        min_mb: 2048,
                        max_mb: 6144,
                    }),
                    global_data_packs_enabled: Some(true),
                    global_data_packs_path: Some("config/paxi/datapacks".to_string()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    core.instances
        .set_managed_pack(
            &src.id,
            Some(ManagedPackMetadata {
                provider: "modrinth".to_string(),
                project_id: Some("pack_proj".to_string()),
                version_id: Some("pack_ver".to_string()),
                name: "Fabulously Optimized".to_string(),
                version_number: "6.0.0".to_string(),
                summary: None,
            }),
        )
        .unwrap();
    core.instances.mark_launched(&src.id, 3600).unwrap();
    core.db
        .record_playtime(&PlaytimeSessionRecord {
            id: ulid::Ulid::new().to_string(),
            instance_id: src.id.clone(),
            started_at: 1_700_000_000,
            ended_at: 1_700_003_600,
            duration_secs: 3600,
        })
        .unwrap();

    core.db
        .upsert_content(&ContentIndexRecord {
            id: ulid::Ulid::new().to_string(),
            instance_id: src.id.clone(),
            kind: "mod".to_string(),
            provider: "modrinth".to_string(),
            project_id: Some("proj_sodium".to_string()),
            version_id: Some("ver_sodium".to_string()),
            name: "Sodium".to_string(),
            version: Some("0.6.0".to_string()),
            filename: "sodium.jar".to_string(),
            sha512: "a".repeat(128),
            enabled: true,
            installed_at: "2026-01-01T00:00:00Z".to_string(),
        })
        .unwrap();
    core.db
        .upsert_content(&ContentIndexRecord {
            id: ulid::Ulid::new().to_string(),
            instance_id: src.id.clone(),
            kind: "resourcepack".to_string(),
            provider: "modrinth".to_string(),
            project_id: Some("proj_rp".to_string()),
            version_id: Some("ver_rp".to_string()),
            name: "Faithful".to_string(),
            version: Some("1.0".to_string()),
            filename: "faithful.zip".to_string(),
            sha512: "b".repeat(128),
            enabled: true,
            installed_at: "2026-01-01T00:00:00Z".to_string(),
        })
        .unwrap();

    let src_dir = core.paths.instance_dir(&src.id);
    let src_game = core.paths.instance_game_root(&src.id);
    for (rel, bytes) in [
        ("mods/sodium.jar", b"sodium-bytes".as_slice()),
        ("config/sodium.json", b"{}".as_slice()),
        ("config/paxi/datapacks/terralith.zip", b"dp-zip".as_slice()),
        ("saves/World1/level.dat", b"level-dat".as_slice()),
        ("saves/World1/session.lock", b"lock".as_slice()),
        ("resourcepacks/faithful.zip", b"rp-zip".as_slice()),
        ("shaderpacks/bsl.zip", b"shader-zip".as_slice()),
        ("datapacks/global.zip", b"global-dp".as_slice()),
        ("screenshots/shot1.png", b"png-bytes".as_slice()),
        ("options.txt", b"fov:90\n".as_slice()),
        ("servers.dat", b"servers-nbt".as_slice()),
        ("kubejs/startup.js", b"// extra folder".as_slice()),
        ("logs/latest.log", b"log line".as_slice()),
        ("natives/lwjgl.dll", b"native".as_slice()),
        (".fabric/remapped.jar", b"cache".as_slice()),
    ] {
        let p = src_game.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
    }
    std::fs::create_dir_all(src_dir.join("mrpack")).unwrap();
    std::fs::write(src_dir.join("mrpack/state.json"), b"{}").unwrap();

    // 2. Full clone while source instance is RUNNING
    core.instances
        .set_run_state(&src.id, InstanceRunState::Running);
    let full_clone = core
        .instances
        .clone_instance(
            &src.id,
            CloneInstanceInput::default(),
            "t-clone-full",
            &CancellationToken::new(),
            |_| {},
        )
        .unwrap();

    assert_ne!(full_clone.manifest.id, src.id);
    assert_eq!(full_clone.manifest.name, "Base Survival (Copy)");
    assert_eq!(full_clone.manifest.group_id.as_deref(), Some("grp_main"));
    assert_eq!(full_clone.manifest.icon_key, "emerald");
    assert_eq!(full_clone.manifest.total_playtime_secs, 3600);
    assert!(full_clone.manifest.last_launched_at_utc.is_some());
    assert_eq!(
        full_clone.manifest.managed_pack.as_ref().unwrap().name,
        "Fabulously Optimized"
    );
    assert_eq!(
        full_clone
            .manifest
            .overrides
            .memory
            .as_ref()
            .unwrap()
            .max_mb,
        6144
    );

    let dst_dir = core.paths.instance_dir(&full_clone.manifest.id);
    let dst_game = core.paths.instance_game_root(&full_clone.manifest.id);
    assert!(dst_game.join("mods/sodium.jar").is_file());
    assert!(dst_game.join("config/sodium.json").is_file());
    assert!(dst_game.join("config/paxi/datapacks/terralith.zip").is_file());
    assert!(dst_game.join("saves/World1/level.dat").is_file());
    assert!(!dst_game.join("saves/World1/session.lock").exists());
    assert!(dst_game.join("resourcepacks/faithful.zip").is_file());
    assert!(dst_game.join("shaderpacks/bsl.zip").is_file());
    assert!(dst_game.join("datapacks/global.zip").is_file());
    assert!(dst_game.join("screenshots/shot1.png").is_file());
    assert!(dst_game.join("options.txt").is_file());
    assert!(dst_game.join("servers.dat").is_file());
    assert!(dst_game.join("kubejs/startup.js").is_file());
    assert!(dst_dir.join("mrpack/state.json").is_file());
    // Caches excluded
    assert!(!dst_game.join("logs/latest.log").exists());
    assert!(!dst_game.join("natives/lwjgl.dll").exists());
    assert!(!dst_game.join(".fabric/remapped.jar").exists());

    // SQLite metadata + playtime sessions copied
    assert_eq!(
        core.db
            .list_content(&full_clone.manifest.id, "mod")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        core.db
            .list_content(&full_clone.manifest.id, "resourcepack")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        core.db
            .total_playtime_secs(&full_clone.manifest.id)
            .unwrap(),
        3600
    );

    // 3. Granular selective clone (disable mods, saves, datapacks, screenshots, options, servers)
    let partial = core
        .instances
        .clone_instance(
            &src.id,
            CloneInstanceInput {
                name: Some("Clean Config Clone".to_string()),
                group_id: Some(None),
                icon_key: Some("crystal".to_string()),
                include_mods: false,
                include_config: true,
                include_saves: false,
                include_resourcepacks: true,
                include_shaderpacks: false,
                include_datapacks: false,
                include_options_txt: false,
                include_servers_dat: false,
                include_screenshots: false,
            },
            "t-clone-partial",
            &CancellationToken::new(),
            |_| {},
        )
        .unwrap();

    assert_eq!(partial.manifest.name, "Clean Config Clone");
    assert_eq!(partial.manifest.group_id, None);
    assert_eq!(partial.manifest.icon_key, "crystal");
    let p_dir = core.paths.instance_dir(&partial.manifest.id);
    let p_game = core.paths.instance_game_root(&partial.manifest.id);
    assert!(!p_game.join("mods/sodium.jar").exists());
    assert!(!p_dir.join("mrpack/state.json").exists());
    assert!(p_game.join("config/sodium.json").is_file());
    // Custom global datapacks path inside config/ respected include_datapacks == false
    assert!(!p_game.join("config/paxi/datapacks/terralith.zip").exists());
    assert!(!p_game.join("saves/World1/level.dat").exists());
    assert!(p_game.join("resourcepacks/faithful.zip").is_file());
    assert!(!p_game.join("shaderpacks/bsl.zip").exists());
    assert!(!p_game.join("datapacks/global.zip").exists());
    assert!(!p_game.join("screenshots/shot1.png").exists());
    assert!(!p_game.join("options.txt").exists());
    assert!(!p_game.join("servers.dat").exists());
    assert!(p_game.join("kubejs/startup.js").is_file());
    assert!(
        core.db
            .list_content(&partial.manifest.id, "mod")
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        core.db
            .list_content(&partial.manifest.id, "resourcepack")
            .unwrap()
            .len(),
        1
    );

    // 4. Cancelled clone does not leave orphaned instances behind
    let count_before = core.instances.list().unwrap().len();
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(matches!(
        core.instances.clone_instance(
            &src.id,
            CloneInstanceInput::default(),
            "t-clone-cancel",
            &cancelled,
            |_| {},
        ),
        Err(CoreError::Cancelled)
    ));
    assert_eq!(core.instances.list().unwrap().len(), count_before);
}

#[tokio::test]
async fn backups_world_restore_instance_snapshots_auto_triggers_and_retention() {
    use onyx_core::instance::{
        CreateInstanceBackupInput, InstanceBackupReason, InstanceRestoreMode, InstanceRunState,
        RestoreInstanceBackupInput, UpdateInstanceInput, WorldRestoreInput, WorldRestoreMode,
    };
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    let (_dir, core) = setup_test_core();

    // Configure strict retention policy for testing
    let mut settings = core.get_settings().unwrap();
    settings.backups.max_world_backups_per_world = 2;
    settings.backups.max_snapshots_per_instance = 2;
    settings.backups.auto_backup_before_version_change = true;
    settings.backups.include_saves_in_auto_backup = false;
    core.update_settings(settings).unwrap();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "BackupTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let game_root = core.paths.instance_game_root(&inst.id);
    let world_dir = game_root.join("saves").join("MyWorld");
    std::fs::create_dir_all(&world_dir).unwrap();
    std::fs::write(world_dir.join("level.dat"), b"original-world-v1").unwrap();
    std::fs::write(world_dir.join("marker.txt"), b"v1").unwrap();
    std::fs::create_dir_all(game_root.join("mods")).unwrap();
    std::fs::write(game_root.join("mods").join("sodium.jar"), b"sodium-v1").unwrap();
    std::fs::create_dir_all(game_root.join("logs")).unwrap();
    std::fs::write(game_root.join("logs").join("latest.log"), b"log").unwrap();

    // 1. World backup + retention pruning (3 backups created, max_world_backups_per_world == 2)
    let _b1 = core.instances.backup_world(&inst.id, "MyWorld").unwrap();
    let _b2 = core.instances.backup_world(&inst.id, "MyWorld").unwrap();
    let b3 = core.instances.backup_world(&inst.id, "MyWorld").unwrap();
    let world_backups = core
        .instances
        .list_world_backups(&inst.id, Some("MyWorld"))
        .unwrap();
    assert_eq!(world_backups.len(), 2);
    let latest_backup_name = std::path::Path::new(&b3.backup_path)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    assert!(world_backups.iter().any(|e| e.file_name == latest_backup_name));

    // Mutate world on disk, then restore in NewFolder mode (original untouched)
    std::fs::write(world_dir.join("marker.txt"), b"v2-mutated").unwrap();
    let restored_new = core
        .instances
        .restore_world_backup(
            &inst.id,
            WorldRestoreInput {
                backup_file_name: latest_backup_name.clone(),
                mode: WorldRestoreMode::NewFolder,
                target_folder_name: None,
            },
        )
        .unwrap();
    assert_eq!(restored_new.world.folder_name, "MyWorld (Restored)");
    assert_eq!(
        std::fs::read(game_root.join("saves/MyWorld (Restored)/marker.txt")).unwrap(),
        b"v1"
    );
    assert_eq!(std::fs::read(world_dir.join("marker.txt")).unwrap(), b"v2-mutated");

    // Running guard blocks world restore
    core.instances
        .set_run_state(&inst.id, InstanceRunState::Running);
    assert!(matches!(
        core.instances.restore_world_backup(
            &inst.id,
            WorldRestoreInput {
                backup_file_name: latest_backup_name.clone(),
                mode: WorldRestoreMode::Overwrite,
                target_folder_name: None,
            },
        ),
        Err(CoreError::Conflict { .. })
    ));
    core.instances
        .set_run_state(&inst.id, InstanceRunState::Idle);

    // Overwrite mode restores MyWorld back to v1
    let restored_ov = core
        .instances
        .restore_world_backup(
            &inst.id,
            WorldRestoreInput {
                backup_file_name: latest_backup_name.clone(),
                mode: WorldRestoreMode::Overwrite,
                target_folder_name: None,
            },
        )
        .unwrap();
    assert_eq!(restored_ov.world.folder_name, "MyWorld");
    assert_eq!(std::fs::read(world_dir.join("marker.txt")).unwrap(), b"v1");

    // Path traversal zip in backups/ is rejected cleanly
    let evil_zip_path = core.paths.instance_backups_dir(&inst.id).join("evil.zip");
    {
        let f = std::fs::File::create(&evil_zip_path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        z.start_file("../escape.txt", SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"boom").unwrap();
        z.finish().unwrap();
    }
    assert!(matches!(
        core.instances.restore_world_backup(
            &inst.id,
            WorldRestoreInput {
                backup_file_name: "evil.zip".to_string(),
                mode: WorldRestoreMode::NewFolder,
                target_folder_name: Some("EvilTarget".to_string()),
            },
        ),
        Err(CoreError::Validation { .. })
    ));
    core.instances
        .delete_world_backup(&inst.id, "evil.zip", false)
        .unwrap();

    // 2. Manual instance snapshot (with saves) + AsNewInstance restore
    let snap_manual = core
        .instances
        .create_instance_backup(
            &inst.id,
            CreateInstanceBackupInput {
                note: Some("Antes de testar shaders".to_string()),
                include_saves: true,
                include_screenshots: false,
            },
            InstanceBackupReason::Manual,
            "t-snap-1",
            &CancellationToken::new(),
            |_| {},
        )
        .unwrap();
    assert_eq!(snap_manual.reason, InstanceBackupReason::Manual);
    assert!(snap_manual.includes_saves);
    assert!(std::path::Path::new(&snap_manual.backup_path).is_file());

    let as_new = core
        .instances
        .restore_instance_backup(
            &inst.id,
            RestoreInstanceBackupInput {
                backup_id: snap_manual.id.clone(),
                mode: InstanceRestoreMode::AsNewInstance,
                new_name: Some("Restored Copy".to_string()),
                group_id: None,
            },
            "t-restore-new",
            &CancellationToken::new(),
            |_| {},
        )
        .unwrap();
    assert_ne!(as_new.manifest.id, inst.id);
    assert_eq!(as_new.manifest.name, "Restored Copy");
    assert!(
        core.paths
            .instance_game_root(&as_new.manifest.id)
            .join("mods/sodium.jar")
            .is_file()
    );

    // 3. Auto-backup triggered before changing MC version/loader (include_saves_in_auto_backup == false)
    core.instances
        .update(
            &inst.id,
            UpdateInstanceInput {
                minecraft_version: Some("1.21.5".to_string()),
                ..Default::default()
            },
        )
        .unwrap();

    let snaps = core.instances.list_instance_backups(Some(&inst.id)).unwrap();
    assert_eq!(snaps.len(), 2);
    let auto_snap = snaps
        .iter()
        .find(|s| s.reason == InstanceBackupReason::BeforeVersionChange)
        .expect("auto backup before version change should exist");
    assert_eq!(auto_snap.minecraft_version, "1.21.4");
    assert!(!auto_snap.includes_saves);

    // Mutate world + remove mod, then restore auto_snap InPlace:
    // MC version returns to 1.21.4, mod returns, AND current world marker is preserved because auto_snap had includes_saves == false!
    std::fs::write(world_dir.join("marker.txt"), b"progress-after-update").unwrap();
    std::fs::remove_file(game_root.join("mods/sodium.jar")).unwrap();
    let restored_in_place = core
        .instances
        .restore_instance_backup(
            &inst.id,
            RestoreInstanceBackupInput {
                backup_id: auto_snap.id.clone(),
                mode: InstanceRestoreMode::InPlace,
                new_name: None,
                group_id: None,
            },
            "t-restore-inplace",
            &CancellationToken::new(),
            |_| {},
        )
        .unwrap();
    assert_eq!(restored_in_place.manifest.id, inst.id);
    assert_eq!(restored_in_place.manifest.minecraft_version, "1.21.4");
    assert!(game_root.join("mods/sodium.jar").is_file());
    assert_eq!(
        std::fs::read(world_dir.join("marker.txt")).unwrap(),
        b"progress-after-update"
    );

    // 4. Retention pruning on 3rd snapshot keeps max_snapshots_per_instance == 2
    let _snap3 = core
        .instances
        .create_instance_backup(
            &inst.id,
            CreateInstanceBackupInput::default(),
            InstanceBackupReason::Manual,
            "t-snap-3",
            &CancellationToken::new(),
            |_| {},
        )
        .unwrap();
    let snaps_after = core.instances.list_instance_backups(Some(&inst.id)).unwrap();
    assert_eq!(snaps_after.len(), 2);

    // Delete one snapshot cleanly
    core.instances
        .delete_instance_backup(&inst.id, &snaps_after[0].id, false)
        .unwrap();
    assert_eq!(
        core.instances
            .list_instance_backups(Some(&inst.id))
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn worlds_import_and_export_zip_root_subfolder_collision_security_and_running_guard() {
    use onyx_core::instance::InstanceRunState;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    let (dir, core) = setup_test_core();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "WorldZipTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Vanilla,
            loader_version: None,
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    let saves_dir = core.paths.instance_game_root(&inst.id).join("saves");
    let world_dir = saves_dir.join("Skyblock");
    std::fs::create_dir_all(world_dir.join("region")).unwrap();
    std::fs::write(world_dir.join("level.dat"), b"skyblock-level").unwrap();
    std::fs::write(world_dir.join("region/r.0.0.mca"), b"region-bytes").unwrap();
    std::fs::write(world_dir.join("session.lock"), b"locked").unwrap();

    // 1. Export world to .zip (must contain Skyblock/level.dat and exclude session.lock)
    let export_zip = dir.path().join("exported-skyblock.zip");
    let exported = core
        .instances
        .export_world_zip(&inst.id, "Skyblock", &export_zip.to_string_lossy())
        .unwrap();
    assert_eq!(exported.folder_name, "Skyblock");
    assert_eq!(exported.files_packed, 2);
    assert!(exported.size_bytes > 0);
    {
        let f = std::fs::File::open(&export_zip).unwrap();
        let mut z = zip::ZipArchive::new(f).unwrap();
        assert!(z.by_name("Skyblock/level.dat").is_ok());
        assert!(z.by_name("Skyblock/region/r.0.0.mca").is_ok());
        assert!(z.by_name("Skyblock/session.lock").is_err());
    }

    // 2. Import exported .zip (subfolder level.dat) -> auto-deduplicates to "Skyblock (2)"
    let imp_sub = core
        .instances
        .import_world_zip(&inst.id, &export_zip.to_string_lossy(), None)
        .unwrap();
    assert_eq!(imp_sub.world.folder_name, "Skyblock (2)");
    assert_eq!(imp_sub.files_extracted, 2);
    assert!(saves_dir.join("Skyblock (2)/level.dat").is_file());
    assert!(saves_dir.join("Skyblock (2)/region/r.0.0.mca").is_file());

    // Explicit existing targetFolderName -> CoreError::Conflict
    assert!(matches!(
        core.instances
            .import_world_zip(&inst.id, &export_zip.to_string_lossy(), Some("Skyblock")),
        Err(CoreError::Conflict { .. })
    ));

    // 3. Import .zip with level.dat at root (plus __MACOSX and session.lock ignored)
    let root_zip = dir.path().join("AdventureMap.zip");
    {
        let f = std::fs::File::create(&root_zip).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        z.start_file("level.dat", opts).unwrap();
        z.write_all(b"adventure-level").unwrap();
        z.start_file("session.lock", opts).unwrap();
        z.write_all(b"ignore-me").unwrap();
        z.start_file("__MACOSX/._level.dat", opts).unwrap();
        z.write_all(b"mac-meta").unwrap();
        z.finish().unwrap();
    }
    let imp_root = core
        .instances
        .import_world_zip(&inst.id, &root_zip.to_string_lossy(), None)
        .unwrap();
    assert_eq!(imp_root.world.folder_name, "AdventureMap");
    assert_eq!(imp_root.files_extracted, 1);
    assert!(saves_dir.join("AdventureMap/level.dat").is_file());
    assert!(!saves_dir.join("AdventureMap/session.lock").exists());

    // 4. Reject zip missing level.dat and zip with path traversal
    let no_level_zip = dir.path().join("not-a-world.zip");
    {
        let f = std::fs::File::create(&no_level_zip).unwrap();
        let mut z = zip::ZipWriter::new(f);
        z.start_file("readme.txt", SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"hello").unwrap();
        z.finish().unwrap();
    }
    assert!(matches!(
        core.instances
            .import_world_zip(&inst.id, &no_level_zip.to_string_lossy(), None),
        Err(CoreError::Validation { .. })
    ));

    let evil_zip = dir.path().join("evil-world.zip");
    {
        let f = std::fs::File::create(&evil_zip).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        z.start_file("level.dat", opts).unwrap();
        z.write_all(b"ok").unwrap();
        z.start_file("../escape.txt", opts).unwrap();
        z.write_all(b"boom").unwrap();
        z.finish().unwrap();
    }
    assert!(matches!(
        core.instances
            .import_world_zip(&inst.id, &evil_zip.to_string_lossy(), None),
        Err(CoreError::Validation { .. })
    ));

    // 5. Running guard blocks both import and export
    core.instances
        .set_run_state(&inst.id, InstanceRunState::Running);
    assert!(matches!(
        core.instances
            .export_world_zip(&inst.id, "Skyblock", &export_zip.to_string_lossy()),
        Err(CoreError::Conflict { .. })
    ));
    assert!(matches!(
        core.instances
            .import_world_zip(&inst.id, &root_zip.to_string_lossy(), Some("BlockedWorld")),
        Err(CoreError::Conflict { .. })
    ));
}

#[tokio::test]
async fn storage_usage_report_and_safe_cleanups_with_running_guard() {
    use onyx_core::instance::InstanceRunState;
    use onyx_core::storage::{HttpCacheEntry, StorageCategoryKind, StorageCleanupTarget};

    let (_dir, core) = setup_test_core();

    // Create a 1.21.4 instance (requires Java 21)
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "ModernPack".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            icon_key: None,
            group_id: None,
            notes: None,
        })
        .unwrap();

    // Populate updates/, skins/online-cache/, skins/library/, and two managed Java runtimes (21 in-use, 8 unused)
    std::fs::create_dir_all(core.paths.updates_dir().join("0.5.0")).unwrap();
    std::fs::write(
        core.paths.updates_dir().join("0.5.0/Onyx-Launcher-x64.exe"),
        vec![0u8; 4096],
    )
    .unwrap();

    std::fs::create_dir_all(core.paths.skins_dir().join("online-cache")).unwrap();
    std::fs::write(
        core.paths.skins_dir().join("online-cache/abc.png"),
        vec![1u8; 2048],
    )
    .unwrap();
    std::fs::create_dir_all(core.paths.skins_dir().join("library")).unwrap();
    std::fs::write(
        core.paths.skins_dir().join("library/keep.png"),
        vec![2u8; 1024],
    )
    .unwrap();

    let java21_dir = core.paths.java_dir().join("temurin-21");
    let java8_dir = core.paths.java_dir().join("temurin-8");
    std::fs::create_dir_all(&java21_dir).unwrap();
    std::fs::create_dir_all(&java8_dir).unwrap();
    std::fs::write(java21_dir.join("rt.bin"), vec![3u8; 8192]).unwrap();
    std::fs::write(java8_dir.join("rt.bin"), vec![4u8; 8192]).unwrap();

    // Insert 1 expired and 1 eternal http_cache row
    core.db
        .upsert_http_cache(&HttpCacheEntry {
            url: "https://example.com/expired".to_string(),
            etag: None,
            last_modified: None,
            sha256: None,
            path: "meta/expired.json".to_string(),
            expires_at: Some(1_000_000_000),
            eternal: false,
        })
        .unwrap();
    core.db
        .upsert_http_cache(&HttpCacheEntry {
            url: "https://example.com/eternal".to_string(),
            etag: None,
            last_modified: None,
            sha256: None,
            path: "libraries/foo.jar".to_string(),
            expires_at: Some(1_000_000_000),
            eternal: true,
        })
        .unwrap();

    // 1. Inspect usage report
    let report = core.storage_get_usage().unwrap();
    assert!(report.total_size_bytes > 0);
    assert_eq!(report.http_cache_total_entries, 2);
    assert_eq!(report.http_cache_expired_entries, 1);
    assert_eq!(report.unused_java_runtimes.len(), 1);
    assert_eq!(report.unused_java_runtimes[0].major, 8);
    assert_eq!(report.unused_java_runtimes[0].folder_name, "temurin-8");
    let updates_cat = report
        .categories
        .iter()
        .find(|c| c.kind == StorageCategoryKind::Updates)
        .unwrap();
    assert_eq!(updates_cat.cleanable_bytes, 4096);

    // 2. Cleanup updates, http_cache, and skinOnlineCache (preserving skins/library!)
    let res_upd = core.storage_cleanup(StorageCleanupTarget::Updates).unwrap();
    assert!(res_upd.removed_items >= 1);
    assert_eq!(res_upd.freed_bytes, 4096);

    let res_http = core
        .storage_cleanup(StorageCleanupTarget::HttpCache)
        .unwrap();
    assert_eq!(res_http.removed_items, 1);
    assert_eq!(core.db.http_cache_stats().unwrap(), (1, 0));

    let res_skins = core
        .storage_cleanup(StorageCleanupTarget::SkinOnlineCache)
        .unwrap();
    assert_eq!(res_skins.freed_bytes, 2048);
    assert!(core.paths.skins_dir().join("library/keep.png").is_file());

    // 3. Unused Java cleanup blocks while an instance is running, succeeds when idle
    core.instances
        .set_run_state(&inst.id, InstanceRunState::Running);
    assert!(matches!(
        core.storage_cleanup(StorageCleanupTarget::UnusedJava),
        Err(CoreError::Conflict { .. })
    ));
    core.instances
        .set_run_state(&inst.id, InstanceRunState::Idle);

    let res_java = core
        .storage_cleanup(StorageCleanupTarget::UnusedJava)
        .unwrap();
    assert_eq!(res_java.removed_items, 1);
    assert_eq!(res_java.freed_bytes, 8192);
    assert!(!java8_dir.exists());
    assert!(java21_dir.is_dir());
}

#[test]
fn test_cli_args_parser() {
    use onyx_core::cli::{CliAction, parse_cli_args};

    let empty = parse_cli_args::<[&str; 0], &str>([]);
    assert!(empty.data_dir.is_none());
    assert!(empty.action.is_empty());

    let parsed = parse_cli_args([
        "-d",
        r"D:\PortableOnyx",
        "--launch=inst_01",
        "--server",
        "play.example.net:25565",
        "--world=Survival",
        "--offline",
        "Alex",
        "--unknown-flag",
    ]);
    assert_eq!(
        parsed.data_dir.as_deref(),
        Some(std::path::Path::new(r"D:\PortableOnyx"))
    );
    assert_eq!(
        parsed.action,
        CliAction {
            launch_instance: Some("inst_01".to_string()),
            server: Some("play.example.net:25565".to_string()),
            world: Some("Survival".to_string()),
            offline_username: Some("Alex".to_string()),
        }
    );
}

#[test]
fn test_net_hot_reload_and_proxy_password_dpapi() {
    let dir = TempDir::new().unwrap();
    let paths = DataPaths::from_root(dir.path().to_path_buf()).unwrap();
    let core = OnyxCore::from_paths(paths).unwrap();

    // 1. Hot-reload network concurrency and retry_limit without restarting core.
    let mut settings = core.get_settings().unwrap();
    settings.network.max_concurrent_downloads = 12;
    settings.network.retry_limit = 5;
    settings.proxy.kind = onyx_core::storage::ProxyKind::Http;
    settings.proxy.host = Some("127.0.0.1".to_string());
    settings.proxy.port = Some(8888);
    settings.proxy.username = Some("alice".to_string());
    core.update_settings(settings).unwrap();

    assert_eq!(core.net.current_retry_limit(), 5);
    assert_eq!(core.net.current_concurrency_limit(), 12);

    // 2. Store proxy password via DPAPI; settings.json must NOT contain plaintext password.
    let updated = core
        .set_proxy_password(Some("super-secret-proxy-pass".to_string()))
        .unwrap();
    assert_eq!(
        updated.proxy.password_secret_key.as_deref(),
        Some(onyx_core::PROXY_PASSWORD_SECRET_KEY)
    );
    let raw_settings = std::fs::read_to_string(core.paths.settings_file()).unwrap();
    assert!(!raw_settings.contains("super-secret-proxy-pass"));
    assert_eq!(
        core.secrets
            .get(onyx_core::PROXY_PASSWORD_SECRET_KEY)
            .unwrap()
            .as_deref(),
        Some("super-secret-proxy-pass")
    );

    // 3. Clearing proxy password removes secret from DPAPI and clears password_secret_key.
    let cleared = core.set_proxy_password(None).unwrap();
    assert!(cleared.proxy.password_secret_key.is_none());
    assert!(
        core.secrets
            .get(onyx_core::PROXY_PASSWORD_SECRET_KEY)
            .unwrap()
            .is_none()
    );
}

#[test]
fn test_servers_dat_in_place_nbt_and_world_rename() {
    use onyx_core::instance::{SavedServerInput, ServerResourcePackPolicy};
    use onyx_core::storage::nbt::{NbtValue, read_nbt_auto, read_nbt_raw, write_nbt_gzip, write_nbt_raw};
    use std::collections::BTreeMap;

    let dir = TempDir::new().unwrap();
    let paths = DataPaths::from_root(dir.path().to_path_buf()).unwrap();
    let core = OnyxCore::from_paths(paths).unwrap();
    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "NbtTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Vanilla,
            loader_version: None,
            group_id: None,
            icon_key: None,
            notes: None,
        })
        .unwrap();

    // 1. Seed servers.dat with unknown root tag + unknown per-server tags (e.g. preventsChatReports).
    let game_root = core.paths.instance_game_root(&inst.id);
    std::fs::create_dir_all(&game_root).unwrap();
    let mut s1 = BTreeMap::new();
    s1.insert("name".to_string(), NbtValue::String("Original".to_string()));
    s1.insert("ip".to_string(), NbtValue::String("mc.example.org".to_string()));
    s1.insert("preventsChatReports".to_string(), NbtValue::Byte(1));
    s1.insert("hidden".to_string(), NbtValue::Byte(0));

    let mut root = BTreeMap::new();
    root.insert("customRootMeta".to_string(), NbtValue::Int(99));
    root.insert("servers".to_string(), NbtValue::List(10, vec![NbtValue::Compound(s1)]));
    std::fs::write(game_root.join("servers.dat"), write_nbt_raw(&root).unwrap()).unwrap();

    // Mutate server 0 in-place and add a second server, then reorder.
    core.instances
        .upsert_server(
            &inst.id,
            Some(0),
            SavedServerInput {
                name: "Updated".to_string(),
                ip: "play.example.org".to_string(),
                resource_pack_policy: ServerResourcePackPolicy::Enabled,
            },
        )
        .unwrap();
    core.instances
        .upsert_server(
            &inst.id,
            None,
            SavedServerInput {
                name: "Second".to_string(),
                ip: "second.example.org".to_string(),
                resource_pack_policy: ServerResourcePackPolicy::Prompt,
            },
        )
        .unwrap();
    core.instances.reorder_server(&inst.id, 0, 1).unwrap();

    let raw_after = read_nbt_raw(&std::fs::read(game_root.join("servers.dat")).unwrap()).unwrap();
    assert_eq!(
        raw_after.get("customRootMeta").and_then(NbtValue::as_i32),
        Some(99)
    );
    let list = raw_after.get("servers").and_then(NbtValue::as_list).unwrap();
    assert_eq!(list.len(), 2);
    let moved = list[1].as_compound().unwrap();
    assert_eq!(moved.get("name").and_then(NbtValue::as_str), Some("Updated"));
    assert_eq!(
        moved.get("preventsChatReports").and_then(NbtValue::as_i8),
        Some(1)
    );
    assert_eq!(moved.get("hidden").and_then(NbtValue::as_i8), Some(0));

    // 2. Seed world with extra NBT tag in level.dat and test world_rename (with and without folder rename).
    let saves = game_root.join("saves");
    let world_dir = saves.join("MyWorld");
    std::fs::create_dir_all(&world_dir).unwrap();
    let mut data = BTreeMap::new();
    data.insert("LevelName".to_string(), NbtValue::String("Old Title".to_string()));
    data.insert("GameType".to_string(), NbtValue::Int(0));
    data.insert("CustomWorldTag".to_string(), NbtValue::Int(42));
    let mut level_root = BTreeMap::new();
    level_root.insert("Data".to_string(), NbtValue::Compound(data));
    std::fs::write(
        world_dir.join("level.dat"),
        write_nbt_gzip(&level_root).unwrap(),
    )
    .unwrap();

    // Rename title only (keep folder name).
    let renamed = core
        .instances
        .rename_world(&inst.id, "MyWorld", "New Title", false)
        .unwrap();
    assert_eq!(renamed.folder_name, "MyWorld");
    assert_eq!(renamed.name, "New Title");
    let parsed_lvl = read_nbt_auto(&std::fs::read(world_dir.join("level.dat")).unwrap()).unwrap();
    let parsed_data = parsed_lvl.get("Data").and_then(NbtValue::as_compound).unwrap();
    assert_eq!(
        parsed_data.get("CustomWorldTag").and_then(NbtValue::as_i32),
        Some(42)
    );

    // Rename title AND physical folder.
    let renamed_folder = core
        .instances
        .rename_world(&inst.id, "MyWorld", "Renamed World", true)
        .unwrap();
    assert_eq!(renamed_folder.folder_name, "Renamed World");
    assert_eq!(renamed_folder.name, "Renamed World");
    assert!(!world_dir.exists());
    assert!(saves.join("Renamed World").join("level.dat").is_file());

    // Conflict when target folder already exists.
    std::fs::create_dir_all(saves.join("Taken")).unwrap();
    assert!(matches!(
        core.instances.rename_world(&inst.id, "Renamed World", "Taken", true),
        Err(CoreError::Conflict { .. })
    ));
}

#[test]
fn test_legacy_asset_reconstruction_hardlink_and_repair() {
    use onyx_core::launch::reconstruct_legacy_asset;

    let dir = TempDir::new().unwrap();
    let obj_path = dir.path().join("objects/ab/abcdef");
    std::fs::create_dir_all(obj_path.parent().unwrap()).unwrap();
    std::fs::write(&obj_path, b"hello legacy sound").unwrap();

    let virtual_root = dir.path().join("virtual/legacy");
    // First call creates target.
    assert!(reconstruct_legacy_asset(&obj_path, &virtual_root, "sounds/click.ogg", 18).unwrap());
    let target = virtual_root.join("sounds/click.ogg");
    assert_eq!(std::fs::read(&target).unwrap(), b"hello legacy sound");

    // Second call with matching size skips cleanly.
    assert!(!reconstruct_legacy_asset(&obj_path, &virtual_root, "sounds/click.ogg", 18).unwrap());

    // Replace target with a separate truncated file (without mutating the hardlinked source inode) to trigger repair.
    std::fs::remove_file(&target).unwrap();
    std::fs::write(&target, b"bad").unwrap();
    assert!(reconstruct_legacy_asset(&obj_path, &virtual_root, "sounds/click.ogg", 18).unwrap());
    assert_eq!(std::fs::read(&target).unwrap(), b"hello legacy sound");

    // Path traversal is safely ignored.
    assert!(!reconstruct_legacy_asset(&obj_path, &virtual_root, "../escape.ogg", 18).unwrap());
    assert!(!dir.path().join("virtual/escape.ogg").exists());
}

#[test]
fn test_low_memory_check_and_srv_host_parsing() {
    use onyx_core::launch::{evaluate_memory_warning, parse_srv_lookup_host};

    let ok_check = evaluate_memory_warning(512, 4096, 16384, 10240, true);
    assert!(!ok_check.low_memory);
    assert!(ok_check.message.is_none());

    let low_check = evaluate_memory_warning(512, 6144, 16384, 6500, true);
    assert!(low_check.low_memory);
    assert!(low_check.message.is_some());

    assert_eq!(
        parse_srv_lookup_host("play.hypixel.net"),
        Some("play.hypixel.net".to_string())
    );
    assert_eq!(
        parse_srv_lookup_host("play.hypixel.net:25565"),
        Some("play.hypixel.net".to_string())
    );
    assert_eq!(parse_srv_lookup_host("play.hypixel.net:25566"), None);
    assert_eq!(parse_srv_lookup_host("127.0.0.1"), None);
    assert_eq!(parse_srv_lookup_host("localhost"), None);
    assert_eq!(parse_srv_lookup_host("[::1]:25565"), None);
}

#[tokio::test]
async fn test_msa_background_refresh_skips_in_use_and_offline_fallback() {
    use onyx_core::auth::{
        Account, AccountKind, AccountState, AuthEndpoints, AuthService, PROACTIVE_REFRESH_WINDOW_SECS,
        SkinVariant,
    };

    let dir = TempDir::new().unwrap();
    let paths = DataPaths::from_root(dir.path().to_path_buf()).unwrap();
    let db = Database::open(&paths.database_file()).unwrap();
    let secrets = SecretStore::new(paths.secrets_file());
    let net = NetClient::new(
        &onyx_core::storage::NetworkSettings::default(),
        &onyx_core::storage::ProxySettings::default(),
        None,
        db,
    )
    .unwrap();

    let server = MockServer::start().await;
    let endpoints = AuthEndpoints {
        msa_token_url: format!("{}/token", server.uri()),
        xbox_user_auth_url: format!("{}/xbl", server.uri()),
        xbox_xsts_auth_url: format!("{}/xsts", server.uri()),
        mc_launcher_login_url: format!("{}/mc/login", server.uri()),
        mc_entitlements_url: format!("{}/mc/entitlements", server.uri()),
        mc_profile_url: format!("{}/mc/profile", server.uri()),
        ..AuthEndpoints::default()
    };
    let auth = AuthService::with_endpoints(
        paths.clone(),
        secrets.clone(),
        net,
        "test-client".to_string(),
        endpoints,
    );

    // Seed an MSA account with an expired MC token.
    let acc_id = "11112222333344445555666677778888";
    let expired_tokens = serde_json::json!({
        "client_id": "test-client",
        "msa_access_token": "old_msa",
        "msa_refresh_token": "old_refresh",
        "mc_access_token": "old_mc",
        "mc_expires_at_utc": (chrono::Utc::now() - chrono::Duration::minutes(10)).to_rfc3339(),
    });
    secrets
        .set(&format!("account:{acc_id}:tokens"), &expired_tokens.to_string())
        .unwrap();
    let accounts_doc = serde_json::json!({
        "schema_version": 1,
        "accounts": [Account {
            id: acc_id.to_string(),
            kind: AccountKind::Msa,
            username: "Steve".to_string(),
            active: true,
            state: AccountState::Online,
            owns_minecraft: true,
            can_play_minecraft: true,
            skin_path: None,
            skin_variant: SkinVariant::Classic,
            capes: Vec::new(),
            active_cape_id: None,
            last_error: None,
        }]
    });
    std::fs::write(
        paths.accounts_file(),
        serde_json::to_vec_pretty(&accounts_doc).unwrap(),
    )
    .unwrap();

    // 1. Account locked by active game session is skipped by background refresh.
    assert!(auth.needs_proactive_refresh(acc_id, PROACTIVE_REFRESH_WINDOW_SECS).unwrap());
    auth.acquire_account_lock(acc_id).unwrap();
    let cancel = CancellationToken::new();
    let skipped = auth
        .refresh_expiring_accounts(PROACTIVE_REFRESH_WINDOW_SECS, &cancel)
        .await;
    assert!(skipped.is_empty());
    auth.release_account_lock(acc_id);

    // 2. When Microsoft token endpoint returns HTTP 503, resolve_session_for_launch falls back to offline cleanly.
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(503).set_body_json(serde_json::json!({
            "error": "temporarily_unavailable"
        })))
        .mount(&server)
        .await;

    let resolved = auth
        .resolve_session_for_launch(Some(acc_id), false, false, &cancel)
        .await
        .unwrap();
    assert!(resolved.offline_fallback_reason.is_some());
    assert_eq!(resolved.session.access_token, "0");
    assert_eq!(resolved.session.player_name, "Steve");
    let after = auth.get_account(acc_id).unwrap();
    assert_eq!(after.state, AccountState::Offline);
}

#[test]
fn test_mrpack_optional_policy_defaults_to_disable() {
    use onyx_core::content::MrpackOptionalPolicy;
    // Prism Launcher exports disabled mods in .mrpack as env.client = "optional";
    // defaulting to Disable prevents re-enabling disabled/incompatible mods on import.
    assert_eq!(MrpackOptionalPolicy::default(), MrpackOptionalPolicy::Disable);
}

#[test]
fn test_instance_delete_handles_readonly_files_without_access_denied() {
    let dir = TempDir::new().unwrap();
    let paths = DataPaths::from_root(dir.path().to_path_buf()).unwrap();
    let core = OnyxCore::from_paths(paths).unwrap();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "ReadOnlyDeleteTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Vanilla,
            loader_version: None,
            group_id: None,
            icon_key: None,
            notes: None,
        })
        .unwrap();

    let nested = core
        .paths
        .instance_game_root(&inst.id)
        .join("config")
        .join("modpack_defaults");
    std::fs::create_dir_all(&nested).unwrap();
    let ro_file = nested.join("options.txt");
    std::fs::write(&ro_file, b"key=value").unwrap();
    let mut perms = std::fs::metadata(&ro_file).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&ro_file, perms).unwrap();

    // Deleting with move_to_trash = false (and clearing readonly) must succeed cleanly.
    core.instances.delete(&inst.id, false).unwrap();
    assert!(!core.paths.instance_dir(&inst.id).exists());
    assert!(core.instances.list().unwrap().is_empty());
}

#[test]
fn manual_dropped_resourcepacks_shaders_datapacks_and_worlds_are_discovered() {
    use onyx_core::content::{ContentKind, DataPackScope};
    use std::io::Write;

    let dir = TempDir::new().unwrap();
    let paths = DataPaths::from_root(dir.path().to_path_buf()).unwrap();
    let core = OnyxCore::from_paths(paths).unwrap();

    let inst = core
        .instances
        .create(CreateInstanceInput {
            name: "ManualContentTest".to_string(),
            minecraft_version: "1.21.4".to_string(),
            loader: LoaderKind::Fabric,
            loader_version: Some("0.16.10".to_string()),
            group_id: None,
            icon_key: None,
            notes: None,
        })
        .unwrap();

    let game_root = core.paths.instance_game_root(&inst.id);

    // 1. Manually dropped resourcepacks (.zip, folder, and duplicate enabled+disabled)
    let rp_dir = game_root.join("resourcepacks");
    std::fs::create_dir_all(rp_dir.join("UnpackedRP")).unwrap();
    std::fs::write(
        rp_dir.join("UnpackedRP").join("pack.mcmeta"),
        r#"{"pack":{"pack_format":46,"description":"Manual folder RP"}}"#,
    )
    .unwrap();
    {
        let f = std::fs::File::create(rp_dir.join("ManualRP.zip")).unwrap();
        let mut z = zip::ZipWriter::new(f);
        z.start_file("pack.mcmeta", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(br#"{"pack":{"pack_format":46,"description":"Manual zip RP"}}"#)
            .unwrap();
        z.finish().unwrap();
    }
    // Duplicate disabled copy must be deduplicated in favor of enabled
    std::fs::write(rp_dir.join("ManualRP.zip.disabled"), b"stale").unwrap();

    let rps = core
        .content
        .list_local_packs(&inst.id, ContentKind::Resourcepack)
        .unwrap();
    assert_eq!(rps.len(), 2);
    let zip_rp = rps.iter().find(|p| p.file_name == "ManualRP.zip").unwrap();
    assert!(zip_rp.enabled);
    assert_eq!(zip_rp.description.as_deref(), Some("Manual zip RP"));
    let dir_rp = rps.iter().find(|p| p.file_name == "UnpackedRP").unwrap();
    assert!(dir_rp.is_directory);
    assert!(dir_rp.enabled);

    // 2. Manually dropped shaders (.zip and folder)
    let sh_dir = game_root.join("shaderpacks");
    std::fs::create_dir_all(sh_dir.join("UnpackedShader")).unwrap();
    std::fs::write(sh_dir.join("BSL_v8.zip"), b"shader-zip").unwrap();

    let shaders = core
        .content
        .list_local_packs(&inst.id, ContentKind::Shader)
        .unwrap();
    assert_eq!(shaders.len(), 2);
    assert!(shaders.iter().any(|s| s.file_name == "BSL_v8.zip" && s.enabled));
    assert!(shaders.iter().any(|s| s.file_name == "UnpackedShader" && s.is_directory));

    // 3. Manually dropped world folder in saves/
    let world_dir = game_root.join("saves").join("MyManualMap");
    std::fs::create_dir_all(&world_dir).unwrap();
    let worlds = core.instances.list_worlds(&inst.id).unwrap();
    assert_eq!(worlds.len(), 1);
    assert_eq!(worlds[0].folder_name, "MyManualMap");

    // 4. Manually dropped datapacks (global + world)
    let global_dp = game_root.join("datapacks");
    std::fs::create_dir_all(global_dp.join("CustomGlobalDP").join("data")).unwrap();
    std::fs::write(global_dp.join("Tectonic.zip"), b"dp-zip").unwrap();
    std::fs::write(global_dp.join("Tectonic.zip.disabled"), b"dp-zip-old").unwrap();

    let world_dp = world_dir.join("datapacks");
    std::fs::create_dir_all(&world_dp).unwrap();
    std::fs::write(world_dp.join("Terralith.zip"), b"world-dp").unwrap();

    let global_dps = core
        .content
        .list_datapacks(&inst.id, &DataPackScope::Global)
        .unwrap();
    assert_eq!(global_dps.len(), 2);
    assert!(global_dps.iter().any(|d| d.file_name == "Tectonic.zip" && d.enabled));
    assert!(global_dps.iter().any(|d| d.file_name == "CustomGlobalDP" && d.has_data_dir));

    let world_dps = core
        .content
        .list_datapacks(
            &inst.id,
            &DataPackScope::World {
                world_folder: "MyManualMap".to_string(),
            },
        )
        .unwrap();
    assert_eq!(world_dps.len(), 1);
    assert_eq!(world_dps[0].file_name, "Terralith.zip");
}

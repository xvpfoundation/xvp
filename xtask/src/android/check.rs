//! Check the Android SDK, and then once more the way an app gets it.
use super::{
    TARGETS,
    library::{ENGINE, FFMPEG, Library},
    sdk, tool,
};
use crate::{Result, command, execute};
use std::{fs, path::Path};

pub(super) const VERSION: &str = env!("CARGO_PKG_VERSION");
/// All native libraries that we publish.
pub(super) const LIBRARIES: [&Library; 2] = [&ENGINE, &FFMPEG];
/// Where `gradle publish` puts everything.
pub(super) const REPOSITORY: &str = "packages/xvp-android/build/repo";
/// What is in each of the published artifacts, and in the app below, for a look.
pub(super) const PUBLISHED: &str = "target/xvp-android/published";
/// An app that knows nothing of us but this folder.
const CONSUMER: &str = "packages/xvp-android/consumer";
/// What the engine has every app ask for.
const PERMISSIONS: [&str; 2] = [
    "android.permission.INTERNET",
    "android.permission.ACCESS_NETWORK_STATE",
];
/// What an app asks for only if it takes the media session.
const SESSION_PERMISSIONS: [&str; 2] = [
    "android.permission.FOREGROUND_SERVICE",
    "android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK",
];
/// What the downloads ask for. No other artifact adds anything.
const DOWNLOADS_PERMISSIONS: [&str; 6] = [
    "android.permission.ACCESS_NETWORK_STATE",
    "android.permission.FOREGROUND_SERVICE",
    "android.permission.POST_NOTIFICATIONS",
    "android.permission.RECEIVE_BOOT_COMPLETED",
    "android.permission.RUN_USER_INITIATED_JOBS",
    "android.permission.WAKE_LOCK",
];

pub(crate) fn check() -> Result {
    sdk()?;
    execute(
        command("cargo")
            // The tests as well, because some of them exist only there.
            .args(["clippy", "--locked", "--all-targets"])
            .args(["-p", "xvp-android", "-p", "xvp-android-library"])
            .args(TARGETS.iter().flat_map(|(target, _)| ["--target", target]))
            .args(["--", "-D", "warnings"]),
    )?;
    execute(
        command("gradle")
            .args(["-p", "packages/xvp-android"])
            // All that is wrong at once, and not only the first of it.
            .arg("--continue")
            // Lint does not see a change that is only in a manifest, so it looks each time.
            .args(["lintReportDebug", "--rerun", "check"])
            .args(["assembleRelease", "assembleDebugAndroidTest", "publish"]),
    )?;
    published(Path::new("."))
}

/// Let the app use what the checkout in `root` has published, and look at what both contain.
pub(super) fn published(root: &Path) -> Result {
    let parts = Path::new(PUBLISHED);
    if parts.exists() {
        fs::remove_dir_all(parts)?;
    }
    let repository = root.join(REPOSITORY).join("com/xvpfoundation/xvp");
    for artifact in fs::read_dir(&repository)? {
        let artifact = artifact?.file_name().to_string_lossy().into_owned();
        let files = repository.join(&artifact).join(VERSION);
        let start = format!("{artifact}-{VERSION}");
        for end in [".pom", ".module", "-sources.jar", "-javadoc.jar"] {
            let file = files.join(start.clone() + end);
            fs::metadata(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        }
        content(
            &files.join(start + ".aar"),
            &artifact,
            &parts.join(&artifact),
        )?;
    }
    for library in LIBRARIES {
        let folder = parts.join(library.artifact).join("jni");
        for (_, abi) in TARGETS {
            library.check_published(&folder.join(abi).join(library.name), abi)?;
        }
    }

    let consumer = root.join(CONSUMER);
    let gradle = |more: &[&str]| {
        execute(
            command("gradle")
                .arg("-p")
                .arg(&consumer)
                .arg(format!("-Pxvp={VERSION}"))
                .args(more),
        )
    };
    let has_oldest = sdk()?.join("platforms/android-35").is_dir();
    if has_oldest {
        gradle(&["-Plow", "assembleDebug"])?;
    }
    gradle(&["assembleRelease", "testDebugUnitTest"])?;
    let outputs = consumer.join("build/outputs");
    let app = outputs.join("apk/release/consumer-release.apk");
    kept(&fs::read_to_string(
        outputs.join("mapping/release/seeds.txt"),
    )?)?;

    let used = parts.join("app");
    unzip(&app, &used)?;
    for (_, abi) in TARGETS {
        let file = Path::new(abi).join(ENGINE.name);
        let ours = parts.join(ENGINE.artifact).join("jni").join(&file);
        if fs::read(ours)? != fs::read(used.join("lib").join(&file))? {
            return Err(format!("An app gets another library for {abi} than we publish").into());
        }
    }
    let asks = tool("aapt2")?
        .args(["dump", "permissions"])
        .arg(&app)
        .output()?;
    needs(&String::from_utf8_lossy(&asks.stdout), &PERMISSIONS)
        .map_err(|why| format!("An app {why}"))?;
    aligned(&app)?;
    if !has_oldest {
        println!(
            "Did not build an app with the oldest SDK that we allow: sdkmanager 'platforms;android-35'"
        );
    }
    Ok(())
}

/// Refuse an app whose libraries do not begin with a page of 16 KB. Android maps them right
/// out of the file.
pub(super) fn aligned(app: &Path) -> Result {
    execute(tool("zipalign")?.args(["-c", "-P", "16", "4"]).arg(app))
}

fn unzip(archive: &Path, output: &Path) -> Result {
    fs::create_dir_all(output)?;
    execute(
        command("unzip")
            .arg("-q")
            .arg(archive)
            .arg("-d")
            .arg(output),
    )
}

/// Refuse an artifact with something in it that no app should get from us.
fn content(aar: &Path, artifact: &str, folder: &Path) -> Result {
    unzip(aar, folder)?;
    let manifest = fs::read_to_string(folder.join("AndroidManifest.xml"))?;
    needs(&manifest, permissions(artifact)).map_err(|why| format!("{artifact} {why}"))?;
    for (archive, is_fine) in [
        (aar, is_part as fn(&str, &str) -> bool),
        (&folder.join("classes.jar"), is_class),
    ] {
        let names = command("unzip").arg("-Z1").arg(archive).output()?;
        let names = String::from_utf8(names.stdout)?;
        let strange: Vec<_> = names
            .lines()
            .filter(|name| !name.ends_with('/') && !is_fine(name, artifact))
            .collect();
        if !strange.is_empty() {
            let what = strange.join("\n  ");
            return Err(format!("{artifact} has something else in it:\n  {what}").into());
        }
    }
    Ok(())
}

fn permissions(artifact: &str) -> &'static [&'static str] {
    match artifact {
        "xvp-android" => &PERMISSIONS,
        "xvp-android-session" => &SESSION_PERMISSIONS,
        "xvp-android-downloads" => &DOWNLOADS_PERMISSIONS,
        _ => &[],
    }
}

fn is_part(name: &str, artifact: &str) -> bool {
    let known = [
        "AndroidManifest.xml",
        "R.txt",
        "baseline-prof.txt",
        "classes.jar",
        "proguard.txt",
        "public.txt",
        "META-INF/com/android/build/gradle/aar-metadata.properties",
    ];
    let own = LIBRARIES
        .iter()
        .find(|library| library.artifact == artifact);
    known.contains(&name)
        // The names of resources are those of the whole app.
        || name.starts_with("res/values")
        || name.starts_with("res/") && name.contains("/xvp_")
        || own.is_some_and(|library| {
            TARGETS.iter().any(|(_, abi)| name == format!("jni/{abi}/{}", library.name))
        })
}

fn is_class(name: &str, artifact: &str) -> bool {
    name.starts_with("com/xvpfoundation/xvp/") && name.ends_with(".class")
        || name == format!("META-INF/{artifact}.kotlin_module")
        // Licences.
        || name.starts_with(&format!("META-INF/{artifact}/"))
}

/// Compare what somebody asks for, by a manifest or by what `aapt2` says about an app.
fn needs(text: &str, expected: &[&str]) -> std::result::Result<(), String> {
    let mut found: Vec<_> = text
        .split("uses-permission")
        .skip(1)
        .filter_map(|rest| rest.split(['"', '\'']).nth(1))
        // AndroidX makes one for each app, which nobody else can have.
        .filter(|name| !name.ends_with(".DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION"))
        .collect();
    let mut expected = expected.to_vec();
    found.sort_unstable();
    expected.sort_unstable();
    if found == expected {
        return Ok(());
    }
    Err(format!("asks for {found:?} and not for {expected:?}"))
}

/// Refuse an app in which R8 has removed or renamed something that Rust looks for by its name.
fn kept(seeds: &str) -> Result {
    let exports = fs::read_to_string("crates/xvp-android/src/exports.rs")?;
    let host = fs::read_to_string("crates/xvp-android/src/host.rs")?;
    let missing = missing(seeds, &exports, &host)?;
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "R8 takes away what Rust needs. Annotate it with @UsedByNative: {}",
        missing.join(", ")
    )
    .into())
}

fn missing(seeds: &str, exports: &str, host: &str) -> Result<Vec<String>> {
    let exports: Vec<_> = calls(exports, "Export::new(").collect();
    let called: Vec<_> = calls(host, "env.method(").collect();
    if exports.is_empty() || called.is_empty() {
        return Err("exports.rs or host.rs looks different now. Adapt this check".into());
    }
    let mut names: Vec<_> = exports
        .iter()
        .map(|[method, _]| ("com/xvpfoundation/xvp/Native", *method))
        .collect();
    for [variable, method] in called {
        let class = host
            .split_once(&format!("let {variable} = env.class(c\""))
            .and_then(|(_, rest)| rest.split('"').next())
            .ok_or("host.rs calls a method of an unknown class")?;
        names.push((class, method));
    }
    Ok(names
        .into_iter()
        // What the system has nobody takes away.
        .filter(|(class, _)| class.starts_with("com/xvpfoundation/"))
        .map(|(class, method)| (class.replace('/', "."), method))
        .filter(|(class, method)| {
            !seeds.lines().any(|line| {
                line.strip_prefix(&format!("{class}: "))
                    .is_some_and(|line| line.contains(&format!(" {method}(")))
            })
        })
        .map(|(class, method)| format!("{class}.{method}"))
        .collect())
}

/// The first two arguments of each call. Of a text only what is in its quotes.
fn calls<'a>(code: &'a str, name: &str) -> impl Iterator<Item = [&'a str; 2]> {
    code.split(name).skip(1).filter_map(|rest| {
        let mut arguments = rest.split(',').map(|text| {
            let text = text.trim();
            text.strip_prefix("c\"")
                .map_or(text, |text| text.trim_end_matches('"'))
        });
        Some([arguments.next()?, arguments.next()?])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPORTS: &str = r#"
        Export::new(
            c"create",
            c"(Lcom/xvpfoundation/xvp/Host;)J",
        ),
        Export::new(c"run", c"(JI)V", run as *const c_void),"#;
    const HOST: &str = r#"
        let sound = env.class(c"com/xvpfoundation/xvp/SoundDevice")?;
        let surface = env.class(c"android/view/Surface")?;
            release: env.method(surface, c"release", c"()V", 0)?,
            write: env.method(
                sound,
                c"write",
                c"(Ljava/nio/ByteBuffer;II)I",
            )?,"#;

    #[test]
    fn an_app_keeps_what_rust_looks_for() {
        let seeds = "\
com.xvpfoundation.xvp.Native
com.xvpfoundation.xvp.Native: long create(com.xvpfoundation.xvp.Host)
com.xvpfoundation.xvp.Native: void run(long,int)
com.xvpfoundation.xvp.SoundDevice: int write(java.nio.ByteBuffer,int,int)
";
        assert_eq!(missing(seeds, EXPORTS, HOST).unwrap(), [""; 0]);
        // Another class with a method of this name does not help.
        let seeds = seeds.replace("SoundDevice", "Other").replace("run", "runs");
        assert_eq!(
            missing(&seeds, EXPORTS, HOST).unwrap(),
            [
                "com.xvpfoundation.xvp.Native.run",
                "com.xvpfoundation.xvp.SoundDevice.write"
            ]
        );
    }

    #[test]
    fn an_artifact_has_only_what_belongs_to_it() {
        let engine = |name| is_part(name, "xvp-android");
        assert!(engine("jni/x86_64/libxvp_android.so"));
        assert!(!engine("jni/x86_64/libxvp_ffmpeg.so"));
        assert!(!engine("jni/armeabi-v7a/libxvp_android.so"));
        assert!(!is_part("jni/x86_64/libxvp_android.so", "xvp-android-ui"));
        assert!(engine("res/values-ar/values-ar.xml") && engine("res/drawable/xvp_play.xml"));
        assert!(!engine("res/drawable/play.xml") && !engine("assets/Clip.mp4"));
        let class = |name| is_class(name, "xvp-android-ffmpeg");
        assert!(class("META-INF/xvp-android-ffmpeg/README.txt"));
        assert!(class("com/xvpfoundation/xvp/Native.class"));
        assert!(!class("org/other/Thing.class") && !class("META-INF/LICENSE"));
    }

    #[test]
    fn a_new_permission_is_found_in_a_manifest_and_in_an_app() {
        let manifest = r#"<uses-permission android:name="android.permission.INTERNET" />"#;
        assert_eq!(needs(manifest, &["android.permission.INTERNET"]), Ok(()));
        assert!(needs(manifest, &[]).is_err());
        let app = "\
package: com.example.consumer
uses-permission: name='android.permission.ACCESS_NETWORK_STATE'
uses-permission: name='android.permission.INTERNET'
permission: com.example.consumer.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION
uses-permission: name='com.example.consumer.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION'
";
        assert_eq!(needs(app, &PERMISSIONS), Ok(()));
        let more =
            app.to_owned() + "uses-permission: name='com.google.android.gms.permission.AD_ID'\n";
        assert!(needs(&more, &PERMISSIONS).unwrap_err().contains("AD_ID"));
        assert!(needs("", &PERMISSIONS).is_err());
    }

    #[test]
    fn only_the_media_session_asks_for_a_service() {
        assert!(
            permissions("xvp-android-session").contains(&"android.permission.FOREGROUND_SERVICE")
        );
        assert!(!permissions("xvp-android").contains(&"android.permission.FOREGROUND_SERVICE"));
        assert!(permissions("xvp-android-ui").is_empty());
    }

    #[test]
    fn only_the_downloads_ask_for_a_job() {
        let job = "android.permission.RUN_USER_INITIATED_JOBS";
        assert!(permissions("xvp-android-downloads").contains(&job));
        assert!(!permissions("xvp-android").contains(&job));
        assert!(permissions("xvp-android-ui").is_empty());
    }

    #[test]
    fn a_check_that_no_longer_understands_the_code_says_so() {
        assert!(missing("", EXPORTS, "").is_err());
        assert!(missing("", "", HOST).is_err());
        assert!(missing("", EXPORTS, &HOST.replace("let sound", "let other")).is_err());
    }
}

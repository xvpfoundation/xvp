# Releasing

Everything people download is on the [releases page](https://github.com/xvpfoundation/xvp/releases). The [release workflow](../.github/workflows/release.yml) makes the files from `main` and puts them into a draft. Nobody else sees them until you publish it. Then the [publishing workflow](../.github/workflows/publish.yml) brings them to npm, Maven Central and Homebrew.

Nobody can change or replace a published release, and the same goes for a version on npm and Maven Central. A mistake in one needs a new version, so find it in the draft.

## Steps

1. Run `npm run check -- core web apple android lab site` on a Mac, and `cargo xtask ios-check` and `cargo xtask tvos-check` for the other two Apple players. GitHub cannot test playback on real devices.
2. Go through the [codec checklist](../codecs/DISTRIBUTION.md).
3. Set the version in `Cargo.toml`, `package.json`, `packages/xvp-web/package.json`, the Android and Apple projects, `apps/site/data/releases.mjs` and the [skill for coding agents](../skills/xvp/SKILL.md). Then run `npm run reference`, which starts the [API reference](../apps/site/README.md#api-reference) of that version. Merge that into `main`, which takes changes only from pull requests.
4. Start the workflow with `gh workflow run release.yml`, or with **Run workflow** on GitHub.
5. See that the workflow has no warnings. Each one names something that the release would lack.
6. Try the files of the draft in an empty project, edit the notes, and publish it. That makes the tag and starts the publishing workflow.
7. See that all three jobs of that workflow passed. If one failed, repair the cause on `main` and repeat it with `gh workflow run publish.yml -f tag=v<version> -f only=npm`, or `maven` or `homebrew`. The release stays as it is.
8. Open a pull request from the branch `release-<version>` and merge it, so that `main` has the new checksum too.
9. Check the links on the [download page](https://xvpfoundation.com/downloads/). Maven Central can take a while to show a new version.

Raise the version before the next change to an SDK, because the reference of a released version has to stay as it is. To repeat a draft, delete it and start the workflow again.

## What the workflow does

| Job       | Machine | Makes                                                                                                                |
| --------- | ------- | -------------------------------------------------------------------------------------------------------------------- |
| `version` | Linux   | Nothing. It stops if the version has a release already                                                               |
| `web`     | Linux   | `xvp-web-0.1.0.tgz`                                                                                                  |
| `android` | Linux   | `XVP-Android.zip` with the SDK as a Maven folder, its sources and symbols, and `XVP-Android.apk`                     |
| `maven`   | Linux   | Nothing. Maven Central checks the signed Android SDK, and the workflow takes it back                                 |
| `apple`   | Mac     | `XVP-Apple.zip`, its sources, the engine alone as `XVPBridge.xcframework.zip`, and the Mac player as `XVP-macOS.dmg` |
| `draft`   | Linux   | The commit with the new [`Package.swift`](../Package.swift), and the draft release with all of the files             |

Xcode reads `Package.swift` at the tag and refuses an engine with another checksum. So the workflow commits the checksum of the engine that it has just built to the branch `release-<version>`, and the draft points to that commit.

The files of a public repository also get an attestation. `gh attestation verify XVP-Apple.zip --repo xvpfoundation/xvp` shows that this workflow made a file.

The publishing workflow builds nothing. It takes the files of the release, and stops if the attestation does not say that the release workflow made them on `main`.

| Job        | Brings                                | To                                                                                    |
| ---------- | ------------------------------------- | ------------------------------------------------------------------------------------- |
| `npm`      | `xvp-web-<version>.tgz`               | [xvp-web](https://www.npmjs.com/package/xvp-web)                                      |
| `maven`    | The Maven folder in `XVP-Android.zip` | [com.xvpfoundation.xvp](https://central.sonatype.com/namespace/com.xvpfoundation.xvp) |
| `homebrew` | The checksum of `XVP-macOS.dmg`       | `Casks/xvp.rb` in the repository `xvpfoundation/homebrew-tap`                         |

An iPhone and an Apple TV take apps only from the App Store or from Xcode, so their players come as source.

## Secrets

Keep them in an environment called `release` that allows only the branch `main`, under **Settings > Environments**. Without them the workflow still makes the SDKs, and leaves the player out that it cannot sign.

| Secret                                         | What it is                                                                                                                      |
| ---------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| `ANDROID_KEYSTORE`                             | The key of the Android player, in Base64. Android takes updates only with the same key, so keep a copy somewhere safe           |
| `ANDROID_KEYSTORE_PASSWORD`                    | Opens that file                                                                                                                 |
| `MAC_CERTIFICATE`                              | The Developer ID Application certificate with its key, exported from Keychain Access as `.p12`, in Base64                       |
| `MAC_CERTIFICATE_PASSWORD`                     | The password that you chose for the export                                                                                      |
| `SIGNING_KEY`                                  | The key of `hello@xvpfoundation.com` that signs the Android SDK for Maven Central, exported with `gpg --armor`                  |
| `SIGNING_KEY_PASSWORD`                         | Opens that key                                                                                                                  |
| `NOTARY_KEY`, `NOTARY_KEY_ID`, `NOTARY_ISSUER` | A team key from App Store Connect, under **Users and Access > Integrations**: the text of the `.p8` file, its ID and the issuer |

Make the Android key once:

```sh
keytool -genkeypair -keystore xvp-android.jks -alias xvp -keyalg RSA -keysize 4096 -validity 10000
```

Then store the secrets. The last form asks for the value, so it stays out of your shell history.

```sh
base64 -i xvp-android.jks | gh secret set ANDROID_KEYSTORE --env release
base64 -i developer-id.p12 | gh secret set MAC_CERTIFICATE --env release
gpg --armor --export-secret-keys hello@xvpfoundation.com | gh secret set SIGNING_KEY --env release
gh secret set NOTARY_KEY --env release < AuthKey.p8
gh secret set ANDROID_KEYSTORE_PASSWORD --env release
```

Publishing has an environment of its own, called `publish`. It allows the branch `main` and the tags `v*`, because a published release starts the workflow at its tag.

| Secret                                 | What it is                                                                                               |
| -------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| `CENTRAL_USERNAME`, `CENTRAL_PASSWORD` | The two halves of a [user token](https://central.sonatype.com/usertoken) of Maven Central. It can expire |
| `HOMEBREW_KEY`                         | The private half of a deploy key that can write to `xvpfoundation/homebrew-tap`, and to nothing else     |

npm needs no secret, because it knows the workflow. Whoever can publish `xvp-web` sets that up once, and has to use it within two days:

```sh
npm trust github xvp-web --file publish.yml --repo xvpfoundation/xvp --env publish --allow-publish
```

## Without GitHub

The same commands work on a Mac with the tools of [every platform](development.md). Use an empty folder for each version.

```sh
export out="$PWD/artifacts/release"
XVP_PACK_DIR="$out" npm run pack:web
XVP_ANDROID_ARTIFACTS="$out" cargo xtask android-pack
XVP_APPLE_ARTIFACTS="$out" cargo xtask apple-pack
XVP_APPLE_ARTIFACTS="$out" cargo xtask macos-pack
```

`android-pack` signs the player with the [key that you name](../packages/xvp-android/docs/building.md#make-the-artifacts). `macos-pack` takes the certificate from your keychain by its name in `XVP_MAC_IDENTITY`, and the notary from `XVP_NOTARY_PROFILE`, a profile that `xcrun notarytool store-credentials` has saved.

Commit the changed `Package.swift` and push it, and do not pack again after that. Then make the draft:

```sh
gh release create v0.1.0 "$out"/* --draft --target "$(git rev-parse HEAD)" --title "XVP 0.1.0" --generate-notes
```

The package manager of Swift reads only repositories with SHA-1 ids, which is what `git init --object-format=sha1` makes.

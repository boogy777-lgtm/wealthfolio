# Android testing

Run commands from the repository root. The generated Android project is already
tracked. Use the clean Linux checkout procedure below to regenerate ignored
local files when needed.

## macOS setup

Install Android Studio with SDK platforms 34 and 36, platform tools, an emulator
system image, and NDK `28.2.13676358` (the version pinned by the Android
project).

```sh
export JAVA_HOME="/Applications/Android Studio.app/Contents/jbr/Contents/Home"
export ANDROID_HOME="$HOME/Library/Android/sdk"
export NDK_HOME="$ANDROID_HOME/ndk/28.2.13676358"
export PATH="$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH"
rustup target add aarch64-linux-android
pnpm install --frozen-lockfile
```

### Why the launcher configures ranlib

[Tauri's Android prerequisites](https://v2.tauri.app/start/prerequisites/#android)
cover the SDK, NDK, Java, Rust targets, and their environment variables; they do
not prescribe a custom ranlib launcher. Wealthfolio has an additional native
build requirement: [the workspace Cargo manifest](../Cargo.toml) enables
`bundled-sqlcipher-vendored-openssl` on `libsqlite3-sys` for database
encryption. This builds OpenSSL from source and requires Perl and the NDK
toolchain.

Without an explicit ranlib setting, our OpenSSL build can select
`aarch64-linux-android-ranlib`, which modern NDKs no longer provide, and fail
during `make install_dev` with `command not found`.
[Android's guidance for other build systems](https://developer.android.com/ndk/guides/other_build_systems)
configures `RANLIB` to use the NDK's `llvm-ranlib` for native dependency builds.

Our existing [pnpm Tauri launcher](../scripts/tauri.mjs) supplies that setting
through `TARGET_RANLIB` for Android commands, selecting the tool from `NDK_HOME`
on macOS, Linux, and Windows. This project-specific workaround makes
`pnpm tauri android dev` and `build` work without requiring each developer or CI
environment to export a separate ranlib variable. It applies only to Android
commands and preserves existing `RANLIB`, `TARGET_RANLIB`, and target-specific
`RANLIB_*` overrides.

The tracked Gradle build task also configures LLVM ranlib for Android Studio
builds. Direct Cargo or Tauri CLI invocations that bypass the pnpm launcher
still need an explicit ranlib setting, for example on macOS:

```sh
export RANLIB_aarch64_linux_android="$NDK_HOME/toolchains/llvm/prebuilt/darwin-x86_64/bin/llvm-ranlib"
```

## Run with live reload

Start an emulator from Android Studio's Device Manager, or connect a device with
USB debugging enabled and accept its debugging prompt.

```sh
adb devices -l
pnpm tauri android dev
```

To start an emulator from the terminal, list your configured virtual devices and
use one of the returned names:

```sh
emulator -list-avds
emulator -avd "YOUR_AVD_NAME"
```

Prefer a 16 KB system image to exercise native-library alignment;
`adb shell getconf PAGE_SIZE` should print `16384` on that image.

## Build an installable test APK

```sh
pnpm tauri android build --debug --apk --target aarch64
adb install apps/tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
adb shell am start -n com.teymz.wealthfolio/.MainActivity
```

This APK bundles the frontend and does not need a running Vite server. It uses
the checkout's configured service endpoints. Use test accounts and sample data.
The ARM64 target works with Apple Silicon ARM64 emulators and ARM64 devices; use
`x86_64` and its corresponding Rust target for an x86_64 emulator.

## Smoke tests

- Cold launch: no native crash or 16 KB compatibility warning; onboarding
  renders.
- Onboarding: create a test portfolio, select a currency, and reach the
  dashboard.
- Navigation: open accounts, holdings, activities, and settings; check Android
  Back, keyboard dismissal, and content around system bars.
- Persistence: restart the app and confirm test data and settings remain.
- Database encryption: enable it in General Settings, force-stop and reopen the
  app, and verify the same test data is readable. Export a portable backup,
  disable encryption, restart, and restore the export. Re-enable encryption to
  verify the retained key still works.
- Recovery: use an explicit portable export when moving to another device.
  Android automatic backup excludes the database and internal backups because
  their Keystore-protected key cannot accompany them. This also applies while
  database encryption is disabled.
- Files: import a sample CSV through the Android picker; export CSV and a
  database backup to Downloads. Restore that test backup and verify the data
  after restart. Also cancel each picker and check that the app remains usable.
- Connect: complete native browser sign-in and return to the app; repeat with
  cancellation. Verify session restoration after restarting the app.
- Device sync: pair with a test desktop instance, including the QR scanner's
  camera permission flow, then verify a sample update in both directions.

## Checks

```sh
pnpm test --run
pnpm type-check
cargo check -p wealthfolio-app -p wealthfolio-server
git diff --check
```

Inspect native crash reports with `adb logcat -b crash -d`. Avoid sharing raw
app logs or database files that contain account details or financial data.

## Reproduce the ARM64 baseline on Linux

Use a fresh checkout, the pinned Node, pnpm and Rust versions, JDK 17, Perl,
Android SDK platforms 34 and 36, Build Tools 35.0.0 and 36.0.0, and the NDK
above. The app compiles against API 36, while tauri-plugin-web-auth 1.0.0 needs
API 34. Set `ANDROID_HOME`, `JAVA_HOME` and `NDK_HOME`. Install `unzip` and add
platform tools to PATH. Only initialize local Gradle files in a clean checkout.
The restore below would discard edits to the generated Android project.

```sh
rustup target add aarch64-linux-android
pnpm install --frozen-lockfile
pnpm build:types
pnpm tauri android init --ci --skip-targets-install
git restore -- apps/tauri/gen/android
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
pnpm tauri android build --ci --debug --apk --target aarch64 -- --locked
apk=apps/tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
"$ANDROID_HOME/build-tools/36.0.0/apksigner" verify --verbose "$apk"
node scripts/verify-android-debug.mjs "$apk"
```

The verifier needs the matching `dist` and Cargo output directories. It checks
ELF architecture, embedded HTML and direct resources, then prints the APK hash.
Debug signing keys can differ across hosts. Use a dedicated test device without
an existing Wealthfolio installation. Never uninstall a personal copy for this
test.

With Vite stopped, install with `adb install "$apk"`, disconnect networking,
enable airplane mode and remove any test port forwarding. Create a synthetic
portfolio, select a currency, force-stop and reopen. Check both values and
navigation. From a private directory outside the checkout, run
`bash /path/to/scripts/wf01-measure.sh /path/to/build.apk device` (use
`emulator` for a virtual device). Select a single test device via
`ANDROID_SERIAL`. The script requests confirmation before five force-stops.

Each run starts on Dashboard. Tap Insights and press Enter when it opens. The
time includes operator response and adb latency. The script samples main-process
PSS at one-second intervals for one minute. A missing sample, a request delayed
by 250 ms or more, or a process restart invalidates the run. Only use results
with a complete summary. Record the WebView version separately. Compare the same
profile, device, build mode and measurement method across runs.

# kbrd

A featureless Android keyboard: German and Spanish layouts, nothing else.
No suggestions, no learning, no network. Written in Rust on
[dfui](https://github.com/LuisAyuso/dfui); a small Java `InputMethodService`
hands it a surface and the touches.

<p align="center"><img src="app/src/main/res/drawable-xxxhdpi/ic_launcher_fg.png" width="160" alt="KbRd"></p>

## Use

- Hold a key for its variants (ä á à …), slide to pick one, release to type it.
- Hold space to switch between Deutsch and Español.
- In Spanish, `´` then a vowel types it accented.

## Build

Needs the Android SDK (platform 35, NDK 29), JDK 17 and Rust with the
Android targets:

```sh
rustup target add aarch64-linux-android x86_64-linux-android
echo "sdk.dir=$ANDROID_HOME" > local.properties
./gradlew :app:assembleDebug                 # both ABIs
./gradlew :app:assembleDebug -Pabis=x86_64   # emulator only
adb install -r app/build/outputs/apk/debug/app-debug.apk
adb shell ime enable dev.kbrd/.KbrdService && adb shell ime set dev.kbrd/.KbrdService
```

Or enable it in Settings → System → Keyboard. `cargo test` in `rust/` runs
the key logic tests on the desktop.

## Layout

- `rust/src/keyboard.rs`: layouts and keys, a dfui app.
- `rust/src/android.rs`: draws it with `dfui::Embedded` into the keyboard's
  surface, and draws only frames that changed.
- `app/`: the `InputMethodService`, manifest and Gradle build, which runs cargo.
- `icon.py`: renders the icon.

## License

MIT

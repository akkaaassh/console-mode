# AirPlay Receiver for Android TV

Turns an Android TV / Google TV into an AirPlay receiver so you can mirror your iPhone or iPad screen to it, with sound. Pick the TV in Control Center → **Screen Mirroring**.

## How it works

| Part | What it does |
|---|---|
| `app/src/main/cpp/third_party/uxplay` | The AirPlay protocol core from [UxPlay](https://github.com/FDH2/UxPlay): pairing, FairPlay handshake, decryption of the mirrored video and audio |
| `dnssd_android.c` + `BonjourPublisher.kt` | Advertises `_airplay._tcp` and `_raop._tcp` with Android's NsdManager, so the iPhone can find the TV |
| `airplay_jni.cpp` / `AirPlayBridge.kt` | Bridge between the native core and the app |
| `VideoDecoder.kt` | Decodes the H.264 mirror stream on the TV's hardware decoder straight onto the screen |
| `AudioPlayer.kt` | AAC-ELD audio (mirroring) through MediaCodec, ALAC audio (music) through Apple's open-source ALAC decoder |
| `MainActivity.kt` | Idle screen with the TV name, D-pad "Rename" button, letterboxed full-screen video |

## Build the APK

**Option A, GitHub (no Android Studio needed)**
1. Create a new repository on GitHub and push this folder to it.
2. Open the **Actions** tab. The *Build APK* workflow runs on every push (or press *Run workflow*).
3. When it finishes, download the `AirPlayTV-apk` artifact and unzip it to get `app-release.apk`.

**Option B, Android Studio**
1. Open this folder in Android Studio (Ladybug or newer).
2. Let it install the NDK 27.2.12479018 and CMake 3.22.1 when prompted (SDK Manager → SDK Tools).
3. Build → Build APK(s). The APK is in `app/build/outputs/apk/`.

The release APK is signed with the debug key so it installs directly. Use your own keystore if you ever publish it.

## Install on the TV

- **ADB over the network:** on the TV enable *Developer options → USB/Network debugging*, then
  `adb connect <tv-ip>:5555` and `adb install app-release.apk`
- **Without a computer:** install the *Downloader* app on the TV, upload the APK somewhere (e.g. Google Drive link) and open it there, or use *Send Files to TV*.

## Use it

1. Open **AirPlay Receiver** on the TV. It shows "Ready for AirPlay" and the TV's name.
2. iPhone and TV must be on the same network (same Wi-Fi, or the TV on Ethernet on the same router).
3. On the iPhone: Control Center → Screen Mirroring → pick the TV.
4. Press **Back** on the remote to stop mirroring. **Rename this TV** changes the name shown on the iPhone.

The receiver runs while the app is open. Pressing Home stops it.

## Troubleshooting

- **TV doesn't appear on the iPhone:** check both devices are on the same network and not on a guest network with "client isolation". Some mesh routers block Bonjour (mDNS) between Wi-Fi and Ethernet; try the TV on Wi-Fi.
- **Black screen with sound:** the TV's hardware decoder rejected the stream. Check `adb logcat -s AirPlayTV` for the decoder error.
- **Logs:** `adb logcat -s AirPlayTV`

## Licences

This app links UxPlay (GPL-3.0), so the app as a whole is GPL-3.0: fine for personal use; if you distribute it you must share the source. libplist is LGPL-2.1, Apple's ALAC decoder is Apache-2.0, llhttp is MIT. Each library's licence is in its folder under `app/src/main/cpp/third_party/`.

Vendored versions: UxPlay `3af5c23`, libplist `978fe42`, ALAC `c38887c`.

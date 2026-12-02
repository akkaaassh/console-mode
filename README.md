# CouchMode

A console-style launcher for Windows that you drive with a controller.

## Install

1. Open **Releases → Latest build** in this repo.
2. Download the `.exe` and run it. It installs for your user only, so no admin prompt.
3. CouchMode opens full screen. Turn on **Settings → Startup → Open CouchMode when Windows starts** to have it open after you sign in.

Windows SmartScreen may warn that the app is unrecognised, because the installer isn't code-signed yet. Choose **More info → Run anyway**.

## Controls

| Where | Controller |
| --- | --- |
| Anywhere | **Guide**, or **View + Menu** together: quick menu. **Hold View** (about half a second): app switcher with live previews; move with the stick, D-pad or LB/RB, let go of View or press **A** to switch, **X** closes that app, **B** cancels |
| Console | D-pad or left stick to move, **A** select, **B** back, **LB/RB** Games or Apps, **X** options, **Y** Library, **Menu** Settings, **View** Desktop. Right stick moves the pointer; **A** clicks what it points at |
| Desktop and apps | Sticks move the pointer, **A** click (hold to drag), **B** right-click, D-pad scrolls, **LB/RB** back/forward, **Y** keyboard, **View** back to the console. Clicking a text field opens the keyboard by itself |
| Keyboard | D-pad or left stick to pick a key, **A** type it, **B** backspace (hold to keep deleting), **LT** symbols, **X** shift, **Y** space, **LB/RB** move the text cursor, **Menu** enter, **View** close |
| Full-screen games | The pointer stays off; only Guide (or View + Menu) is used |
| Quick menu | Resume, Switch game, Desktop, Record clip (Game Bar), Discord, Quit game. Music: previous, play/pause, next, volume; **LB/RB** volume; **Y** music panel (Up next, Library, Search; **LB/RB** switch tabs, **A** plays, **B** goes back) |

Works with Xbox-style controllers (XInput), including most third-party pads in XInput mode.

## What it does (v0.8)

New in v0.8, the CouchMode release:
- **New name and look:** CouchMode, with the sofa C icon and the Night in colours (midnight, indigo, cream, and pink as the accent).
- **CouchMode Setup:** download `CouchMode-Setup.exe` from Releases for a full-screen-style installer you can drive with the controller: Install, Options (start with Windows, desktop shortcut, PIN pad, install location), progress with tips, then Launch.
- **Moving from Console Mode** happens on its own: the update installs CouchMode, keeps your settings and start-with-Windows, and removes the old app.
- **Settings redesigned:** Home & Library, Connections, TV & Power, Controller (with a button diagram), Sound, Apps & Desktop, Spotify Connect, System and Updates. Bigger text for the TV, one row style, pink switches, side panels, and "check for updates automatically".
- **Home:** the bottom-right status button opens a power mode menu (Power saver, Balanced, Performance); top buttons are Library, Desktop, Connections, Settings and Power.
- Settings are also saved to a backup file outside the app, so they come back after a reinstall.

### v0.7

New in v0.7:
- The quick menu stays with the app or game it was opened over: closing it hands the controller straight back to the app, and if the launcher ever comes up by mistake, Guide brings the quick menu back over that app.
- Optional (off by default, experimental): auto-hide the taskbar so apps fill the whole screen, in **Settings › Home & appearance**. Your own taskbar setting comes back on the desktop and when you quit. The tray icon also has **Show taskbar**.
- Apps open full screen: browsers with F11, Store apps with their own full-screen mode, other apps borderless.
- Particles, animations and live stats pause while you're in a game or app.
- Controller and power status at the bottom right of Home: battery level for wireless controllers that report it (otherwise Connected or Wired), and the PC battery on laptops or a plug on desktops. Laptop battery details are in **Settings › TV & power**.
- **Settings › Startup › Back up / Restore settings** saves everything except your Spotify sign-in to one file.
- Easier Spotify setup with a QR code for the dashboard, and the SteamGridDB key moved to an optional Advanced spot.


- Finds games from **Steam**, **Epic Games** and **GOG** (with Steam artwork), plus any game you add yourself.
- Finds entertainment **apps** from the Start menu (Netflix, Prime Video, Spotify, YouTube, JioHotstar, VLC, Plex…).
- Favourite or hide games and apps, open install folders, sort by recently played, name or recently installed.
- Music from any app through Windows: title, artist, cover art, progress, play/pause, next/previous, system volume. Connect Spotify in **Settings › Music** to see the up-next queue.
- Settings: pointer speed, brightness (laptops and DDC/CI monitors), power mode, resolution, refresh rate, live CPU/GPU/memory, start with Windows, exit.
- Moving particle background (can be turned off in Settings).
- **Official artwork**: games get their cover, background and logo from the Steam store, even when bought on Epic, GOG or elsewhere (Epic games can also use Epic's own images). A SteamGridDB key is optional.
- **Crop & adjust** any cover, background or logo (from Steam, SteamGridDB, a link or your PC): move and zoom with the controller, with live previews of Home and the Library.
- **Change artwork** from a game's or app's ··· menu: Steam or SteamGridDB images, a different match, another name, an image link, or an image from your PC.
- **Web apps**: Chrome and Edge installed web apps show up in Apps, and **+ Add web app** turns any website into a full-screen app tile.
- **Updates**: Settings › Updates checks GitHub for a newer build and installs it.
- **Close to tray**: from Power or Settings › Startup. The controller mouse keeps working; open CouchMode again from the icon by the clock.

### Controller in apps and on the desktop

| Button | Does |
|---|---|
| Right stick | Pointer (hold **LT**, or click **R3**, for slow, precise pointing) |
| A / B | Click / right-click |
| X | Play / pause |
| Menu (☰) | Full screen on/off (the video player's own full screen on YouTube, Netflix, Prime, Stremio) |
| D-pad ← → | Skip back / forward in videos |
| D-pad ↑ ↓ | PC volume up / down · **L3** mute |
| Left stick | Scroll |
| LB / RB | Back / forward |
| Y | On-screen keyboard · **View** back to CouchMode |

### Sounds

CouchMode has its own menu sounds. In **Settings › Sounds** you can pick a folder of your own numbered sound files instead; they're only read from your PC.

### Connecting Spotify (optional, for the music panel)

Play, pause, skip and volume work with any music app without this. Connecting adds Up next and Play / Shuffle, and needs Spotify Premium (Spotify only allows a few people per Client ID, so each person uses their own).

1. Scan the QR code in **Settings › Music** (or open developer.spotify.com/dashboard) and create an app.
2. Add the Redirect URI `http://127.0.0.1:43821/callback` and tick **Web API**.
3. Copy the app's Client ID into **Settings › Music**, then press **Connect Spotify** and sign in.

If you connected before v0.4, press **Reconnect Spotify** once so CouchMode can read your library and start playback. Starting playback needs Spotify Premium.

## Not yet

- Controller PIN pad on the Windows sign-in screen (a separate sign-in plug-in, planned).
- PlayStation controllers and pads in Bluetooth mode, Xbox app and EA games, TV on/off.

## Project layout

- `ui/` — the interface (HTML, CSS, JavaScript). It also runs in a normal browser with sample data.
- `native/` — Windows code: controller input, mouse, game and app scanning, launching, media keys, power, display and stats.
- `src-tauri/` — the app shell that connects the two.
- `.github/workflows/build.yml` — builds the Windows installer on every push and publishes it as **Latest build**.

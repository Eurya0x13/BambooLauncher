<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="ui/docs/previews/readme-dark.webp">
    <img src="ui/docs/previews/readme-light.webp" width="100%" alt="BambooLauncher">
  </picture>
</h1>

<p align="center">
  <strong>An island for every instance.</strong><br>
  An open-source Minecraft: Java Edition launcher for Windows, Linux and Android
</p>

<p align="center">
  <a href="#download-and-install"><strong>Install</strong></a> ·
  <a href="#quick-start">Play</a> ·
  <a href="#support">Help</a> ·
  <a href="README.md">简体中文</a>
</p>

Pick a spruce island for vanilla survival and a cherry blossom island for your friends’ modded server. Each island represents an **instance** with its own game version, loader and launch settings.

## Download and install

**Windows and Linux · x86_64**<br>
[Run the desktop launcher from source](#build-from-source). Check [GitHub Releases][releases] for packaged builds as they ship.

<details>
<summary>Desktop package names and installation</summary>

- **Windows:** Extract the archive ending in `windows-x86_64.zip` and open `BambooLauncher.exe`.
- **Linux:** Extract the archive ending in `linux-x86_64.tar.gz` and run `./bamboo-launcher`.

Check for updates in **Settings → About**.

</details>

**Android 10+ · ARM64 · Validation build**<br>
Sign in to GitHub and open a successful [build on main][builds]. Under **Artifacts**, download `bamboo-android-arm64-validation`, unzip it and install the APK. [Worlds and touch controls on Android](#android)

> [!IMPORTANT]
> Each GitHub Actions run signs the validation APK with a new key. Release builds use a separate key. Android blocks in-place updates across signatures.
>
> **Uninstalling erases app-specific data.** Before switching builds, export your instances and back up worlds, touch layouts and settings outside the app directory. The `.mrpack` options **Include worlds** and **Include local content** are off by default.

## Quick start

1. **Add an account.** Open **Accounts → Add account** and choose Microsoft sign-in, an offline account or external sign-in.
2. **Create an instance.** On **Home**, select **New instance**. Pick a game version, then select **Choose loader**. Pick a loader or **Play vanilla**. Select **Review** to name your instance and choose a landscape, then **Create instance**.
3. **Start playing.** Once installation finishes, select the instance on **Home** and press **Play**. Next time, look for your island under **Recently played**.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="ui/docs/previews/readme/desktop-home-dark-en.webp">
  <img src="ui/docs/previews/readme/desktop-home-light-en.webp" width="100%" alt="Desktop home screen with Pine Hollow selected and five recently played islands below">
</picture>

<p align="center">
  <a href="ui/docs/previews/readme/desktop-home-light-en.webp">Light</a> ·
  <a href="ui/docs/previews/readme/desktop-home-dark-en.webp">Dark</a> ·
  <a href="ui/docs/previews/readme/desktop-detail-dark-en.webp">Instance details</a><br>
  <sub>Linux dev build · Sample instances and history</sub>
</p>

**Already have a game folder or modpack?** Open **Instances → Import** and choose **Import instance** or **Import modpack**. On narrow screens, use the arrow next to **New instance**.

**Want separate saves for two vanilla instances?** By default, vanilla instances created with **New instance** share a game folder. Before creating them, set **Settings → General → Instance isolation** to **All instances**. Existing instances keep their folders.

## Mods and modpacks

In **Discover → Mods**, choose a **target instance** with a compatible mod loader. The game version and loader filters match the instance by default. Search Modrinth for a mod, select **Install**, review the version and select **Confirm install**. Installing a modpack creates a new instance.

**Before an update, back up your world.** Close Minecraft, open **Worlds** in the instance details and select **Back up** next to the world. On narrow screens, look under **More actions**. In **World backups**, choose **Restore a copy** or **Export ZIP**.

**Problems after an update?** BambooLauncher records a restore point when you update a mod or modpack, or switch loaders. Open **Tools → Instance restore points**, review the changes and select **Roll back**. Rollback keeps your worlds and files you added after the update. It stops if any affected files have been modified.

## Android

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="ui/docs/previews/readme/pixel7-instances-dark-en.webp">
  <img src="ui/docs/previews/readme/pixel7-instances-light-en.webp" width="100%" alt="Four sample islands above the launch bar on the Instances screen in a Pixel 7 emulator">
</picture>

<p align="center">
  <a href="ui/docs/previews/readme/pixel7-instances-light-en.webp">Light</a> ·
  <a href="ui/docs/previews/readme/pixel7-instances-dark-en.webp">Dark</a> ·
  <a href="ui/docs/previews/readme/pixel7-home-light-en.webp">Home</a><br>
  <sub>Pixel 7 emulator · 2400 × 1080 · 420 dpi</sub>
</p>

### Take your worlds from your computer to your phone

Connect both devices to the same local network and close Minecraft on both. Choose an existing instance on each device with the same Minecraft version, loader and loader version. In the instance details, open **Tools → LAN transfer**.

1. **On your computer**, choose **Send** and enable **Include worlds**. This shares **all available worlds** in the game folder. To send only worlds, clear **Mods, resource packs and shaders**. Select **Create pairing code** and keep the sharing page open.
2. **On your phone**, choose **Receive**, enter the code and select **Review files**. Mods can run code. Make sure the code came from a trusted device and check the file list before selecting **Accept transfer**.

### Touch controls and game display

- **Sprint and turn.** Customize a [touch layout](android/docs/game-host.md#触控) starting with **Two-Finger**, **Four-Finger Claw** or **Swipe D-Pad**. Push the stick up to the sprint marker and release to lock sprint. Drag an action key to turn while holding it. Chat uses the system keyboard.
- **Watch startup and resource use.** The [startup screen](android/docs/startup-progress.md) shows progress by stage. In game, the performance overlay shows frame rate, CPU and memory usage.

<details>
<summary>Bundled Java, native mod libraries and device tests</summary>

The APK includes ARM64 runtimes from BambooJDK 8, 17, 21 and 25. The launcher scans mod JARs for Linux ARM64 JNI libraries. A custom temporary directory disables this scan. See [the game host and glibc compatibility](android/docs/game-host.md#glibc-模组兼容).

The Android screenshots show sample instances in the validation build on a Pixel 7 emulator. Separate [on-device tests of older versions](android/docs/lwjgl2-compat.md) confirmed that Minecraft 1.8.9 and 1.12.2 exited normally after saving.

</details>

## Play guides

<details>
<summary><strong>Join a server or invite friends to a local world</strong></summary>

If you have a server address, choose an instance in **Multiplayer** and select **Add server**. Enter the address, select **Save**, then **Join** next to the server.

To share a local world, use [Terracotta](https://github.com/burningtnt/Terracotta):

- **Host:** Choose an instance and select **Create room**. Enter the world and choose **Open to LAN**. Once connected, select **Copy invitation**.
- **Guest:** Choose a matching instance, paste the invitation into **Join a friend's room** and select **Join**. Once the room is ready, select **Launch and connect**. For older Terracotta clients, ask the host to select **Copy code only**.

Keep the launcher running while you play. Room creation tries the default Terracotta nodes and the EasyTier community node `et.sumnight.top`. Android forwards only the game port and requires no system VPN permission.

</details>

<details>
<summary><strong>Sign in and change skins or capes</strong></summary>

Microsoft and offline accounts share imported skins on this device. Each account saves its own look. After choosing a PNG, you can preview your skin from the front and back.

- **Microsoft sign-in** opens your browser. In **Skin and capes**, upload or reset your skin and equip or hide an official cape you own.
- **Offline accounts** can use Steve, Alex or a local skin. To import a cape, choose a 64×32 PNG (up to 1 MiB), try it on and select **Save look**. Offline skins and capes are visible only on your device.
- **External sign-in** requires a trusted provider’s HTTPS Yggdrasil API root URL and separate credentials. The first launch downloads and verifies [authlib-injector](https://github.com/yushijinhun/authlib-injector). **Never give your Microsoft password to a skin provider.**

</details>

<details>
<summary><strong>Change the language, theme or wallpaper</strong></summary>

In **Settings → General → Launcher language**, choose English (US), Simplified Chinese or the system language. Turn off **Match Minecraft language** to set the game language separately in Minecraft.

In **Settings → Appearance**, choose Dark, Light or System, change the accent color or set a wallpaper.

</details>

## Support

**Game won’t start?** Open the affected instance:

1. Run **Tools → Instance health** to check Java, game files and mod dependencies. On desktop, use **Settings → Java** to add a local installation or download a JRE.
2. If you suspect a mod conflict, open **Tools → Safe launch**. Leave only **Mods** checked, then select **Safe launch**. Minecraft starts once in a separate folder without mods or your original worlds.
3. In **Logs**, find the failed launch by time to inspect the launch checks, game output and exit reason.

**Running out of space?** Check disk usage by folder in **Settings → Storage**. On Linux, the default data directory is `~/.local/share/BambooLauncher`. Shared files live in `minecraft/` and instance settings and isolated game files live in `instances/`.

When [reporting an issue][issues], include the platform, launcher version, game version, loader and steps to reproduce. For Android, see [collecting diagnostics](android/docs/collect-debug.md). Remove personal information and credentials before sharing logs.

## Build from source

Desktop builds require stable Rust, Git and Python 3.11+. On Linux, install the system dependencies first.

<details>
<summary>Linux build dependencies</summary>

The x86_64 Linux configuration uses Clang and mold. On Ubuntu 24.04, install the packages from the [build workflow](.github/workflows/build-test.yml):

```sh
sudo apt install clang mold pkg-config libfontconfig1-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libvulkan-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev
```

On Void Linux, start with `clang`, `mold`, `libxkbcommon-devel` and `fontconfig-devel`.

</details>

Build and run the desktop launcher from the repository root. The `fast` profile inherits from `release` and keeps debug symbols. Build outputs go to `target/fast/`.

```sh
cargo build-platform desktop --profile fast --locked
cargo run --profile fast --locked -p bamboo-launcher
```

For Android, see the [validation APK guide](android/docs/README.md#构建验证-apk) for toolchain, validation directory and signing requirements.

<details>
<summary>Prepare dependencies, run tests and build a desktop release</summary>

Platform builds automatically [prepare patched dependencies](docs/README.md#上游依赖补丁). After a fresh checkout, a patch change or removal of `target/`, run `cargo build-platform prepare` from the repository root before using Cargo directly or starting rust-analyzer.

```sh
cargo test --profile fast --workspace --locked
cargo build-platform desktop --release --locked
```

The executable and debug symbols stay in `target/release/`. The [release workflow](.github/workflows/release.yml) checks the `vX.Y.Z` tag against the workspace version and attaches both desktop archives to a draft GitHub release.

Independently distributed forks can set `BAMBOO_MICROSOFT_CLIENT_ID` at build time to use their own approved Microsoft Entra application ID. The registration must support personal Microsoft accounts and public client flows and have Minecraft Java Game Service API approval.

</details>

## Developer documentation

Desktop and Android share a Rust core and a GPUI interface. The linked guides are primarily in Chinese.

- **Build and test** · [Repository guide](docs/README.md) · [Test matrix](.github/workflows/test.yml) · [Instances, downloads and Java](core/docs/README.md)
- **Interface** · [Design system](ui/docs/DESIGN_SYSTEM.md) · [Design tokens](ui/assets/design/tokens.toml) · [Landscapes](crates/ui-home/assets/README.md) · [Desktop screenshots](#quick-start) · [Phone screenshots](#android)
- **Android** · [Game host](android/docs/game-host.md) · [Frame pacing](android/docs/frame-pacing.md) · [Touch testing](android/docs/touch-validation.md)
- **Lua** · [Native modules](core/docs/lua-modules.md) · [Widgets](ui/docs/lua-widgets.md) · [Themes](ui/docs/lua-themes.md)

## License and fonts

BambooLauncher uses the [GNU GPL v3](LICENSE). Bundled fonts: [Google Sans](ui/assets/fonts/google-sans/OFL.txt), [Google Sans Code](ui/assets/fonts/google-sans-code/OFL.txt) and [Bamboo Title Serif (a subset of Noto Serif SC)](ui/assets/fonts/noto-serif-sc/OFL.txt).

[releases]: https://github.com/Eurya0x13/BambooLauncher/releases
[builds]: https://github.com/Eurya0x13/BambooLauncher/actions/workflows/build-test.yml?query=branch%3Amain
[issues]: https://github.com/Eurya0x13/BambooLauncher/issues

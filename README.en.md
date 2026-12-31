<h1 align="center">
  <img src="ui/docs/previews/bamboo-launcher.svg" width="560" alt="BambooLauncher">
</h1>

<p align="center"><a href="README.md">简体中文</a> · <strong>English</strong></p>

<p align="center">
  <strong>An island for every instance.</strong><br>
  An open-source Minecraft: Java Edition launcher for Windows, Linux and Android
</p>

<p align="center">
  <a href="https://github.com/Eurya0x13/BambooLauncher/releases"><strong>Desktop releases</strong></a> ·
  <a href="https://github.com/Eurya0x13/BambooLauncher/actions/workflows/build-test.yml?query=branch%3Amain"><strong>Android validation builds</strong></a>
</p>
<p align="center">
  <a href="#download-and-install">Install</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#android">Android</a> ·
  <a href="#support">Support</a> ·
  <a href="#build-from-source">Build from source</a>
</p>

[![Android emulator showing three islands for three sample vanilla 1.21 instances](ui/docs/previews/android-list.webp)](ui/docs/previews/android-list.webp)

<p align="center"><sub>Android emulator · Instances in island view · Sample data</sub></p>

Keep one island for your survival server and start another for a new modpack. Each **instance** has its own game version, loader, Java settings and mods. To pick up where you left off, choose an island under **Recently played** on Home and press **Play**.

<table>
  <tr>
    <td width="50%" valign="top"><strong>Build a mod list</strong><br>Filter Modrinth by version and loader, then install mods into the instance you choose.</td>
    <td width="50%" valign="top"><strong>Back up before an update</strong><br>Create a restore point for the whole instance or back up just one world.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><strong>Invite friends</strong><br>Save servers per instance or share a local world with a Terracotta invitation.</td>
    <td width="50%" valign="top"><strong>Track down a conflict</strong><br>Check instance health, then try Safe launch to temporarily disable mods.</td>
  </tr>
</table>

## Download and install

| Platform | Get the build | Install |
| --- | --- | --- |
| Windows · x86_64 | [Releases](https://github.com/Eurya0x13/BambooLauncher/releases) | Extract the archive ending in `windows-x86_64.zip` and run `BambooLauncher.exe`. |
| Linux · x86_64 | [Releases](https://github.com/Eurya0x13/BambooLauncher/releases) | Extract the archive ending in `linux-x86_64.tar.gz` and run `./bamboo-launcher`. |
| Android 10+ · ARM64 | [Main branch builds](https://github.com/Eurya0x13/BambooLauncher/actions/workflows/build-test.yml?query=branch%3Amain) | Open a successful run. Under **Artifacts**, download `bamboo-android-arm64-validation`, unzip it and install the APK. |

On desktop, go to **Settings → About → Check updates**. If no release is available for your platform, you can [build from source](#build-from-source).

> [!IMPORTANT]
> Android test and release builds use different signing keys. **Export your instances and separately back up any worlds, touch layouts and settings you want to keep before switching.** Android blocks updates across signatures, and uninstalling deletes app-specific data. A manifest-only export is not a full backup.

## Quick start

1. **Add an account.** Open **Accounts** in the lower left and select **Add account**. Choose Microsoft sign-in, an offline account or an external provider.
2. **Set up an instance.** Select **New instance** on the home screen, then choose a game version and loader. Select **Play vanilla** to play without a loader. You can also import an existing instance or modpack from **Instances**.
3. **Play.** Once installation finishes, select the instance and press **Play**. On desktop, use **Settings → Java runtimes** to add a local Java installation or download a JRE.

**Before updating a pack**, take a snapshot in **Tools → Instance restore points**. For a single world, use **Worlds → World backups**.

## Desktop preview

Check the game version and loader in the instance overview, then use those filters in **Discover**. Confirm the target instance before installing. Select a screenshot for the full-size view.

| Desktop · Instance overview | Desktop · Discover |
| :---: | :---: |
| [![Desktop overview with Minecraft version, loader, Java requirement and installed content](ui/docs/previews/launcher-overview-en.png)](ui/docs/previews/launcher-overview-en.png) | [![Desktop Modrinth search with game version and loader filters](ui/docs/previews/launcher-resources-en.png)](ui/docs/previews/launcher-resources-en.png) |

Manage mods, resource packs and worlds in the instance details. The [screenshot archive](ui/docs/previews/README.md) shows layouts at capture time; see the [current instance view](ui/docs/DESIGN_SYSTEM.md#独立实例详情) for navigation.

## Android

Android shares the desktop Rust core and GPUI interface and uses native touch input. Swipe a narrow toolbar sideways for more actions. In a multi-select list, Back clears the selection first.

| Android emulator · Home | Android emulator · Discover |
| :---: | :---: |
| [![Android emulator Home with New instance and Import buttons](ui/docs/previews/android-home.webp)](ui/docs/previews/android-home.webp) | [![Android emulator showing Modrinth results, filters and install buttons](ui/docs/previews/android-discover.webp)](ui/docs/previews/android-discover.webp) |

- **Move and look around together.** Start with a two-finger, four-finger claw or sliding D-pad layout. Reposition keys, choose SVG icons, push up to the sprint marker and release to lock sprint or drag an action key to turn. Chat uses the system keyboard. See [touch controls](android/docs/game-host.md#触控).
- **Follow startup.** The [progress screen](android/docs/startup-progress.md) shows stages from Java initialization to resource loading. Stages vary by game version and loader.
- **Watch resource use.** The [in-game HUD](android/docs/game-host.md) shows frame rate, CPU and memory usage. When Android requests memory, the launcher can release cached island scenes.

**Hardware testing.** All Android screenshots here come from an emulator. Separate [on-device tests](android/docs/lwjgl2-compat.md) confirmed that Minecraft 1.8.9 and 1.12.2 exited normally after saving.

<details>
<summary><strong>Android compatibility and bundled Java</strong></summary>

Android 10 or later, ARM64 only. The APK includes BambooJDK 8, 17, 21 and 25. A custom temporary directory disables scanning for bundled mod JNI libraries.

Android instances can load Linux ARM64 glibc JNI libraries bundled inside mod JARs. Testing covered entering a world with Fabric 1.21.4 and Simple Voice Chat, plus LZ4 JNI checks with Java 8, 17, 21 and 25. See the [Android game host notes](android/docs/game-host.md#glibc-模组兼容).

</details>

## Play guides

<details>
<summary><strong>Multiplayer and Terracotta invitations</strong></summary>

To join an existing server, select the target instance in **Multiplayer → Instance servers** and add its address. To share a local world, use [Terracotta](https://github.com/burningtnt/Terracotta).

- **Host** — Choose an instance, select **Create room** and open your world to LAN. Once connected, select **Copy invitation** and send it to your friend.
- **Guest** — Select a compatible instance, paste the invitation into **Join a friend's room** and select **Join room**. For older clients, ask the host to use **Copy room code**.

Keep BambooLauncher running while you play. Room creation tries the default Terracotta nodes and the EasyTier community node `et.sumnight.top`.

Terracotta rooms support x86_64 and ARM64 on Windows, macOS and Linux, plus ARM64 on Android. Android forwards only the game port and requires no system VPN permission.

</details>

<details>
<summary><strong>Accounts, skins and capes</strong></summary>

Offline and Microsoft accounts share imported skins on this device. Offline accounts share a local cape library. Each Microsoft account shows only its own official capes. Equipped items are saved separately for each account.

- **Microsoft sign-in** opens your browser for authorization. Use **Skin and capes** to upload or reset a skin and equip or hide a cape you own.
- **Offline accounts** can use Steve, Alex or a local PNG. In **Skin and capes**, import a 64×32 PNG (up to 1 MiB) into the cape library. Preview it and select **Save look**. Offline skins and capes are visible only on your device. The skin agent is bundled.
- **External sign-in** requires a trusted provider's HTTPS Yggdrasil API URL and separate credentials. The first launch downloads [authlib-injector](https://github.com/yushijinhun/authlib-injector). **Never enter your Microsoft password on a skin provider's site.**

Preview both sides of your skin before saving or uploading. Legacy 64×32 skins require classic arms. The launcher verifies the SHA-256 hash of the pinned authlib-injector download.

[Preview a skin](ui/docs/previews/skin-pending.png)

</details>

<details>
<summary><strong>Language and appearance</strong></summary>

The Mochi navigation rail and settings pages share the same controls across desktop and Android. Use the search field in Settings to find an option by name.

| Preference | Where to change it |
| --- | --- |
| Interface language | **Settings → General → Language**. Choose English (US), Simplified Chinese or Auto to follow your system. |
| Minecraft language | Under **General**, turn off **Match Minecraft language** to keep the game's language independent. |
| Appearance | **Settings → Appearance**. Switch between Dark, Light and System, choose an accent color or set a wallpaper. |

</details>

## Support

**Game won't start?** Run **Tools → Instance health**. Try **Safe launch** to temporarily disable mods, then open **Logs** and select the failed launch to inspect the checks, game output and exit reason.

**Running out of space?** Open **Settings → Storage** to see [disk usage](ui/docs/previews/settings-directories-after.png). On Linux, the default data directory is `~/.local/share/BambooLauncher`. Shared files live in `minecraft/` and instance data in `instances/`.

When reporting a problem in [GitHub Issues](https://github.com/Eurya0x13/BambooLauncher/issues), include your platform, launcher version, game version, loader and steps to reproduce. For Android, see [collecting diagnostics](android/docs/collect-debug.md). Remove personal information and credentials before sharing logs.

## Build from source

Install stable Rust, Git and Python 3.11 or newer. On Linux, install the system dependencies first.

<details>
<summary><strong>Linux dependencies</strong></summary>

The x86_64 Linux configuration uses Clang and mold. For Ubuntu 24.04, see the [build workflow](.github/workflows/build-test.yml).

```sh
sudo apt install clang mold pkg-config libfontconfig1-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libvulkan-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev
```

On Void Linux, start with `clang`, `mold`, `libxkbcommon-devel` and `fontconfig-devel`.

</details>

From the repository root, use the `fast` profile for development. It inherits the release profile and keeps debug symbols. Keep build artifacts in `target/`.

Platform builds [prepare the patched dependencies](docs/README.md#上游依赖补丁) automatically. Before using Cargo directly or starting rust-analyzer, run `cargo build-platform prepare` after a fresh checkout, a patch change or removal of `target/`.

```sh
cargo build-platform desktop --profile fast --locked
cargo run --profile fast -p bamboo-launcher
cargo test --profile fast --workspace --locked
```

For desktop releases, run `cargo build-platform desktop --release --locked`. The executable and debug symbols stay in `target/release/`.

For Android, see the [APK build guide](android/docs/README.md#构建验证-apk) for toolchain, validation directory and signing requirements.

<details>
<summary><strong>Forks and desktop releases</strong></summary>

The launcher ships with a [Microsoft Entra application ID](core/assets/microsoft-client-id.txt). Independently distributed forks can set `BAMBOO_MICROSOFT_CLIENT_ID` at build time to use their own approved ID. The registration must support personal Microsoft accounts and public client flows and have Minecraft Java Game Service API approval.

Update `workspace.package.version` in the root `Cargo.toml` and refresh `Cargo.lock`, then push the matching `vX.Y.Z` tag. The [release workflow](.github/workflows/release.yml) attaches Linux and Windows x86_64 packages to a draft GitHub release. Publish the draft to make the update available to desktop users.

</details>

## Developer documentation

The linked guides are primarily in Chinese.

| Area | References |
| --- | --- |
| Build and test | [Repository guide](docs/README.md) · [Test matrix](.github/workflows/test.yml) |
| Core | [Instances, downloads and Java](core/docs/README.md) |
| Interface | [Design system](ui/docs/DESIGN_SYSTEM.md) · [Screenshots](ui/docs/previews/README.md) · [Design tokens](ui/assets/design/tokens.toml) |
| Android | [Validation APK](android/docs/README.md) · [Game host](android/docs/game-host.md) · [Frame pacing](android/docs/frame-pacing.md) |
| Lua | [Native modules](core/docs/lua-modules.md) · [Widgets](ui/docs/lua-widgets.md) · [Themes](ui/docs/lua-themes.md) |

## License and fonts

BambooLauncher uses the [GNU GPL v3](LICENSE). The interface uses [Google Sans](ui/assets/fonts/google-sans/OFL.txt), and JVM arguments use [Google Sans Code](ui/assets/fonts/google-sans-code/OFL.txt). Both fonts ship under their respective licenses.

# JNI in BambooLauncher's game process

Use a disposable Minecraft 1.20.1 Fabric instance with its normal Android
`GameActivity` entry. Build the test mod with a Fabric Loader JAR and original
snappy-java 1.1.10.12. The build preserves the Snappy JAR byte for byte.

```sh
test/android/game-process/build.sh "$FABRIC_LOADER" "$SNAPPY_JAR" \
    "$OUT/bamboo-game-process-qa.jar"
```

Copy the mod to the instance's `game/mods/` and place the emitted
`bamboo-snappy-qa.jar` directly in `game/`. The mod loads the original JAR
through a dedicated Java class loader. During the initial call, it selects the
JAR's Linux AArch64 resource on Android HotSpot. Snappy performs its usual
extraction and `System.load`. The mod checks the extracted ELF SHA-256 and a
64 KiB compression round trip.

1. Start from BambooLauncher and record the launcher and `:game` PIDs. Verify
   `game/bamboo-snappy-qa.result` says `phase=startup` and reports the game PID.
2. Enter a disposable single-player world and confirm it is rendered.
3. Create an empty `game/bamboo-snappy-qa.request`. The in-game mod consumes it
   and records `phase=world` after another round trip on a Java worker thread.
4. Save and return to the game title screen, then quit to BambooLauncher.
   Check the server save log, the world data and the game process exit.
5. Start the same instance, reopen the save and repeat steps 1 through 4.
   The game PID should change and the launcher PID should persist.

Use `/proc/<game-pid>/maps` and the app process list to cross-check the mod
record. The mod requires ART, HotSpot and the GNU runtime in its own PID. The
world request file is a test trigger. The Snappy call executes inside the
game process.

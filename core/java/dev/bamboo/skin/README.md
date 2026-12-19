# Bamboo offline skins

Only offline launches with a custom skin load this agent. The launcher validates
the PNG and seeds the legacy and modern caches under `assets/skins`. The agent
selects the local texture by UUID. It does not start a server or modify authlib
on disk. Modern textures remain unsigned. Other users keep the normal lookup.

The distributed JAR includes relocated ASM and its license. Rebuild it from the
repository root with JDK 17 and Python 3 after changing the Java source. Commit
the resulting `core/assets/bamboo-skin.jar` together with the source. The optional
argument points at an existing pinned ASM cache.

```sh
python3 scripts/core/build-skin-agent.py
```

For a smoke test, set `GAME_CP` to one game version's library classpath and use
its runtime. Use `legacy` for Authlib 1.5.25 or 4.0.43 and `modern` for 10.0.77
or 13.0.85. The probe checks texture metadata and isolation from a second UUID.
It does not render the model.

```sh
mkdir -p target/skin-test
javac --release 8 -d target/skin-test test/java/skin/SkinProbe.java
java -Xverify:all -javaagent:core/assets/bamboo-skin.jar \
  -Dbamboo.skin.uuid=12345678-aaaa-bbbb-cccc-123456789abc \
  -Dbamboo.skin.url=file:///example/0123456789abcdef -Dbamboo.skin.model=slim \
  -cp "target/skin-test:$GAME_CP" SkinProbe modern
```

# Bamboo offline skins

Offline launches load this agent, including accounts without a custom skin. The launcher validates
each PNG and seeds the legacy and modern caches under `assets/skins`. The agent
selects the local texture by UUID. It does not start a server or modify authlib
on disk. Modern textures remain unsigned. Other users keep the normal lookup.

Without a custom skin, the launcher supplies the same Steve or Alex texture and arm model
as the account preview, even if the game has more default characters. The optional
`bamboo.cape.url` property adds a CAPE entry for legacy clients or a cape texture
for modern clients. Omit it to check the skin-only path.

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
  -Dbamboo.cape.url=file:///example/123456789abcdef0 \
  -cp "target/skin-test:$GAME_CP" SkinProbe modern
```

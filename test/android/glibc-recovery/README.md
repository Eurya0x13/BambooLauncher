# Guest continuation test in the launcher UI process

This instrumentation opens the installed Bamboo Launcher activity. In the same PID it starts BambooJDK 17, loads the original Snappy JAR and runs the glibc-worker JNI recovery matrix. It then calls back onto the launcher's UI thread and checks that its native UI library is still mapped. The test uses a new directory in the launcher's cache and removes it on return. The game activity and its regular JRE startup are outside this test.

Use the glibc-worker checkout and ARM64 fixture APK that passed the standalone recovery matrix. The installed launcher must be an idle validation build signed with the selected test keystore. Set `ANDROID_HOME` and `BAMBOO_VALIDATION_STOREPASS` for the build.

```sh
test_dir=test/android/glibc-recovery
"$test_dir/build.sh" "$WORKER" "$VERIFIED_FIXTURE_APK" "$VALIDATION_KEYSTORE" "$OUT"
python3 "$test_dir/run.py" --worker "$WORKER" --serial "$ANDROID_SERIAL" \
    --apk "$OUT/bamboo-recovery.apk" --output "$OUT/runs"
```

The runner retains the instrumentation result, PID-filtered log and JSON verification in a per-run directory. Each successful run verifies both APK digests, the distinct ART and HotSpot VM handles, the continuation checks, post-recovery Snappy call, unload, and return to the same launcher UI thread.

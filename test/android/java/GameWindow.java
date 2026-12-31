package dev.bamboo.game;

/** Native rendering probes ship without the launcher's Rust library or Java input bridge. */
abstract class GameWindow extends android.app.NativeActivity {
    protected boolean resumed;

    // The probe has no Rust validator. Always use the built-in hardware mappings.
    static long validInputSlots(int[] values) {
        return 0;
    }
}

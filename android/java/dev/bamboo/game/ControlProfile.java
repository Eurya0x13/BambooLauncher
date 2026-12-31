package dev.bamboo.game;

import android.graphics.RectF;
import android.util.Log;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.IOException;
import java.util.ArrayList;
import java.util.List;

/** Native game input layout and safe-area placement. Rust owns editing and persistence. */
public final class ControlProfile {
    private static final String TAG = "BambooControls";
    public static final int MAX_PROFILES = 8;
    public static final int MAX_WIDGETS = 48;

    public static final int BINDING_NONE = 0;
    public static final int KEY_F3 = 292;
    private static final int KEY_LEFT_CONTROL = 341;

    public static final class LookSettings {
        public float sensitivityX = 1.0f;
        public float sensitivityY = 1.0f;
        public String accelMode = "fixed"; // fixed | distance | speed
        public boolean invertY = false;
        public float slopDp = 2.0f;
        public boolean leftZoneBlocksLook = true;
        public boolean cameraHandoff = true;
        public float edgeGuardDp = 8.0f;
        public boolean menuAssistEnabled = true;

        public void clamp() {
            sensitivityX = clampFloat(sensitivityX, 0.2f, 3.0f, 1.0f);
            sensitivityY = clampFloat(sensitivityY, 0.2f, 3.0f, 1.0f);
            if (!"distance".equals(accelMode) && !"speed".equals(accelMode)) accelMode = "fixed";

            slopDp = clampFloat(slopDp, 0.0f, 8.0f, 2.0f);
            edgeGuardDp = clampFloat(edgeGuardDp, 0.0f, 24.0f, 8.0f);
        }

        public static LookSettings fromJson(JSONObject obj) {
            LookSettings s = new LookSettings();
            if (obj == null) return s;

            s.sensitivityX = (float) obj.optDouble("sensitivity_x", 1.0);
            s.sensitivityY = (float) obj.optDouble("sensitivity_y", 1.0);
            s.accelMode = obj.optString("accel_mode", "fixed");
            s.invertY = obj.optBoolean("invert_y", false);
            s.slopDp = (float) obj.optDouble("slop_dp", 2.0);
            s.leftZoneBlocksLook = obj.optBoolean("left_zone_blocks_look", true);
            s.cameraHandoff = obj.optBoolean("camera_handoff", true);
            s.edgeGuardDp = (float) obj.optDouble("edge_guard_dp", 8.0);
            s.menuAssistEnabled = obj.optBoolean("menu_assist_enabled", true);
            s.clamp();

            return s;
        }
    }

    public static final class Widget {
        public String kind = "button";         // button | joystick | dpad
        public String visibility = "in_game";  // in_game | menu | always
        public String anchor = "bottom_right"; // 9 anchors
        public float x = 24f;
        public float y = 24f;
        public float width = 52f;
        public float height = 52f;
        public float hitboxPad = 6f;
        public String shape = "rounded";       // rounded | circle
        public int binding = BINDING_NONE;
        public String trigger = "hold";        // hold | down | up | toggle
        public boolean dragLook = false;
        public boolean swipeThrough = false;
        public boolean floating = false;
        public boolean sprintLock = false;
        public float deadzone = 0.18f;
        public int sprintBinding = KEY_LEFT_CONTROL;

        public boolean isJoystick() {
            return "joystick".equals(kind);
        }

        public boolean isCircle() {
            return "circle".equals(shape) || isJoystick();
        }

        public boolean visibleIn(boolean captured, boolean menuAssistEnabled) {
            if ("always".equals(visibility)) return true;
            if (captured) return "in_game".equals(visibility);
            return menuAssistEnabled && "menu".equals(visibility);
        }

        public void clamp() {
            float min = isJoystick() ? 84f : 32f;
            float max = isJoystick() ? 220f : 160f;
            x = clampFloat(x, -400f, 1600f, 24f);
            y = clampFloat(y, -400f, 1000f, 24f);
            width = clampFloat(width, min, max, min);
            height = clampFloat(height, min, max, min);
            hitboxPad = clampFloat(hitboxPad, 0f, 24f, 6f);
            deadzone = clampFloat(deadzone, 0.08f, 0.45f, 0.18f);
            if (!"joystick".equals(kind) && !"dpad".equals(kind)) kind = "button";
            if (!"menu".equals(visibility) && !"always".equals(visibility)) visibility = "in_game";
            if (!"circle".equals(shape)) shape = "rounded";
            if (!"down".equals(trigger) && !"up".equals(trigger) && !"toggle".equals(trigger))
                trigger = "hold";
        }

        public static Widget fromJson(JSONObject obj) {
            Widget w = new Widget();
            if (obj == null) return w;

            w.kind = obj.optString("kind", "button");
            w.visibility = obj.optString("visibility", "in_game");
            w.anchor = obj.optString("anchor", "bottom_right");
            w.x = (float) obj.optDouble("x", 24.0);
            w.y = (float) obj.optDouble("y", 24.0);
            w.width = (float) obj.optDouble("width", 52.0);
            w.height = (float) obj.optDouble("height", 52.0);
            w.hitboxPad = (float) obj.optDouble("hitbox_pad", 6.0);
            w.shape = obj.optString("shape", "rounded");
            w.binding = obj.optInt("binding", BINDING_NONE);
            w.trigger = obj.optString("trigger", "hold");
            w.dragLook = obj.optBoolean("drag_look", false);
            w.swipeThrough = obj.optBoolean("swipe_through", false);
            w.floating = obj.optBoolean("floating", false);
            w.sprintLock = obj.optBoolean("sprint_lock", false);
            w.deadzone = (float) obj.optDouble("deadzone", 0.18);
            w.sprintBinding = obj.optInt("sprint_binding", KEY_LEFT_CONTROL);
            w.clamp();

            return w;
        }
    }

    // Host control: only the anchor and offsets cross the serialization boundary.
    static Widget settingsButton(JSONObject saved) {
        Widget button = new Widget();
        button.visibility = "always";
        button.shape = "circle";
        button.width = button.height = 40f;
        button.hitboxPad = 4f;
        button.anchor = saved == null ? "top_right" : saved.optString("anchor", "top_right");
        button.x = saved == null ? 12f : (float) saved.optDouble("x", 12);
        button.y = saved == null ? 8f : (float) saved.optDouble("y", 8);
        button.clamp();

        return button;
    }

    static Widget inputButton(JSONObject saved) {
        Widget button = settingsButton(saved);
        button.x = saved == null ? 60f : (float) saved.optDouble("x", 60);

        if (saved != null) {
            button.shape = saved.optString("shape", "circle");
            button.width = button.height = clampFloat((float) saved.optDouble("size", 40), 32, 80,
                    40);
        }

        button.clamp();

        return button;
    }

    public static final class Profile {
        // Only the input projection is decoded in Java. Forward the same document
        // to GPUI so optional host buttons, extension fields and fractions survive.
        private final JSONObject snapshot;
        final LookSettings look;
        final List<Widget> widgets = new ArrayList<>();
        final Widget settings;
        final Widget input;

        private Profile(JSONObject source) throws JSONException {
            JSONArray controls = source.getJSONArray("widgets");
            if (controls.length() > MAX_WIDGETS) throw new JSONException("Too many controls");

            snapshot = source;
            settings = settingsButton(source.optJSONObject("settings_button"));
            input = inputButton(source.optJSONObject("input_button"));
            look = LookSettings.fromJson(source.optJSONObject("look"));
            for (int i = 0; i < controls.length(); i++) {
                widgets.add(Widget.fromJson(controls.getJSONObject(i)));
            }
        }

        static final int HOST_BUTTONS = 2;

        boolean isHostButton(Widget widget) {
            return widget == settings || widget == input;
        }

        int controlCount() {
            return widgets.size() + HOST_BUTTONS;
        }

        Widget controlAt(int index) {
            if (index == widgets.size()) return input;
            if (index == widgets.size() + 1) return settings;
            return widgets.get(index);
        }

        public static Profile fromJson(JSONObject obj) throws JSONException {
            return new Profile(obj);
        }

        public JSONObject toJson() {
            return snapshot;
        }
    }

    public static Profile parseProfile(String raw, boolean zh) {
        if (raw == null || raw.trim().isEmpty()) return defaultProfile(zh);
        try {
            JSONObject obj = new JSONObject(raw);
            if (obj.has("widgets")) return Profile.fromJson(obj);

            // Older launcher requests could embed the entire store. Resolve only
            // its active entry, without maintaining a second editable store.
            JSONArray profiles = obj.getJSONArray("profiles");
            String active = obj.optString("active_profile_id", "two-finger");
            JSONObject first = null;
            for (int i = 0; i < profiles.length() && i < MAX_PROFILES; i++) {
                JSONObject entry = profiles.optJSONObject(i);
                if (entry == null) continue;
                if (first == null) first = entry;
                if (active.equals(entry.optString("id"))) return Profile.fromJson(entry);
            }

            if (first != null) return Profile.fromJson(first);
        } catch (JSONException e) {
            Log.w(TAG, "Unable to parse control profile JSON, using default", e);
        }

        return defaultProfile(zh);
    }

    /** Compute pixel rectangle of a widget inside the safe-area viewport. */
    public static void computeRect(Widget w, float safeLeft, float safeTop, float safeRight,
            float safeBottom, float viewWidth, float viewHeight, float density, RectF out) {
        float availW = Math.max(1f, viewWidth - safeLeft - safeRight);
        float availH = Math.max(1f, viewHeight - safeTop - safeBottom);
        float pw = Math.min(availW, w.width * density);
        float ph = Math.min(availH, w.height * density);
        float px = w.x * density;
        float py = w.y * density;
        float left;

        if (w.anchor.endsWith("_right")) {
            left = viewWidth - safeRight - pw - px;
        } else if (w.anchor.endsWith("_center") || "center".equals(w.anchor)) {
            left = safeLeft + (availW - pw) * 0.5f + px;
        } else {
            left = safeLeft + px;
        }

        float top;
        if (w.anchor.startsWith("bottom_")) {
            top = viewHeight - safeBottom - ph - py;
        } else if (w.anchor.startsWith("center")) {
            top = safeTop + (availH - ph) * 0.5f + py;
        } else {
            top = safeTop + py;
        }

        left = clampFloat(left, safeLeft, viewWidth - safeRight - pw, safeLeft);
        top = clampFloat(top, safeTop, viewHeight - safeBottom - ph, safeTop);
        out.set(left, top, left + pw, top + ph);
    }

    // Rust selects the preset and language before launching the game. Keep the
    // bundled two-finger fallback for standalone probes and missing requests.
    private static JSONObject templates;

    static void installPresets(android.content.res.Resources resources, int source) {
        if (templates != null) return;
        try (java.io.InputStream input = resources.openRawResource(source);
             java.io.ByteArrayOutputStream bytes = new java.io.ByteArrayOutputStream()) {
            byte[] chunk = new byte[4096];
            int count;
            while ((count = input.read(chunk)) != -1) bytes.write(chunk, 0, count);
            templates = new JSONObject(bytes.toString("UTF-8"));
        } catch (IOException | JSONException error) {
            throw new IllegalStateException("Invalid built-in controls", error);
        }
    }

    static Profile defaultProfile(boolean zh) {
        try {
            JSONArray widgets = new JSONArray();
            for (String layer : new String[]{"two_finger", "menu"}) {
                JSONArray items = templates.getJSONArray(layer);
                for (int i = 0; i < items.length(); i++) {
                    JSONObject item = items.getJSONObject(i);
                    if (zh) {
                        item = new JSONObject(item.toString());
                        item.put("label", item.getString("label_zh"));
                        item.put("description", item.getString("description_zh"));
                    }
                    widgets.put(item);
                }
            }

            return Profile.fromJson(new JSONObject()
                    .put("id", "two-finger")
                    .put("name", zh ? "经典二指" : "Two-Finger")
                    .put("preset", "two_finger")
                    .put("widgets", widgets));
        } catch (JSONException error) {
            throw new IllegalStateException("Invalid built-in controls", error);
        }
    }

    private static float clampFloat(float value, float min, float max, float fallback) {
        if (Float.isNaN(value) || Float.isInfinite(value)) return fallback;
        return Math.max(min, Math.min(max, value));
    }
}

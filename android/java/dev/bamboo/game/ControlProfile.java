package dev.bamboo.game;

import android.graphics.RectF;
import android.util.Log;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/** Shared FPS touch control schema, coordinate solver, and JSON persistence. */
public final class ControlProfile {
    private static final String TAG = "BambooControls";
    public static final int SCHEMA_VERSION = 1;
    public static final int MAX_PROFILES = 8;
    public static final int MAX_WIDGETS = 48;

    public static final int BINDING_NONE = 0;
    public static final int BINDING_MOUSE_LEFT = -1;
    public static final int BINDING_MOUSE_RIGHT = -2;
    public static final int BINDING_MOUSE_MIDDLE = -3;

    public static final int KEY_SPACE = 32;
    public static final int KEY_ESCAPE = 256;
    public static final int KEY_ENTER = 257;
    public static final int KEY_TAB = 258;
    public static final int KEY_BACKSPACE = 259;
    public static final int KEY_F1 = 290;
    public static final int KEY_F3 = 292;
    public static final int KEY_F5 = 294;
    public static final int KEY_LEFT_SHIFT = 340;
    public static final int KEY_LEFT_CONTROL = 341;
    public static final int KEY_LEFT_ALT = 342;

    public static final class BindingChoice {
        public final int code;
        public final String zhLabel;
        public final String enLabel;
        public final String shortName;

        BindingChoice(int code, String zhLabel, String enLabel, String shortName) {
            this.code = code;
            this.zhLabel = zhLabel;
            this.enLabel = enLabel;
            this.shortName = shortName;
        }

        public String display(boolean zh) {
            return zh ? zhLabel : enLabel;
        }
    }

    public static final BindingChoice[] BINDING_CHOICES = new BindingChoice[]{
            new BindingChoice(BINDING_MOUSE_LEFT, "鼠标左键（挖掘/攻击）", "Left Click (Dig/Attack)", "挖"),
            new BindingChoice(BINDING_MOUSE_RIGHT, "鼠标右键（放置/使用）", "Right Click (Use/Place)", "放"),
            new BindingChoice(BINDING_MOUSE_MIDDLE, "鼠标中键（选取方块）", "Middle Click (Pick)", "取"),
            new BindingChoice(KEY_SPACE, "空格（跳跃）", "Space (Jump)", "跳"),
            new BindingChoice(KEY_LEFT_SHIFT, "Left Shift（潜行/快捷转移）", "Left Shift (Sneak)", "蹲"),
            new BindingChoice(KEY_LEFT_CONTROL, "Left Ctrl（疾跑）", "Left Ctrl (Sprint)", "跑"),
            new BindingChoice('E', "E（背包）", "E (Inventory)", "包"),
            new BindingChoice('Q', "Q（丢弃）", "Q (Drop)", "丢"),
            new BindingChoice('F', "F（副手切换）", "F (Swap Offhand)", "副"),
            new BindingChoice('W', "W（前进）", "W (Forward)", "W"),
            new BindingChoice('A', "A（向左）", "A (Left)", "A"),
            new BindingChoice('S', "S（后退）", "S (Backward)", "S"),
            new BindingChoice('D', "D（向右）", "D (Right)", "D"),
            new BindingChoice(KEY_ESCAPE, "Esc（菜单/返回）", "Esc (Pause/Back)", "Esc"),
            new BindingChoice(KEY_TAB, "Tab（玩家列表）", "Tab (Player List)", "Tab"),
            new BindingChoice('T', "T（聊天）", "T (Chat)", "聊"),
            new BindingChoice('C', "C（缩放/自定义）", "C (Zoom/Custom)", "C"),
            new BindingChoice('R', "R（自定义）", "R (Custom)", "R"),
            new BindingChoice(KEY_F1, "F1（隐藏 HUD）", "F1 (Hide HUD)", "F1"),
            new BindingChoice(KEY_F3, "F3（调试信息）", "F3 (Debug HUD)", "F3"),
            new BindingChoice(KEY_F5, "F5（切换视角）", "F5 (Perspective)", "F5"),
            new BindingChoice('1', "快捷栏 1", "Hotbar 1", "1"),
            new BindingChoice('2', "快捷栏 2", "Hotbar 2", "2"),
            new BindingChoice('3', "快捷栏 3", "Hotbar 3", "3"),
            new BindingChoice('4', "快捷栏 4", "Hotbar 4", "4"),
            new BindingChoice('5', "快捷栏 5", "Hotbar 5", "5"),
            new BindingChoice('6', "快捷栏 6", "Hotbar 6", "6"),
            new BindingChoice('7', "快捷栏 7", "Hotbar 7", "7"),
            new BindingChoice('8', "快捷栏 8", "Hotbar 8", "8"),
            new BindingChoice('9', "快捷栏 9", "Hotbar 9", "9"),
    };

    public static String bindingName(int code, boolean zh) {
        for (BindingChoice choice : BINDING_CHOICES) {
            if (choice.code == code) return choice.display(zh);
        }

        if (code >= 'A' && code <= 'Z') return String.valueOf((char) code);
        if (code >= '0' && code <= '9') return String.valueOf((char) code);
        if (code >= KEY_F1 && code <= KEY_F1 + 11) return "F" + (code - KEY_F1 + 1);

        return zh ? "无绑定" : "Unbound";
    }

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

        public LookSettings copy() {
            LookSettings c = new LookSettings();
            c.sensitivityX = sensitivityX;
            c.sensitivityY = sensitivityY;
            c.accelMode = accelMode;
            c.invertY = invertY;
            c.slopDp = slopDp;
            c.leftZoneBlocksLook = leftZoneBlocksLook;
            c.cameraHandoff = cameraHandoff;
            c.edgeGuardDp = edgeGuardDp;
            c.menuAssistEnabled = menuAssistEnabled;

            return c;
        }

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

        public JSONObject toJson() throws JSONException {
            JSONObject obj = new JSONObject();
            obj.put("sensitivity_x", round2(sensitivityX));
            obj.put("sensitivity_y", round2(sensitivityY));
            obj.put("accel_mode", accelMode);
            obj.put("invert_y", invertY);
            obj.put("slop_dp", round2(slopDp));
            obj.put("left_zone_blocks_look", leftZoneBlocksLook);
            obj.put("camera_handoff", cameraHandoff);
            obj.put("edge_guard_dp", round2(edgeGuardDp));
            obj.put("menu_assist_enabled", menuAssistEnabled);

            return obj;
        }
    }

    public static final class Widget {
        public String id = "";
        public String kind = "button";         // button | joystick | dpad
        public String visibility = "in_game";  // in_game | menu | always
        public String anchor = "bottom_right"; // 9 anchors
        public float x = 24f;
        public float y = 24f;
        public float width = 52f;
        public float height = 52f;
        public float hitboxPad = 6f;
        public float opacity = 0.78f;
        public String shape = "rounded";       // rounded | circle
        public String label = "";
        public String description = "";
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

        public Widget copy() {
            Widget w = new Widget();
            w.id = id;
            w.kind = kind;
            w.visibility = visibility;
            w.anchor = anchor;
            w.x = x;
            w.y = y;
            w.width = width;
            w.height = height;
            w.hitboxPad = hitboxPad;
            w.opacity = opacity;
            w.shape = shape;
            w.label = label;
            w.description = description;
            w.binding = binding;
            w.trigger = trigger;
            w.dragLook = dragLook;
            w.swipeThrough = swipeThrough;
            w.floating = floating;
            w.sprintLock = sprintLock;
            w.deadzone = deadzone;
            w.sprintBinding = sprintBinding;

            return w;
        }

        public void clamp() {
            float min = isJoystick() ? 84f : 32f;
            float max = isJoystick() ? 220f : 160f;
            x = clampFloat(x, -400f, 1600f, 24f);
            y = clampFloat(y, -400f, 1000f, 24f);
            width = clampFloat(width, min, max, min);
            height = clampFloat(height, min, max, min);
            hitboxPad = clampFloat(hitboxPad, 0f, 24f, 6f);
            opacity = clampFloat(opacity, 0.15f, 1.0f, 0.78f);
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

            w.id = obj.optString("id", "");
            w.kind = obj.optString("kind", "button");
            w.visibility = obj.optString("visibility", "in_game");
            w.anchor = obj.optString("anchor", "bottom_right");
            w.x = (float) obj.optDouble("x", 24.0);
            w.y = (float) obj.optDouble("y", 24.0);
            w.width = (float) obj.optDouble("width", 52.0);
            w.height = (float) obj.optDouble("height", 52.0);
            w.hitboxPad = (float) obj.optDouble("hitbox_pad", 6.0);
            w.opacity = (float) obj.optDouble("opacity", 0.78);
            w.shape = obj.optString("shape", "rounded");
            w.label = obj.optString("label", "");
            w.description = obj.optString("description", w.label);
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

        public JSONObject toJson() throws JSONException {
            JSONObject obj = new JSONObject();
            obj.put("id", id);
            obj.put("kind", kind);
            obj.put("visibility", visibility);
            obj.put("anchor", anchor);
            obj.put("x", round1(x));
            obj.put("y", round1(y));
            obj.put("width", round1(width));
            obj.put("height", round1(height));
            obj.put("hitbox_pad", round1(hitboxPad));
            obj.put("opacity", round2(opacity));
            obj.put("shape", shape);
            obj.put("label", label);
            obj.put("description", description);
            obj.put("binding", binding);
            obj.put("trigger", trigger);
            obj.put("drag_look", dragLook);
            obj.put("swipe_through", swipeThrough);
            obj.put("floating", floating);
            obj.put("sprint_lock", sprintLock);
            obj.put("deadzone", round2(deadzone));
            obj.put("sprint_binding", sprintBinding);

            return obj;
        }
    }

    // Host control: only the anchor and offsets cross the serialization boundary.
    static Widget settingsButton(JSONObject saved) {
        Widget button = new Widget();
        button.id = "bamboo:settings";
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
        button.id = "bamboo:input";
        button.x = saved == null ? 60f : (float) saved.optDouble("x", 60);
        button.opacity = saved == null ? 0.85f : (float) saved.optDouble("opacity", 0.85);

        if (saved != null) {
            button.shape = saved.optString("shape", "circle");
            button.width = button.height = clampFloat((float) saved.optDouble("size", 40), 32, 80,
                    40);
        }

        button.clamp();

        return button;
    }

    public static final class Profile {
        public String id = "two-finger";
        public String name = "经典二指";
        public String preset = "two_finger";
        public LookSettings look = new LookSettings();
        public final List<Widget> widgets = new ArrayList<>();
        Widget settings = settingsButton(null);

        Widget input = inputButton(null);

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

        public Profile copy() {
            Profile p = new Profile();
            p.id = id;
            p.name = name;
            p.preset = preset;
            p.look = look.copy();
            p.settings = settings.copy();
            p.input = input.copy();
            for (Widget w : widgets) p.widgets.add(w.copy());

            return p;
        }

        public void sanitize() {
            look.clamp();
            while (widgets.size() > MAX_WIDGETS) widgets.remove(widgets.size() - 1);
            for (int i = 0; i < widgets.size(); i++) {
                Widget w = widgets.get(i);
                if (w.id == null || w.id.trim().isEmpty()) w.id = "widget-" + (i + 1);
                w.clamp();
            }
        }

        public static Profile fromJson(JSONObject obj) {
            Profile p = new Profile();
            if (obj == null) return p;

            p.id = obj.optString("id", "two-finger");
            p.name = obj.optString("name", "Profile");
            p.preset = obj.optString("preset", "two_finger");
            p.settings = settingsButton(obj.optJSONObject("settings_button"));
            p.input = inputButton(obj.optJSONObject("input_button"));
            p.look = LookSettings.fromJson(obj.optJSONObject("look"));
            JSONArray array = obj.optJSONArray("widgets");
            if (array != null) {
                for (int i = 0; i < array.length() && i < MAX_WIDGETS; i++) {
                    JSONObject item = array.optJSONObject(i);
                    if (item != null) p.widgets.add(Widget.fromJson(item));
                }
            }

            p.sanitize();

            return p;
        }

        public JSONObject toJson() throws JSONException {
            JSONObject obj = new JSONObject();
            obj.put("id", id);
            obj.put("name", name);
            obj.put("preset", preset);
            obj.put("look", look.toJson());
            obj.put("input_button", new JSONObject().put("anchor", input.anchor).put("x",
                    round1(input.x)).put("y", round1(input.y)).put("size", round1(input.width))
                    .put("opacity", round2(input.opacity)).put("shape", input.shape));
            obj.put("settings_button", new JSONObject().put("anchor", settings.anchor)
                    .put("x", round1(settings.x)).put("y", round1(settings.y)));
            JSONArray array = new JSONArray();
            for (Widget w : widgets) array.put(w.toJson());

            obj.put("widgets", array);

            return obj;
        }
    }

    public static final class Store {
        public int version = SCHEMA_VERSION;
        public String activeProfileId = "two-finger";
        public final List<Profile> profiles = new ArrayList<>();

        public Profile active() {
            for (Profile p : profiles) {
                if (p.id.equals(activeProfileId)) return p;
            }

            return profiles.get(0);
        }

        public void sanitize(boolean zh) {
            version = SCHEMA_VERSION;
            while (profiles.size() > MAX_PROFILES) profiles.remove(profiles.size() - 1);
            if (profiles.isEmpty()) {
                Store def = defaultStore(zh);
                profiles.addAll(def.profiles);
                activeProfileId = def.activeProfileId;
                return;
            }

            for (int i = 0; i < profiles.size(); i++) {
                Profile p = profiles.get(i);
                if (p.id == null || p.id.trim().isEmpty()) p.id = "profile-" + (i + 1);
                if (p.name == null || p.name.trim().isEmpty()) p.name = "Profile " + (i + 1);

                p.sanitize();
            }

            boolean found = false;
            for (Profile p : profiles) {
                if (p.id.equals(activeProfileId)) {
                    found = true;
                    break;
                }
            }

            if (!found) activeProfileId = profiles.get(0).id;
        }

        public static Store fromJson(JSONObject obj, boolean zh) {
            Store s = new Store();
            if (obj == null) return defaultStore(zh);

            s.version = obj.optInt("version", SCHEMA_VERSION);
            s.activeProfileId = obj.optString("active_profile_id", "two-finger");
            JSONArray array = obj.optJSONArray("profiles");
            if (array != null) {
                for (int i = 0; i < array.length() && i < MAX_PROFILES; i++) {
                    JSONObject item = array.optJSONObject(i);
                    if (item != null) s.profiles.add(Profile.fromJson(item));
                }
            }

            s.sanitize(zh);

            return s;
        }

        public JSONObject toJson() throws JSONException {
            JSONObject obj = new JSONObject();
            obj.put("version", SCHEMA_VERSION);
            obj.put("active_profile_id", activeProfileId);
            JSONArray array = new JSONArray();
            for (Profile p : profiles) array.put(p.toJson());

            obj.put("profiles", array);

            return obj;
        }
    }

    public static Profile parseProfile(String raw, boolean zh) {
        if (raw == null || raw.trim().isEmpty()) return defaultStore(zh).active();
        try {
            JSONObject obj = new JSONObject(raw);
            if (obj.has("widgets")) return Profile.fromJson(obj);
            if (obj.has("profiles")) return Store.fromJson(obj, zh).active();
        } catch (JSONException e) {
            Log.w(TAG, "Unable to parse control profile JSON, using default", e);
        }

        return defaultStore(zh).active();
    }

    public static Store loadStoreFile(File file, boolean zh) {
        if (file == null || !file.isFile()) return defaultStore(zh);
        try {
            return Store.fromJson(readStore(file), zh);
        } catch (IOException | JSONException e) {
            Log.w(TAG, "Unable to load touch-controls.json, using defaults", e);
            return defaultStore(zh);
        }
    }

    private static JSONObject readStore(File file) throws IOException, JSONException {
        try (FileInputStream in = new FileInputStream(file)) {
            byte[] bytes = new byte[(int) Math.min(file.length(), 512 * 1024)];
            int read = 0;

            while (read < bytes.length) {
                int n = in.read(bytes, read, bytes.length - read);
                if (n <= 0) break;
                read += n;
            }

            String text = new String(bytes, 0, read, StandardCharsets.UTF_8);

            return new JSONObject(text);
        }
    }

    public static boolean saveStoreFile(File file, Store store, boolean zh) {
        if (file == null || store == null) return false;

        store.sanitize(zh);

        try {
            return writeStore(file, store.toJson());
        } catch (JSONException e) {
            Log.w(TAG, "Unable to encode touch controls", e);
            return false;
        }
    }

    // Change only the edited axis of the live profile. Preserve custom controls and all other
    // profiles.
    static boolean saveSensitivity(File file, Profile live, boolean zh, boolean xAxis) {
        if (file == null) return false;
        try {
            boolean exists = file.isFile();
            JSONObject raw = null;
            if (exists) {
                try {
                    raw = readStore(file);
                } catch (JSONException corrupt) {
                    exists = false;
                }
            }

            JSONArray profiles = raw != null ? raw.optJSONArray("profiles") : null;
            if (profiles == null) {
                exists = false;
                raw = defaultStore(zh).toJson();
                profiles = raw.getJSONArray("profiles");
            }

            for (int i = 0; i < profiles.length(); i++) {
                JSONObject entry = profiles.optJSONObject(i);
                if (entry == null || !live.id.equals(entry.optString("id"))) continue;
                if (!exists) {
                    profiles.put(i, live.toJson());
                    raw.put("active_profile_id", live.id);
                } else {
                    JSONObject look = entry.optJSONObject("look");
                    if (look == null) look = new JSONObject();

                    if (xAxis) {
                        look.put("sensitivity_x", round2(live.look.sensitivityX));
                    } else {
                        look.put("sensitivity_y", round2(live.look.sensitivityY));
                    }

                    entry.put("look", look);
                }

                return writeStore(file, raw);
            }

            // A migrated layout may exist only in the launch request.
            if (profiles.length() >= MAX_PROFILES) return false;

            profiles.put(live.toJson());
            raw.put("active_profile_id", live.id);

            return writeStore(file, raw);
        } catch (IOException | JSONException e) {
            Log.w(TAG, "Unable to update touch sensitivity", e);
            return false;
        }
    }

    private static boolean writeStore(File file, JSONObject raw) {
        File parent = file.getAbsoluteFile().getParentFile();
        if (!parent.isDirectory() && !parent.mkdirs() && !parent.isDirectory()) return false;

        File tmp = null;
        try {
            tmp = File.createTempFile("touch-controls-", ".tmp", parent);
            try (FileOutputStream out = new FileOutputStream(tmp)) {
                out.write(raw.toString(2).getBytes(StandardCharsets.UTF_8));
                out.getFD().sync();
            }
            return tmp.renameTo(file);
        } catch (IOException | JSONException e) {
            Log.w(TAG, "Unable to write touch-controls.json", e);
            return false;
        } finally {
            if (tmp != null) tmp.delete();
        }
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

    /**
     * Convert dragged pixel rectangle back into dp coordinates relative to nearest corner anchor.
     */
    public static void updateFromRect(Widget w, RectF rect, float safeLeft, float safeTop,
            float safeRight, float safeBottom, float viewWidth, float viewHeight, float density) {
        float safeCenterX = safeLeft + (viewWidth - safeLeft - safeRight) * 0.5f;
        float safeCenterY = safeTop + (viewHeight - safeTop - safeBottom) * 0.5f;
        boolean right = rect.centerX() >= safeCenterX;
        boolean bottom = rect.centerY() >= safeCenterY;

        w.anchor = (bottom ? "bottom_" : "top_") + (right ? "right" : "left");
        w.width = rect.width() / density;
        w.height = rect.height() / density;
        float xPx = right ? (viewWidth - safeRight - rect.right) : (rect.left - safeLeft);
        float yPx = bottom ? (viewHeight - safeBottom - rect.bottom) : (rect.top - safeTop);
        w.x = Math.max(0f, xPx / density);
        w.y = Math.max(0f, yPx / density);
        w.clamp();
    }

    public static Store defaultStore(boolean zh) {
        Store store = new Store();
        Profile two = preset("two_finger", zh);
        Profile four = preset("four_finger", zh);
        Profile dpad = preset("classic_dpad", zh);

        store.profiles.add(two);
        store.profiles.add(four);
        store.profiles.add(dpad);
        store.activeProfileId = two.id;

        return store;
    }

    public static Profile preset(String kind, boolean zh) {
        Profile p = new Profile();
        if ("four_finger".equals(kind)) {
            p.id = "four-finger";
            p.name = zh ? "四指爪" : "Four-Finger Claw";
            p.preset = "four_finger";
            p.widgets.add(makeJoystick("move-joystick", zh ? "移动" : "Move", 24, 22, 128, false,
                    true));
            p.widgets.add(makeButton("attack", zh ? "挖" : "Dig", "top_left", 22, 54, 62, 62,
                    "circle", BINDING_MOUSE_LEFT, "hold", false));
            p.widgets.add(makeButton("use", zh ? "放" : "Use", "top_left", 96, 54, 56, 56, "circle",
                    BINDING_MOUSE_RIGHT, "hold", false));
            p.widgets.add(makeButton("jump", zh ? "跳" : "Jump", "top_right", 22, 60, 58, 58,
                    "circle", KEY_SPACE, "hold", true));
            p.widgets.add(makeButton("sneak", zh ? "蹲" : "Sneak", "top_right", 92, 60, 50, 50,
                    "circle", KEY_LEFT_SHIFT, "toggle", false));
            p.widgets.add(makeButton("inventory", zh ? "包" : "Bag", "bottom_right", 22, 22, 50, 50,
                    "rounded", 'E', "down", false));
            p.widgets.add(makeButton("drop", zh ? "丢" : "Drop", "bottom_right", 82, 22, 44, 44,
                    "rounded", 'Q', "down", false));
            p.widgets.add(makeButton("offhand", zh ? "副" : "Swap", "bottom_right", 136, 22, 44, 44,
                    "rounded", 'F', "down", false));
            p.widgets.add(makeButton("perspective", "F5", "top_right", 124, 12, 44, 36, "rounded",
                    KEY_F5, "down", false));
        } else if ("classic_dpad".equals(kind)) {
            p.id = "classic-dpad";
            p.name = zh ? "滑切十字键" : "Swipe D-Pad";
            p.preset = "classic_dpad";
            p.widgets.add(makeDpadKey("move-w", "W", 70, 74, 'W'));
            p.widgets.add(makeDpadKey("move-a", "A", 16, 20, 'A'));
            p.widgets.add(makeDpadKey("move-s", "S", 70, 20, 'S'));
            p.widgets.add(makeDpadKey("move-d", "D", 124, 20, 'D'));
            p.widgets.add(makeButton("sprint", zh ? "跑" : "Run", "bottom_left", 70, 132, 46, 38,
                    "rounded", KEY_LEFT_CONTROL, "toggle", false));
            p.widgets.add(makeButton("attack", zh ? "挖" : "Dig", "bottom_right", 82, 20, 58, 58,
                    "circle", BINDING_MOUSE_LEFT, "hold", true));
            p.widgets.add(makeButton("use", zh ? "放" : "Use", "bottom_right", 16, 20, 58, 58,
                    "circle", BINDING_MOUSE_RIGHT, "hold", true));
            p.widgets.add(makeButton("jump", zh ? "跳" : "Jump", "bottom_right", 16, 88, 54, 54,
                    "circle", KEY_SPACE, "hold", true));
            p.widgets.add(makeButton("sneak", zh ? "蹲" : "Sneak", "bottom_right", 82, 88, 48, 48,
                    "circle", KEY_LEFT_SHIFT, "toggle", false));
            p.widgets.add(makeButton("inventory", zh ? "包" : "Bag", "bottom_right", 148, 20, 48, 48,
                    "rounded", 'E', "down", false));
        } else {
            p.id = "two-finger";
            p.name = zh ? "经典二指" : "Two-Finger";
            p.preset = "two_finger";
            p.widgets.add(makeJoystick("move-joystick", zh ? "移动" : "Move", 24, 22, 132, true,
                    true));
            p.widgets.add(makeButton("attack", zh ? "挖" : "Dig", "bottom_right", 96, 22, 62, 62,
                    "circle", BINDING_MOUSE_LEFT, "hold", true));
            p.widgets.add(makeButton("use", zh ? "放" : "Use", "bottom_right", 20, 36, 58, 58,
                    "circle", BINDING_MOUSE_RIGHT, "hold", true));
            p.widgets.add(makeButton("jump", zh ? "跳" : "Jump", "bottom_right", 22, 110, 56, 56,
                    "circle", KEY_SPACE, "hold", true));
            p.widgets.add(makeButton("sneak", zh ? "蹲" : "Sneak", "bottom_right", 96, 104, 48, 48,
                    "circle", KEY_LEFT_SHIFT, "toggle", false));
            p.widgets.add(makeButton("inventory", zh ? "包" : "Bag", "bottom_right", 172, 22, 48, 48,
                    "rounded", 'E', "down", false));
            p.widgets.add(makeButton("drop", zh ? "丢" : "Drop", "bottom_right", 172, 80, 44, 44,
                    "rounded", 'Q', "down", false));
            p.widgets.add(makeButton("offhand", zh ? "副" : "Swap", "bottom_right", 156, 134, 44, 44,
                    "rounded", 'F', "down", false));
            p.widgets.add(makeButton("perspective", "F5", "top_right", 124, 12, 44, 36, "rounded",
                    KEY_F5, "down", false));
        }

        addMenuAssist(p, zh);
        return p;
    }

    private static Widget makeJoystick(String id, String label, float x, float y, float size,
                                       boolean floating, boolean sprintLock) {
        Widget w = new Widget();
        w.id = id;
        w.kind = "joystick";
        w.visibility = "in_game";
        w.anchor = "bottom_left";
        w.x = x;
        w.y = y;
        w.width = size;
        w.height = size;
        w.hitboxPad = 12f;
        w.opacity = 0.72f;
        w.shape = "circle";
        w.label = label;
        w.description = label;
        w.floating = floating;
        w.sprintLock = sprintLock;
        w.deadzone = 0.18f;
        w.sprintBinding = KEY_LEFT_CONTROL;

        return w;
    }

    private static Widget makeButton(String id, String label, String anchor, float x, float y,
                                     float width, float height, String shape, int binding,
                                     String trigger, boolean dragLook) {
        Widget w = new Widget();
        w.id = id;
        w.kind = "button";
        w.visibility = "in_game";
        w.anchor = anchor;
        w.x = x;
        w.y = y;
        w.width = width;
        w.height = height;
        w.hitboxPad = 6f;
        w.opacity = 0.78f;
        w.shape = shape;
        w.label = label;
        w.description = label;
        w.binding = binding;
        w.trigger = trigger;
        w.dragLook = dragLook;

        return w;
    }

    private static Widget makeDpadKey(String id, String label, float x, float y, int binding) {
        Widget w = makeButton(id, label, "bottom_left", x, y, 50, 50, "rounded", binding, "hold",
                false);
        w.swipeThrough = true;
        w.hitboxPad = 8f;
        return w;
    }

    private static void addMenuAssist(Profile p, boolean zh) {
        Widget shift = makeButton("menu-shift", "Shift", "bottom_left", 16, 22, 62, 44, "rounded",
                KEY_LEFT_SHIFT, "toggle", false);
        shift.visibility = "menu";
        shift.opacity = 0.82f;
        p.widgets.add(shift);

        Widget split = makeButton("menu-right", zh ? "拆分" : "Split", "bottom_left", 86, 22, 62, 44,
                "rounded", BINDING_MOUSE_RIGHT, "toggle", false);
        split.visibility = "menu";
        split.opacity = 0.82f;
        p.widgets.add(split);

        Widget esc = makeButton("menu-esc", "Esc", "top_left", 16, 14, 52, 36, "rounded",
                KEY_ESCAPE, "down", false);
        esc.visibility = "menu";
        esc.opacity = 0.82f;
        p.widgets.add(esc);
    }

    private static float clampFloat(float value, float min, float max, float fallback) {
        if (Float.isNaN(value) || Float.isInfinite(value)) return fallback;
        return Math.max(min, Math.min(max, value));
    }

    private static double round1(float v) {
        return Math.round(v * 10.0) / 10.0;
    }

    private static double round2(float v) {
        return Math.round(v * 100.0) / 100.0;
    }
}

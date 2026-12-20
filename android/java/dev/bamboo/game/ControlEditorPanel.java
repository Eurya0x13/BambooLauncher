package dev.bamboo.game;

import android.app.Dialog;
import android.content.Context;
import android.graphics.Color;
import android.graphics.Insets;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.StateListDrawable;
import android.text.InputFilter;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.SeekBar;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayDeque;
import java.util.Deque;

/**
 * FPS-style full-screen WYSIWYG layout editor overlay (shared by Launcher Settings and in-game
 * HUD).
 */
public final class ControlEditorPanel extends ControlSurface {
    public interface Callbacks {
        boolean onSave(ControlProfile.Store store);

        void onCancel();

        default void onTestModeChanged(boolean testing) {}
    }

    private static final int MAX_UNDO = 24;

    private final ControlProfile.Store store;
    private final Callbacks callbacks;
    private final ControlOverlayView overlay;

    private final LinearLayout topBar;
    private final Button showToolsBtn;
    private final Button profileBtn, layerBtn, undoBtn, redoBtn;
    private final LinearLayout inspector;
    private final TextView inspectorTitle;
    private final Button detailBtn;
    private final String initialStore;
    private final ScrollView inspectorScroll;
    private final LinearLayout inspectorContent;

    private final Deque<String> undoStack = new ArrayDeque<>();
    private final Deque<String> redoStack = new ArrayDeque<>();
    private boolean snapEnabled = true;
    private boolean advanced;
    private boolean toolsHidden;
    private ControlProfile.Widget inspected;
    private int inspectorScrollY;
    private int safeLeft, safeTop, safeRight, safeBottom;
    private EditorDialog activeDialog;

    public ControlEditorPanel(Context context, ControlProfile.Store store, boolean zh,
            int[] appearance, Callbacks callbacks) {
        super(context, zh, appearance);
        this.store = store;
        initialStore = storeSnapshot();

        // A second finger must not save, undo or select a different tool mid-drag.
        // The canvas itself still receives every pointer in test mode.
        setMotionEventSplittingEnabled(false);
        this.callbacks = callbacks;

        overlay = new ControlOverlayView(context);
        overlay.setLanguage(zh);
        overlay.setEditorColors(colors[6], colors[3], colors[1], colors[4]);
        overlay.setProfile(store.active());
        overlay.setMode(ControlOverlayView.MODE_EDIT);
        overlay.setSnapEnabled(true);
        overlay.setEditorListener(new ControlOverlayView.EditorListener() {
            @Override
            public void onWidgetSelected(int index) {
                refreshInspector();
            }

            @Override
            public void onWidgetChanged(int index) {
                pushUndoSnapshot();
            }

            @Override
            public void onDragging(boolean dragging) {
                if (dragging) {
                    topBar.setVisibility(INVISIBLE);
                    inspector.setVisibility(INVISIBLE);
                    showToolsBtn.setVisibility(INVISIBLE);
                } else {
                    updateTools();
                }
            }
        });
        addView(overlay, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT));

        // Keep the commit actions outside the horizontally scrollable tools.
        topBar = new LinearLayout(context);
        topBar.setOrientation(LinearLayout.HORIZONTAL);
        topBar.setGravity(Gravity.CENTER_VERTICAL);
        topBar.setPadding(dp(4), 0, dp(4), 0);
        topBar.setClickable(true);
        topBar.setBackground(surface(colors[1], colors[2]));

        profileBtn = barButton(store.active().name, false);
        profileBtn.setMaxWidth(dp(128));
        profileBtn.setOnClickListener(v -> showProfileChooser());
        layerBtn = barButton(zh ? "游戏内" : "In-Game", false);
        layerBtn.setOnClickListener(v -> toggleEditLayer());
        Button addBtn = barButton(zh ? "+ 添加" : "+ Add", false);
        addBtn.setOnClickListener(v -> showAddMenu());
        undoBtn = barButton(zh ? "撤销" : "Undo", false);
        undoBtn.setOnClickListener(v -> undo());
        redoBtn = barButton(zh ? "重做" : "Redo", false);
        redoBtn.setOnClickListener(v -> redo());
        Button testBtn = barButton(zh ? "试按" : "Test", false);
        testBtn.setOnClickListener(v -> toggleTestMode());
        Button moreBtn = barButton(zh ? "更多" : "More", false);
        moreBtn.setOnClickListener(v -> showToolsMenu());
        Button cancelBtn = barButton(zh ? "取消" : "Cancel", false);
        cancelBtn.setOnClickListener(v -> requestCancel());
        Button saveBtn = barButton(zh ? "保存" : "Save", false);
        styleBarButton(saveBtn, false, true);
        saveBtn.setOnClickListener(v -> {
            store.sanitize(zh);

            if (!callbacks.onSave(store)) {
                Toast.makeText(getContext(), zh ? "无法保存触控布局" : "Unable to save touch layout",
                        Toast.LENGTH_SHORT).show();
            }
        });

        topBar.addView(cancelBtn, toolbarItem());
        HorizontalScrollView toolsScroll = new HorizontalScrollView(context);
        toolsScroll.setFillViewport(false);
        toolsScroll.setHorizontalScrollBarEnabled(true);
        toolsScroll.setScrollbarFadingEnabled(false);
        LinearLayout tools = new LinearLayout(context);
        tools.setOrientation(LinearLayout.HORIZONTAL);
        tools.setGravity(Gravity.CENTER_VERTICAL);

        for (Button button : new Button[]{profileBtn, layerBtn, addBtn, undoBtn, redoBtn, testBtn,
                moreBtn}) {
            tools.addView(button, toolbarItem());
        }

        toolsScroll.addView(tools, new LayoutParams(LayoutParams.WRAP_CONTENT, dp(40)));
        topBar.addView(toolsScroll, new LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, dp(40),
                1f));
        topBar.addView(saveBtn, toolbarItem());
        addView(topBar, new LayoutParams(LayoutParams.WRAP_CONTENT, dp(42),
                Gravity.TOP | Gravity.CENTER_HORIZONTAL));
        showToolsBtn = barButton(zh ? "显示工具" : "Show Tools", false);
        showToolsBtn.setVisibility(GONE);
        showToolsBtn.setOnClickListener(v -> {
            if (overlay.getMode() == ControlOverlayView.MODE_TEST) {
                toggleTestMode();
            } else {
                showTools(true);
            }
        });
        LayoutParams showLp = new LayoutParams(LayoutParams.WRAP_CONTENT, dp(36),
                Gravity.TOP | Gravity.CENTER_HORIZONTAL);
        showLp.topMargin = dp(4);
        addView(showToolsBtn, showLp);

        inspector = new LinearLayout(context);
        inspector.setOrientation(LinearLayout.VERTICAL);
        inspector.setBackground(surface(colors[1], colors[2]));
        inspector.setClickable(true);
        inspector.setVisibility(GONE);
        LinearLayout header = new LinearLayout(context);
        header.setGravity(Gravity.CENTER_VERTICAL);
        header.setBackgroundColor(colors[12]);
        header.setPadding(dp(10), 0, dp(4), 0);
        inspectorTitle = labelText("", 14, true);
        inspectorTitle.setSingleLine();
        inspectorTitle.setEllipsize(TextUtils.TruncateAt.END);
        header.addView(inspectorTitle, new LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT,
                1f));
        detailBtn = barButton("", false);
        detailBtn.setOnClickListener(v -> {
            advanced = !advanced;
            inspectorScrollY = 0;
            renderInspector();
        });
        header.addView(detailBtn, toolbarItem());
        Button close = barButton("×", false);
        close.setContentDescription(zh ? "取消选中" : "Deselect");
        close.setTextSize(19);
        close.setOnClickListener(v -> overlay.setSelectedIndex(-1));
        header.addView(close, new LinearLayout.LayoutParams(dp(36), dp(32)));
        inspector.addView(header, new LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, dp(42)));
        inspectorScroll = new ScrollView(context);
        inspectorScroll.setVerticalScrollBarEnabled(true);
        inspectorScroll.setScrollbarFadingEnabled(false);
        inspectorContent = new LinearLayout(context);
        inspectorContent.setOrientation(LinearLayout.VERTICAL);
        inspectorContent.setPadding(dp(10), dp(4), dp(10), dp(8));
        inspectorScroll.addView(inspectorContent);
        inspector.addView(inspectorScroll, new LinearLayout.LayoutParams(
                LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT));
        addView(inspector, new LayoutParams(dp(256), LayoutParams.WRAP_CONTENT, Gravity.TOP));

        pushUndoSnapshot();
        updateUndoButtons();
    }

    @Override
    public WindowInsets onApplyWindowInsets(WindowInsets insets) {
        if (insets != null) {
            Insets safe = StartupPanel.controlInsets(insets);
            safeLeft = safe.left;
            safeTop = safe.top;
            safeRight = safe.right;
            safeBottom = safe.bottom;
            LayoutParams showLp = (LayoutParams) showToolsBtn.getLayoutParams();
            showLp.topMargin = safeTop + dp(4);
            showLp.leftMargin = showLp.rightMargin = Math.max(safeLeft, safeRight);
            showToolsBtn.setLayoutParams(showLp);
            updateInspectorDock();
        }

        return super.onApplyWindowInsets(insets);
    }

    private void showTools(boolean visible) {
        toolsHidden = !visible;
        updateTools();
        refreshInspector();
    }

    private void updateTools() {
        boolean test = overlay.getMode() == ControlOverlayView.MODE_TEST;
        topBar.setVisibility(test || toolsHidden ? GONE : VISIBLE);
        showToolsBtn.setVisibility(test || toolsHidden ? VISIBLE : GONE);
        showToolsBtn.setText(test ? (zh ? "返回编辑" : "Edit layout") : (zh ? "显示工具" : "Show tools"));
        styleBarButton(showToolsBtn, false, test);
        if (!test) showToolsBtn.setBackground(surface(colors[1], colors[3]));
    }

    private String storeSnapshot() {
        try {
            return store.toJson().toString();
        } catch (JSONException invalid) {
            return null;
        }
    }

    private void requestCancel() {
        if (initialStore != null && initialStore.equals(storeSnapshot())) {
            callbacks.onCancel();
            return;
        }

        confirm(zh ? "放弃更改" : "Discard changes",
                zh ? "未保存的布局更改将丢失。" : "Your unsaved layout changes will be lost.",
                zh ? "继续编辑" : "Keep editing", zh ? "放弃更改" : "Discard", callbacks::onCancel);
    }

    void handleBack() {
        if (overlay.getMode() == ControlOverlayView.MODE_TEST) {
            toggleTestMode();
        } else if (toolsHidden) {
            showTools(true);
        } else if (advanced && inspector.getVisibility() == VISIBLE) {
            detailBtn.performClick();
        } else if (overlay.getSelectedIndex() >= 0) {
            overlay.setSelectedIndex(-1);
        } else {
            requestCancel();
        }
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (event.getKeyCode() == KeyEvent.KEYCODE_BACK ||
                event.getKeyCode() == KeyEvent.KEYCODE_ESCAPE) {
            if (event.getAction() == KeyEvent.ACTION_UP && !event.isCanceled()) handleBack();
            return true;
        }

        return super.dispatchKeyEvent(event);
    }

    private LinearLayout.LayoutParams toolbarItem() {
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, dp(32));
        params.setMargins(dp(2), 0, dp(2), 0);
        return params;
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        updateInspectorDock();
    }

    private void toggleEditLayer() {
        setLayer(!overlay.isEditMenuLayer());
    }

    private void setLayer(boolean next) {
        overlay.setEditMenuLayer(next);
        layerBtn.setText(next ? (zh ? "菜单层" : "Menu") : (zh ? "游戏内" : "In-Game"));
        styleBarButton(layerBtn, next, false);
        refreshInspector();
    }

    private void toggleTestMode() {
        boolean enteringTest = overlay.getMode() != ControlOverlayView.MODE_TEST;
        overlay.setMode(enteringTest ? ControlOverlayView.MODE_TEST : ControlOverlayView.MODE_EDIT);
        callbacks.onTestModeChanged(enteringTest);
        updateTools();
        refreshInspector();
    }

    private void showWidgetList() {
        ControlProfile.Profile profile = store.active();
        String[] names = new String[profile.controlCount()];

        for (int i = 0; i < names.length; i++) {
            ControlProfile.Widget w = profile.controlAt(i);
            if (w == profile.settings) {
                names[i] = zh ? "游戏设置 - 常驻" : "Game settings - Always visible";
                continue;
            }

            if (w == profile.input) {
                names[i] = zh ? "输入 - 常驻" : "Keyboard - Always visible";
                continue;
            }

            String layer = "always".equals(w.visibility) ? (zh ? "始终" : "Always")
                    : "menu".equals(w.visibility) ? (zh ? "菜单" : "Menu") : (zh ? "游戏内" : "In-game");
            names[i] = (i + 1) + ". " + (w.isJoystick() ? (zh ? "摇杆" : "Joystick") : w.label +
                    " - " + ControlProfile.bindingName(w.binding, zh)) + "  /  " + layer;
        }

        choose(zh ? "选择控件" : "Select control", names, overlay.getSelectedIndex(), which -> {
            ControlProfile.Widget w = profile.controlAt(which);
            if (!"always".equals(w.visibility)) setLayer("menu".equals(w.visibility));
            overlay.setSelectedIndex(which);
        });
    }

    private void showToolsMenu() {
        String[] tools = zh
                ? new String[]{"选择控件", "磁吸对齐", "隐藏工具栏", "重置当前布局"}
                : new String[]{"Select control", "Snap to guides", "Hide toolbar", "Reset layout"};

        if (getContext() instanceof LayoutEditorActivity) {
            tools = new String[]{tools[0], tools[1], tools[2], tools[3],
                    zh ? "导入方案" : "Import profile", zh ? "导出方案" : "Export profile",
                    zh ? "分享方案" : "Share profile"};
        }

        choose(zh ? "布局工具" : "Layout tools", tools, snapEnabled ? 1 : -1, which -> {
            switch (which) {
                case 0:
                    showWidgetList();
                    break;
                case 1:
                    snapEnabled = !snapEnabled;
                    overlay.setSnapEnabled(snapEnabled);
                    break;
                case 2:
                    showTools(false);
                    break;
                case 3:
                    confirmReset();
                    break;
                case 4:
                case 5:
                case 6:
                    ((LayoutEditorActivity)getContext()).transfer(which - 4, store.active());
                    break;
            }
        });
    }

    void importProfile(JSONObject object) throws JSONException {
        if (store.profiles.size() >= ControlProfile.MAX_PROFILES ||
                object.getJSONArray("widgets").length() > ControlProfile.MAX_WIDGETS) {
            throw new JSONException("Profile limit");
        }

        ControlProfile.Profile profile = ControlProfile.Profile.fromJson(object);
        if (profile.widgets.isEmpty()) throw new JSONException("Empty layout");

        profile.id = java.util.UUID.randomUUID().toString();
        profile.preset = "custom";
        store.profiles.add(profile);
        selectProfile(profile);
    }

    private void selectProfile(ControlProfile.Profile profile) {
        store.activeProfileId = profile.id;
        profileBtn.setText(profile.name);
        overlay.setSelectedIndex(-1);
        overlay.setProfile(profile);
        undoStack.clear();
        redoStack.clear();
        pushUndoSnapshot();
        updateUndoButtons();
        refreshInspector();
    }

    private void showProfileChooser() {
        String[] names = new String[store.profiles.size()];
        int current = 0;

        for (int i = 0; i < store.profiles.size(); i++) {
            names[i] = store.profiles.get(i).name;
            if (store.profiles.get(i).id.equals(store.activeProfileId)) current = i;
        }

        choose(zh ? "切换布局方案" : "Select layout", names, current, which -> {
            if (store.activeProfileId.equals(store.profiles.get(which).id)) {
                return;
            }

            selectProfile(store.profiles.get(which));
        });
    }

    private String nextWidgetId(String prefix) {
        java.util.HashSet<String> ids = new java.util.HashSet<>();
        for (ControlProfile.Widget widget : store.active().widgets) ids.add(widget.id);

        int id = ids.size() + 1;
        while (ids.contains(prefix + id)) id++;

        return prefix + id;
    }

    private void showAddMenu() {
        String[] items = zh
                ? new String[]{"添加普通按键", "添加虚拟摇杆", "载入：经典二指", "载入：四指爪", "载入：滑切十字键"}
                : new String[]{"Add Action Button", "Add Virtual Joystick", "Load: Two-Finger",
                        "Load: Four-Finger", "Load: Swipe D-Pad"};
        choose(zh ? "添加控件或载入预设" : "Add control or load preset", items, -1, which -> {
            ControlProfile.Profile p = store.active();
            if (which < 2 && p.widgets.size() >= ControlProfile.MAX_WIDGETS) {
                Toast.makeText(getContext(), zh ? "控件数量已达上限"
                        : "Control limit reached", Toast.LENGTH_SHORT).show();
                return;
            }

            if (which == 0) {
                ControlProfile.Widget w = new ControlProfile.Widget();
                w.id = nextWidgetId("btn-");
                w.kind = "button";
                w.visibility = overlay.isEditMenuLayer() ? "menu" : "in_game";
                w.anchor = "center";
                w.x = 0f;
                w.y = 0f;
                w.width = 54f;
                w.height = 54f;
                w.shape = "circle";
                w.label = "C";
                w.binding = 'C';
                w.trigger = "hold";
                w.dragLook = !overlay.isEditMenuLayer();
                overlay.setSelectedIndex(-1);
                p.widgets.add(w);
                overlay.notifyWidgetsChanged();
                overlay.setSelectedIndex(p.widgets.size() - 1);
                pushUndoSnapshot();
            } else if (which == 1) {
                ControlProfile.Widget w = new ControlProfile.Widget();
                w.id = nextWidgetId("joy-");
                w.kind = "joystick";
                w.visibility = "in_game";
                w.anchor = "bottom_left";
                w.x = 24f;
                w.y = 24f;
                w.width = 130f;
                w.height = 130f;
                w.shape = "circle";
                w.label = zh ? "移动" : "Move";
                w.floating = true;
                w.sprintLock = true;
                overlay.setSelectedIndex(-1);
                p.widgets.add(w);
                setLayer(false);
                overlay.notifyWidgetsChanged();
                overlay.setSelectedIndex(p.widgets.size() - 1);
                pushUndoSnapshot();
            } else if (which >= 2) {
                String presetKind = which == 2 ? "two_finger" : (which == 3 ? "four_finger"
                        : "classic_dpad");
                ControlProfile.Profile fresh = ControlProfile.preset(presetKind, zh);
                p.widgets.clear();
                p.widgets.addAll(fresh.widgets);
                p.preset = presetKind;
                overlay.setSelectedIndex(-1);
                overlay.setProfile(p);
                pushUndoSnapshot();
                refreshInspector();
            }
        });
    }

    private void confirmReset() {
        confirm(zh ? "重置当前布局" : "Reset layout", zh ? "当前方案的所有控件将恢复预设位置和属性。"
                : "Restore the preset positions and properties of all controls in this layout.", zh
                ? "取消" : "Cancel", zh ? "重置" : "Reset", this::resetLayout);
    }

    private void resetLayout() {
        ControlProfile.Profile active = store.active();
        String kind = "custom".equals(active.preset) ? "two_finger" : active.preset;
        ControlProfile.Profile fresh = ControlProfile.preset(kind, zh);

        active.widgets.clear();
        active.widgets.addAll(fresh.widgets);
        active.settings = fresh.settings;
        active.input = fresh.input;
        overlay.setSelectedIndex(-1);
        overlay.setProfile(active);
        pushUndoSnapshot();
        refreshInspector();
    }

    private void pushUndoSnapshot() {
        try {
            String snap = store.active().toJson().toString();
            if (!undoStack.isEmpty() && snap.equals(undoStack.peek())) return;

            undoStack.push(snap);
            while (undoStack.size() > MAX_UNDO) undoStack.removeLast();

            redoStack.clear();
            updateUndoButtons();
        } catch (JSONException ignored) {}
    }

    private void undo() {
        if (undoStack.size() <= 1) return;

        redoStack.push(undoStack.pop());
        restoreActiveSnapshot(undoStack.peek());
        updateUndoButtons();
    }

    private void redo() {
        if (redoStack.isEmpty()) return;

        String snap = redoStack.pop();
        undoStack.push(snap);
        restoreActiveSnapshot(snap);
        updateUndoButtons();
    }

    private void restoreActiveSnapshot(String json) {
        try {
            ControlProfile.Profile restored = ControlProfile.Profile.fromJson(new JSONObject(json));
            String selectedId = inspected == null ? null : inspected.id;
            ControlProfile.Profile active = store.active();

            active.look = restored.look;
            active.settings = restored.settings;
            active.input = restored.input;
            active.preset = restored.preset;
            active.widgets.clear();
            active.widgets.addAll(restored.widgets);
            overlay.setSelectedIndex(-1);
            overlay.setProfile(active);

            for (int i = 0; i < active.controlCount(); i++) {
                ControlProfile.Widget widget = active.controlAt(i);
                if (widget.id.equals(selectedId) &&
                        widget.visibleIn(!overlay.isEditMenuLayer(), true)) {
                    overlay.setSelectedIndex(i);
                    break;
                }
            }

            refreshInspector();
        } catch (JSONException ignored) {}
    }

    private void updateUndoButtons() {
        undoBtn.setEnabled(undoStack.size() > 1);
        undoBtn.setAlpha(undoBtn.isEnabled() ? 1.0f : 0.45f);
        redoBtn.setEnabled(!redoStack.isEmpty());
        redoBtn.setAlpha(redoBtn.isEnabled() ? 1.0f : 0.45f);
    }

    private void updateInspectorDock() {
        if (inspector == null) return;

        boolean bottom = overlay.selectionUnderToolbar(dp(56), topBar.getWidth());
        LayoutParams bar = (LayoutParams) topBar.getLayoutParams();
        bar.gravity = Gravity.CENTER_HORIZONTAL | (bottom ? Gravity.BOTTOM : Gravity.TOP);
        int edge = Math.max(safeLeft, safeRight) + dp(12);
        bar.setMargins(edge, safeTop + dp(6), edge, safeBottom + dp(6));
        topBar.setLayoutParams(bar);

        LayoutParams params = (LayoutParams) inspector.getLayoutParams();
        int available = getWidth() - safeLeft - safeRight;
        if (available > 0) params.width = Math.min(dp(264), Math.max(1, (available - dp(24)) / 2));

        params.gravity = (overlay.selectedOnRight() ? Gravity.LEFT : Gravity.RIGHT)
                | (bottom ? Gravity.BOTTOM : Gravity.TOP);
        params.setMargins(safeLeft + dp(12), safeTop + dp(bottom ? 12 : 56),
                safeRight + dp(12), safeBottom + dp(bottom ? 56 : 12));
        inspector.setLayoutParams(params);
    }

    private void refreshInspector() {
        updateInspectorDock();
        int idx = overlay.getSelectedIndex();
        ControlProfile.Widget next = idx >= 0 && idx < store.active().controlCount()
                ? store.active().controlAt(idx) : null;

        if (inspected != next) {
            advanced = false;
            inspectorScrollY = 0;
            inspected = next;
        } else {
            inspectorScrollY = inspectorScroll.getScrollY();
        }

        if (toolsHidden || overlay.getMode() != ControlOverlayView.MODE_EDIT || next == null) {
            inspector.setVisibility(GONE);
            return;
        }

        renderInspector();
    }

    private void renderInspector() {
        final ControlProfile.Widget w = inspected;
        int idx = overlay.getSelectedIndex();
        inspector.setVisibility(VISIBLE);
        boolean settings = w == store.active().settings;
        boolean input = w == store.active().input;
        detailBtn.setVisibility(settings || input ? GONE : VISIBLE);
        inspectorTitle.setText(settings ? (zh ? "游戏设置" : "Game settings")
                : input ? (zh ? "输入" : "Keyboard")
                : w.isJoystick() ? (zh ? "虚拟摇杆" : "Joystick") : w.label);
        detailBtn.setText(advanced ? (zh ? "基础" : "Basic") : (zh ? "属性" : "Details"));
        styleBarButton(detailBtn, advanced, false);
        inspectorContent.removeAllViews();
        inspectorScroll.post(() -> inspectorScroll.scrollTo(0, inspectorScrollY));

        if (settings || input) {
            if (input) {
                addShapeControls(w);
                addQuickControls(w);
            } else {
                inspectorContent.addView(labelText(zh ? "常驻按钮，可拖动调整位置。"
                        : "Always visible. Drag to reposition.", 12, false));
                addNudgeControls();
            }

            Button reset = barButton(input ? (zh ? "恢复默认样式和位置" : "Reset style and position")
                    : (zh ? "恢复右上角位置" : "Restore top right"), false);
            reset.setOnClickListener(v -> {
                if (input) {
                    store.active().input = ControlProfile.inputButton(null);
                } else {
                    store.active().settings = ControlProfile.settingsButton(null);
                }

                overlay.notifyWidgetsChanged();
                pushUndoSnapshot();
                refreshInspector();
            });
            inspectorContent.addView(reset, fullRowLp());

            return;
        }

        if (!advanced) {
            addQuickControls(w);
            return;
        }

        if (!w.isJoystick()) {
            Button bindBtn = barButton((zh ? "键位: "
                    : "Key: ") + ControlProfile.bindingName(w.binding, zh), false);
            bindBtn.setOnClickListener(v -> showBindingPicker(w));
            inspectorContent.addView(bindBtn, fullRowLp());

            Button labelBtn = barButton((zh ? "文字: " : "Label: ") + w.label, false);
            labelBtn.setOnClickListener(v -> showLabelEditor(w));
            inspectorContent.addView(labelBtn, fullRowLp());
        }

        // Hitbox pad slider.
        addSliderRow(zh ? "隐形热区外扩" : "Hitbox Pad", Math.round(w.hitboxPad), 0, 24, " dp", value -> {
            w.hitboxPad = value;
            overlay.notifyWidgetsChanged();
        });

        if (w.isJoystick()) {
            addCheckBox(zh ? "浮动摇杆（左半屏随落点出现）" : "Floating joystick (left half)", w.floating,
                    checked -> {
                w.floating = checked;
                overlay.notifyWidgetsChanged();
                pushUndoSnapshot();
            });
            addCheckBox(zh ? "上推锁定疾跑" : "Push-up sprint lock", w.sprintLock, checked -> {
                w.sprintLock = checked;
                overlay.notifyWidgetsChanged();
                pushUndoSnapshot();
            });
            addSliderRow(zh ? "摇杆死区" : "Deadzone", Math.round(w.deadzone * 100f), 8, 45, "%",
                    value -> {
                w.deadzone = value / 100f;
                overlay.notifyWidgetsChanged();
            });
        } else {
            addShapeControls(w);
            LinearLayout trigRow = new LinearLayout(getContext());
            trigRow.setOrientation(LinearLayout.HORIZONTAL);
            trigRow.setPadding(0, dp(2), 0, dp(4));
            String[][] trigs = {{"hold", zh ? "按住" : "Hold"}, {"down", zh ? "点按" : "Tap"},
                    {"toggle", zh ? "切换" : "Toggle"}};

            for (String[] t : trigs) {
                Button tb = barButton(t[1], t[0].equals(w.trigger));
                tb.setOnClickListener(v -> {
                    w.trigger = t[0];
                    pushUndoSnapshot();
                    refreshInspector();
                });
                trigRow.addView(tb, weightLp());
            }

            inspectorContent.addView(trigRow);

            addCheckBox(zh ? "拖动此键同时转视角" : "Drag to look while holding", w.dragLook, checked -> {
                w.dragLook = checked;
                overlay.notifyWidgetsChanged();
                pushUndoSnapshot();
            });
            addCheckBox(zh ? "允许滑切（如十字键 WASD）" : "Allow swipe-through (D-Pad)", w.swipeThrough,
                    checked -> {
                w.swipeThrough = checked;
                pushUndoSnapshot();
            });

            LinearLayout visRow = new LinearLayout(getContext());
            visRow.setOrientation(LinearLayout.HORIZONTAL);
            visRow.setPadding(0, dp(4), 0, dp(4));
            String[][] vis = {{"in_game", zh ? "游戏内" : "Game"}, {"menu", zh ? "菜单" : "Menu"},
                    {"always", zh ? "始终" : "Always"}};

            for (String[] item : vis) {
                Button vb = barButton(item[1], item[0].equals(w.visibility));
                vb.setOnClickListener(v -> {
                    w.visibility = item[0];

                    if (!"always".equals(w.visibility) &&
                            "menu".equals(w.visibility) != overlay.isEditMenuLayer()) {
                        setLayer("menu".equals(w.visibility));
                        overlay.setSelectedIndex(idx);
                    }

                    overlay.notifyWidgetsChanged();
                    pushUndoSnapshot();
                    refreshInspector();
                });
                visRow.addView(vb, weightLp());
            }

            inspectorContent.addView(visRow);
        }

        // Duplicate / Delete actions.
        LinearLayout foot = new LinearLayout(getContext());
        foot.setOrientation(LinearLayout.HORIZONTAL);
        foot.setPadding(0, dp(8), 0, 0);
        Button dup = barButton(zh ? "复制" : "Duplicate", false);
        dup.setEnabled(store.active().widgets.size() < ControlProfile.MAX_WIDGETS);
        dup.setOnClickListener(v -> {
            ControlProfile.Profile p = store.active();
            if (p.widgets.size() < ControlProfile.MAX_WIDGETS) {
                ControlProfile.Widget copy = w.copy();
                copy.id = nextWidgetId("copy-");
                copy.x += 18f;
                copy.y += 18f;
                copy.clamp();
                p.widgets.add(copy);
                overlay.notifyWidgetsChanged();
                overlay.setSelectedIndex(p.widgets.size() - 1);
                pushUndoSnapshot();
            }
        });
        Button del = barButton(zh ? "删除" : "Delete", false);
        del.setTextColor(colors[11]);
        del.setOnClickListener(v -> {
            ControlProfile.Profile p = store.active();
            if (idx >= 0 && idx < p.widgets.size()) {
                p.widgets.remove(idx);
                overlay.setSelectedIndex(-1);
                overlay.notifyWidgetsChanged();
                pushUndoSnapshot();
                refreshInspector();
            }
        });
        foot.addView(dup, weightLp());
        foot.addView(del, weightLp());
        inspectorContent.addView(foot);
    }

    private void addShapeControls(ControlProfile.Widget w) {
        LinearLayout shapeRow = new LinearLayout(getContext());
        shapeRow.setOrientation(LinearLayout.HORIZONTAL);
        shapeRow.setPadding(0, dp(4), 0, dp(4));
        Button circleBtn = barButton(zh ? "圆形" : "Circle", w.isCircle());
        circleBtn.setOnClickListener(v -> {
            w.shape = "circle";
            float diameter = Math.min(w.width, w.height);
            overlay.resizeSelected(diameter, diameter);
            pushUndoSnapshot();
            refreshInspector();
        });
        Button roundBtn = barButton(zh ? "圆角" : "Rounded", !w.isCircle());
        roundBtn.setOnClickListener(v -> {
            w.shape = "rounded";
            overlay.notifyWidgetsChanged();
            pushUndoSnapshot();
            refreshInspector();
        });
        shapeRow.addView(circleBtn, weightLp());
        shapeRow.addView(roundBtn, weightLp());
        inspectorContent.addView(shapeRow);
    }

    private void addQuickControls(ControlProfile.Widget w) {
        int min = w.isJoystick() ? 84 : 32;
        boolean input = w == store.active().input;
        int max = input ? 80 : w.isJoystick() ? 220 : 160;

        if (input || w.isCircle()) {
            addSliderRow(zh ? "大小" : "Size", Math.round(w.width), min, max, " dp",
                    value -> overlay.resizeSelected(value, value));
        } else {
            addSliderRow(zh ? "宽度" : "Width", Math.round(w.width), min, max, " dp",
                    value -> overlay.resizeSelected(value, w.height));
            addSliderRow(zh ? "高度" : "Height", Math.round(w.height), min, max, " dp",
                    value -> overlay.resizeSelected(w.width, value));
        }

        addSliderRow(zh ? "不透明度" : "Opacity", Math.round(w.opacity * 100f), 15, 100, "%", value -> {
            w.opacity = value / 100f;
            overlay.invalidate();
        });
        addNudgeControls();
    }

    private void addNudgeControls() {
        LinearLayout nudgeRow = new LinearLayout(getContext());
        nudgeRow.setGravity(Gravity.CENTER_VERTICAL);
        addSmallBtn(nudgeRow, "←", zh ? "左移" : "Move left", () -> overlay.nudgeSelected(-1f, 0f));
        addSmallBtn(nudgeRow, "↑", zh ? "上移" : "Move up", () -> overlay.nudgeSelected(0f, -1f));
        addSmallBtn(nudgeRow, "↓", zh ? "下移" : "Move down", () -> overlay.nudgeSelected(0f, 1f));
        addSmallBtn(nudgeRow, "→", zh ? "右移" : "Move right", () -> overlay.nudgeSelected(1f, 0f));
        inspectorContent.addView(nudgeRow);
    }

    private void showBindingPicker(ControlProfile.Widget w) {
        int current = -1;
        String[] labels = new String[ControlProfile.BINDING_CHOICES.length];

        for (int i = 0; i < labels.length; i++) {
            labels[i] = ControlProfile.BINDING_CHOICES[i].display(zh);
            if (ControlProfile.BINDING_CHOICES[i].code == w.binding) current = i;
        }

        choose(zh ? "选择按键绑定" : "Choose key binding", labels, current, which -> {
            ControlProfile.BindingChoice choice = ControlProfile.BINDING_CHOICES[which];
            w.binding = choice.code;

            if (w.label == null || w.label.length() <= 3) {
                w.label = zh ? choice.shortName : choice.enLabel.split(" ")[0];
            }

            overlay.notifyWidgetsChanged();
            pushUndoSnapshot();
            refreshInspector();
        });
    }

    private void showLabelEditor(ControlProfile.Widget w) {
        EditorDialog dialog = new EditorDialog(zh ? "修改按钮文字" : "Button label");
        EditText edit = new EditText(getContext());
        GradientDrawable cursor = new GradientDrawable();

        cursor.setColor(colors[6]);
        cursor.setSize(dp(2), dp(16));
        edit.setTextCursorDrawable(cursor);
        edit.setSingleLine(true);
        edit.setFilters(new InputFilter[]{new InputFilter.LengthFilter(10)});
        edit.setText(w.label);
        edit.setSelection(edit.length());
        edit.setTextSize(14);
        edit.setTypeface(font);
        edit.setTextColor(colors[4]);
        edit.setHighlightColor(colors[8]);
        edit.setPadding(dp(10), 0, dp(10), 0);
        edit.setBackground(surface(colors[1], colors[3]));
        edit.setOnFocusChangeListener((v, focused) ->
                edit.setBackground(surface(colors[1], colors[focused ? 6 : 3])));
        dialog.body.addView(edit, new LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, dp(40)));
        Button ok = dialog.action(zh ? "确定" : "OK", false, () -> {
            w.label = edit.getText().toString().trim();
            overlay.invalidate();
            pushUndoSnapshot();
            refreshInspector();
        });
        ok.setEnabled(!edit.getText().toString().trim().isEmpty());
        edit.addTextChangedListener(new android.text.TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count,
                    int after) {}

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {
                ok.setEnabled(!s.toString().trim().isEmpty());
            }

            @Override
            public void afterTextChanged(android.text.Editable s) {}
        });
        showDialog(dialog);
    }

    private void confirm(String title, String message, String cancel, String accept,
            Runnable action) {
        EditorDialog dialog = new EditorDialog(title);
        dialog.body.addView(labelText(message, 14, false));
        dialog.cancel.setText(cancel);
        dialog.action(accept, true, action);
        showDialog(dialog);
    }

    private void choose(String title, String[] items, int selected, IntConsumer onPick) {
        EditorDialog dialog = new EditorDialog(title);
        if (items.length == 0) {
            dialog.body.addView(labelText(zh ? "请先添加控件" : "Add a control first", 14, false));
        }

        for (int i = 0; i < items.length; i++) {
            final int index = i;
            boolean active = i == selected;
            LinearLayout row = new LinearLayout(getContext());

            row.setGravity(Gravity.CENTER_VERTICAL);
            row.setPadding(dp(12), dp(4), dp(12), dp(4));
            row.setMinimumHeight(dp(48));
            row.setFocusable(true);
            row.setSelected(active);
            StateListDrawable states = new StateListDrawable();
            states.addState(new int[]{android.R.attr.state_pressed}, new ColorDrawable(colors[7]));
            states.addState(new int[]{android.R.attr.state_focused}, surface(colors[8], colors[6]));
            states.addState(new int[]{}, new ColorDrawable(colors[active ? 8 : 12]));
            row.setBackground(states);
            TextView text = labelText(items[i], 14, active);
            text.setTextColor(colors[active ? 9 : 4]);
            row.addView(text, new LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f));

            if (active) {
                TextView mark = labelText("✓", 16, true);
                mark.setTextColor(colors[9]);
                row.addView(mark);
            }

            row.setOnClickListener(v -> {
                dialog.dismiss();
                onPick.accept(index);
            });
            dialog.body.addView(row);

            if (active && i > 2) dialog.scroll.post(() -> dialog.scroll.scrollTo(0,
                    Math.max(0, row.getTop() - dialog.scroll.getHeight() / 2)));
        }

        showDialog(dialog);
    }

    private void showDialog(EditorDialog dialog) {
        dismissActiveDialog();

        Context context = getContext();
        if (context instanceof android.app.Activity) {
            android.app.Activity activity = (android.app.Activity) context;
            if (activity.isFinishing() || activity.isDestroyed()) return;
        }

        if (!isAttachedToWindow() || getWindowToken() == null) return;

        dialog.setOnDismissListener(d -> {
            if (activeDialog == dialog) activeDialog = null;
        });

        try {
            dialog.show();
            activeDialog = dialog;
        } catch (WindowManager.BadTokenException ignored) {
        }
    }

    private void dismissActiveDialog() {
        EditorDialog dialog = activeDialog;
        activeDialog = null;

        if (dialog != null && dialog.isShowing()) {
            try {
                dialog.dismiss();
            } catch (IllegalArgumentException ignored) {
            }
        }
    }

    @Override
    protected void onDetachedFromWindow() {
        dismissActiveDialog();
        super.onDetachedFromWindow();
    }

    // Both entry points use the same native counterpart to the launcher's FormDialog.
    private final class EditorDialog extends Dialog {
        final LinearLayout body;
        final LinearLayout footer;
        final ScrollView scroll;
        final Button cancel;

        EditorDialog(String title) {
            super(ControlEditorPanel.this.getContext(), android.R.style.Theme_Material_NoActionBar);
            Context context = ControlEditorPanel.this.getContext();
            setTitle(title);
            setCanceledOnTouchOutside(false);
            Window window = getWindow();
            window.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
            window.addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND);
            window.setDimAmount(0.46f);
            window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE
                    | WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN);
            window.getDecorView()
                    .setSystemUiVisibility(ControlEditorPanel.this.getWindowSystemUiVisibility());

            if (android.os.Build.VERSION.SDK_INT >= 30) {
                setOnShowListener(d -> {
                    android.view.WindowInsetsController controller = window.getInsetsController();
                    if (controller != null) {
                        controller.hide(WindowInsets.Type.systemBars());
                        controller.setSystemBarsBehavior(android.view.WindowInsetsController
                                .BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
                    }
                });
            }

            FrameLayout root = new FrameLayout(context);
            root.setPadding(dp(16), dp(12), dp(16), dp(12));
            LinearLayout form = new LinearLayout(context);
            form.setOrientation(LinearLayout.VERTICAL);
            form.setBackground(surface(colors[12], colors[2]));
            form.setElevation(dp(6));
            form.setPadding(dp(16), dp(12), dp(16), dp(14));
            TextView heading = labelText(title, 17, true);
            heading.setAccessibilityHeading(true);
            form.addView(heading);
            scroll = new ScrollView(context);
            scroll.setScrollbarFadingEnabled(false);
            body = new LinearLayout(context);
            body.setOrientation(LinearLayout.VERTICAL);
            scroll.addView(body);
            LinearLayout.LayoutParams content = new LinearLayout.LayoutParams(
                    LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT, 1f);
            content.setMargins(0, dp(12), 0, dp(14));
            form.addView(scroll, content);
            footer = new LinearLayout(context);
            footer.setGravity(Gravity.END | Gravity.CENTER_VERTICAL);
            cancel = barButton(zh ? "取消" : "Cancel", false);
            cancel.setOnClickListener(v -> cancel());
            footer.addView(cancel, toolbarItem());
            form.addView(footer);
            int width = Math.min(dp(384), Math.max(dp(200),
                    ControlEditorPanel.this.getWidth() - safeLeft - safeRight - dp(32)));
            root.addView(form, new LayoutParams(width, LayoutParams.WRAP_CONTENT, Gravity.CENTER));
            setContentView(root);
        }

        Button action(String label, boolean destructive, Runnable onAccept) {
            Button accept = barButton(label, false);
            if (destructive) {
                styleDanger(accept);
            } else {
                styleBarButton(accept, false, true);
            }

            accept.setOnClickListener(v -> {
                dismiss();
                onAccept.run();
            });
            LinearLayout.LayoutParams params = toolbarItem();
            params.leftMargin = dp(6);
            footer.addView(accept, params);

            return accept;
        }
    }

    private interface IntConsumer {
        void accept(int value);
    }

    private void addSliderRow(String title, int current, int min, int max, String unit,
            IntConsumer onChange) {
        LinearLayout row = new LinearLayout(getContext());
        row.setGravity(Gravity.CENTER_VERTICAL);
        TextView label = labelText(title, 12, false);
        TextView value = labelText(current + unit, 12, true);
        value.setGravity(Gravity.END);
        boolean inline = !advanced && getWidth() - safeLeft - safeRight >= dp(520)
                && getResources().getConfiguration().fontScale <= 1.15f;

        if (inline) {
            row.addView(label, new LinearLayout.LayoutParams(dp(56), LayoutParams.WRAP_CONTENT));
        } else {
            row.addView(label, new LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f));
            row.addView(value);
        }

        inspectorContent.addView(row);

        SeekBar bar = slider(title, min, max, current);
        bar.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override
            public void onProgressChanged(SeekBar seekBar, int progress,
                    boolean fromUser) {
                value.setText(progress + unit);

                if (fromUser) {
                    onChange.accept(progress);
                    if (!tracking) pushUndoSnapshot();
                }
            }

            private boolean tracking;

            @Override
            public void onStartTrackingTouch(SeekBar seekBar) {
                tracking = true;
            }

            @Override
            public void onStopTrackingTouch(SeekBar seekBar) {
                tracking = false;
                pushUndoSnapshot();
            }
        });

        if (inline) {
            row.addView(bar, new LinearLayout.LayoutParams(0, dp(48), 1f));
            row.addView(value, new LinearLayout.LayoutParams(dp(52), LayoutParams.WRAP_CONTENT));
        } else {
            inspectorContent.addView(bar, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, dp(48)));
        }
    }

    private void addCheckBox(String text, boolean checked, BoolConsumer onChange) {
        inspectorContent.addView(toggle(text, checked, onChange));
    }

    private void addSmallBtn(LinearLayout row, String label, String description, Runnable action) {
        Button b = barButton(label, false);
        b.setContentDescription(description + " 1 dp");
        b.setTextSize(17);
        b.setOnClickListener(v -> action.run());
        row.addView(b, weightLp());
    }

    private LinearLayout.LayoutParams fullRowLp() {
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(34));
        lp.topMargin = dp(4);
        return lp;
    }

    private LinearLayout.LayoutParams weightLp() {
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(0, dp(32), 1f);
        lp.setMarginEnd(dp(4));
        return lp;
    }

}

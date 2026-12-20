package dev.bamboo.game;

import android.animation.ValueAnimator;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.graphics.Color;
import android.graphics.Insets;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.LayerDrawable;
import android.graphics.drawable.StateListDrawable;
import android.os.Build;
import android.view.Display;
import android.view.Gravity;
import android.view.View;
import android.view.animation.DecelerateInterpolator;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.SeekBar;
import android.widget.TextView;
import android.widget.Toast;

import com.eurya0x13.bamboo.launcher.R;

import java.io.File;

/** The in-game counterpart to the launcher's navigation rail and grouped settings. */
final class GameSettingsPanel extends ControlSurface {
    private static final int MATCH = LayoutParams.MATCH_PARENT;
    private static final int WRAP = LayoutParams.WRAP_CONTENT;
    private static final int[] TITLES = {R.string.game_controls, R.string.game_display,
            R.string.game_tools};
    private static final int[] ICONS = {R.drawable.game_controls, R.drawable.game_display,
            R.drawable.game_tools};
    private final Button[] tabs = new Button[TITLES.length];
    private final LinearLayout[] pages = new LinearLayout[TITLES.length];
    private final TextView profileName;
    private final SensitivityRow horizontal, vertical;
    private ControlProfile.Profile profile;
    private final boolean reduceMotion;
    private final File controlsFile;
    private int currentPage = -1;
    private final ScrollView content;
    private final Context strings;
    private android.widget.PopupMenu activeMenu;

    GameSettingsPanel(Context strings, int[] appearance, ControlProfile.Profile profile,
            FrameRateHud.Options options, Runnable resume, Runnable edit, boolean reduceMotion,
            File controlsFile, java.util.function.Consumer<Tool> execute) {
        super(strings, "zh".equals(strings.getResources().getConfiguration().getLocales().get(0)
                .getLanguage()), appearance);
        this.strings = strings;
        this.reduceMotion = reduceMotion;
        this.controlsFile = controlsFile;
        setBackgroundColor(colors[0]);
        LinearLayout layout = column();
        addView(layout, MATCH, MATCH);
        LinearLayout header = row();
        header.setBackgroundColor(colors[1]);
        TextView title = settingText(strings.getString(R.string.game_settings_title), 16, true);
        icon(title, Color.luminance(colors[1]) < 0.3f
                ? R.drawable.bamboo_dark : R.drawable.bamboo_light, 23, null);
        header.addView(title, weighted());
        Button back = action(R.string.game_resume, resume);
        icon(back, R.drawable.game_back, 16, colors[4]);
        header.addView(back, WRAP, dp(30));
        layout.addView(header, MATCH, dp(40));
        layout.addView(divider(), MATCH, dp(1));

        LinearLayout body = new LinearLayout(strings);
        layout.addView(body, MATCH, MATCH);
        ScrollView rail = new ScrollView(strings);
        rail.setBackgroundColor(colors[1]);
        LinearLayout nav = column();
        rail.addView(nav, MATCH, WRAP);
        body.addView(rail, WRAP, MATCH);
        body.addView(divider(), dp(1), MATCH);
        content = new ScrollView(strings);

        // Short pages need the full viewport while their rows slide into place.
        content.setFillViewport(true);
        content.setClipToPadding(false);
        LinearLayout stack = column();
        stack.setClipChildren(false);
        content.addView(stack, MATCH, WRAP);
        body.addView(content, new LinearLayout.LayoutParams(0, MATCH, 1));
        setOnApplyWindowInsetsListener((v, insets) -> {
            Insets safe = StartupPanel.controlInsets(insets);
            setPadding(0, safe.top, 0, 0);
            header.setPadding(safe.left + dp(12), 0, safe.right + dp(12), 0);
            nav.setPadding(safe.left + dp(10), dp(12), dp(10), safe.bottom + dp(12));
            stack.setPadding(dp(12), dp(12), safe.right + dp(12), safe.bottom + dp(12));

            return insets;
        });

        for (int i = 0; i < TITLES.length; ++i) {
            final int index = i;
            Button tab = tabs[i] = action(TITLES[i], () -> select(index));
            tab.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
            tab.setPadding(dp(10), 0, dp(10), 0);
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(dp(128), dp(38));
            lp.bottomMargin = dp(4);
            nav.addView(tab, lp);
            pages[i] = column();
            stack.addView(pages[i], MATCH, WRAP);
        }

        LinearLayout controls = section(pages[0], R.string.game_layout, null);
        profileName = settingText("", 13, false);
        addRow(controls, R.string.game_current_layout, 0, profileName);
        Button customize = action(R.string.game_edit, edit);
        styleBarButton(customize, false, true);
        addRow(controls, R.string.game_edit_layout, R.string.game_layout_hint, customize);
        LinearLayout look = section(pages[0], R.string.game_look_speed, null);
        horizontal = new SensitivityRow(look, R.string.game_sensitivity_x, true);
        vertical = new SensitivityRow(look, R.string.game_sensitivity_y, false);
        updateProfile(profile);
        look.setMotionEventSplittingEnabled(false);
        addExternalInputs();
        addDisplayOptions(options);
        addTools(execute);
        select(0);
    }

    private final class SensitivityRow implements SeekBar.OnSeekBarChangeListener {
        private static final int MIN = 20, MAX = 300, STEP = 5;
        private final boolean xAxis;
        private final SeekBar bar;
        private final TextView value;
        private boolean tracking;
        private float saved;

        SensitivityRow(LinearLayout group, int title, boolean xAxis) {
            this.xAxis = xAxis;
            LinearLayout line = row();
            line.setPadding(dp(12), 0, dp(12), 0);
            String name = strings.getString(title);
            line.addView(settingText(name, 13, false), weighted());
            bar = slider(name, 0, (MAX - MIN) / STEP, 0);
            bar.setOnSeekBarChangeListener(this);
            line.addView(bar, new LinearLayout.LayoutParams(0, dp(48), 1.5f));
            value = settingText("", 13, true);
            value.setGravity(Gravity.END);
            value.setTextColor(colors[6]);
            line.addView(value, dp(52), WRAP);
            append(group, line);
        }

        void sync() {
            saved = read();
            int percent = Math.round(saved * 100);
            bar.setProgress(Math.round((percent - MIN) / (float) STEP));
            show(percent);
        }

        private void show(int percent) {
            String label = strings.getString(R.string.game_percent, percent);
            value.setText(label);
            if (Build.VERSION.SDK_INT >= 30) bar.setStateDescription(label);
        }

        private float read() {
            return xAxis ? profile.look.sensitivityX : profile.look.sensitivityY;
        }

        private void apply(float scale) {
            if (xAxis) {
                profile.look.sensitivityX = scale;
            } else {
                profile.look.sensitivityY = scale;
            }
        }

        @Override
        public void onProgressChanged(SeekBar bar, int progress, boolean fromUser) {
            if (!fromUser) return;

            int percent = MIN + STEP * progress;
            show(percent);
            apply(percent / 100f);
            if (!tracking) commit();
        }

        @Override
        public void onStartTrackingTouch(SeekBar bar) {
            tracking = true;
        }

        @Override
        public void onStopTrackingTouch(SeekBar bar) {
            tracking = false;
            commit();
        }

        void commit() {
            if (read() == saved) return;
            if (ControlProfile.saveSensitivity(controlsFile, profile, zh, xAxis)) {
                saved = read();
            } else {
                apply(saved);
                sync();
                Toast.makeText(strings, R.string.game_sensitivity_failed, Toast.LENGTH_SHORT)
                        .show();
            }
        }
    }

    void commitSensitivity() {
        horizontal.commit();
        vertical.commit();
    }

    private void addExternalInputs() {
        android.content.SharedPreferences prefs = strings.getSharedPreferences(ExternalInput.PREFS,
                Context.MODE_PRIVATE);
        LinearLayout group = section(pages[0], R.string.pad_title, null);
        Button configure = barButton(strings.getString(R.string.game_edit), false);

        configure.setOnClickListener(anchor -> {
            dismissActiveMenu();

            android.widget.PopupMenu menu = new android.widget.PopupMenu(strings, anchor);
            for (int physical : GameInputKeys.BUTTONS) {
                String name = android.view.KeyEvent.keyCodeToString(physical)
                        .replace("KEYCODE_", "").replace("BUTTON_", "");
                String pref = "button." + physical;
                int selected = prefs.getInt(pref, GameInputKeys.pad(physical));
                android.view.SubMenu choices = menu.getMenu().addSubMenu(
                        name + " · " + ControlProfile.bindingName(selected, zh));

                for (ControlProfile.BindingChoice binding : ControlProfile.BINDING_CHOICES) {
                    choices.add(binding.display(zh)).setCheckable(true)
                            .setChecked(binding.code == selected)
                            .setOnMenuItemClickListener(item -> {
                                prefs.edit().putInt(pref, binding.code).apply();
                                return true;
                            });
                }
            }

            menu.setOnDismissListener(m -> {
                if (activeMenu == menu) activeMenu = null;
            });
            activeMenu = menu;
            menu.show();
        });
        addRow(group, R.string.pad_buttons, R.string.pad_mapping, configure);
        addInputSlider(group, prefs, R.string.pad_deadzone, "deadzone", 18, 0, 50);
        addInputSlider(group, prefs, R.string.pad_speed, "speed", 100, 20, 300);
    }

    private void dismissActiveMenu() {
        android.widget.PopupMenu menu = activeMenu;
        activeMenu = null;

        if (menu != null) {
            try {
                menu.dismiss();
            } catch (IllegalArgumentException ignored) {
            }
        }
    }

    @Override
    protected void onDetachedFromWindow() {
        dismissActiveMenu();
        super.onDetachedFromWindow();
    }

    private void addInputSlider(LinearLayout group, android.content.SharedPreferences prefs,
            int title, String key, int initial, int min, int max) {
        int current = prefs.getInt(key, initial);
        LinearLayout line = row();
        line.setPadding(dp(12), 0, dp(12), 0);
        line.addView(settingText(strings.getString(title), 13, false), weighted());
        SeekBar bar = slider(strings.getString(title), min, max, current);
        line.addView(bar, new LinearLayout.LayoutParams(0, dp(48), 1.5f));
        TextView value = settingText(current + "%", 13, true);
        line.addView(value, dp(52), WRAP);
        bar.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            public void onStartTrackingTouch(SeekBar seek) {}

            public void onStopTrackingTouch(SeekBar seek) {}

            public void onProgressChanged(SeekBar seek, int v, boolean user) {
                value.setText(v + "%");
                if (user) prefs.edit().putInt(key, v).apply();
            }
        });
        append(group, line);
    }

    enum Tool {
        SCREENSHOT(R.string.game_screenshot, 291), HUD(R.string.game_hud, 290),
        DEBUG(R.string.game_debug_tool, 292), CAMERA(R.string.game_camera, 294),
        LOG(R.string.game_log_tail, 0), HELP(R.string.game_help_command, "/help"),
        TIME(R.string.game_time_command, "/time query daytime"), LIST(R.string.game_list_command,
                "/list");

        final int title, key;
        final String draft;
        Tool(int title, int key) {
            this.title = title;
            this.key = key;
            draft = null;
        }
        Tool(int title, String draft) {
            this.title = title;
            this.draft = draft;
            key = 0;
        }
    }

    private void addTools(java.util.function.Consumer<Tool> execute) {
        LinearLayout keys = section(pages[2], R.string.game_shortcuts, null);
        LinearLayout commands = section(pages[2], R.string.game_commands, null);

        for (Tool tool : Tool.values()) {
            boolean command = tool.draft != null;
            addRow(command ? commands : keys, tool.title, 0, action(command ? R.string.game_fill
                    : R.string.game_run, () -> execute.accept(tool)));
        }

        LinearLayout tools = section(pages[2], R.string.game_device_info, null);
        String model = Build.MODEL;
        String system = "Android " + Build.VERSION.RELEASE + " - " + Build.SUPPORTED_ABIS[0];
        TextView screen = settingText("", 13, false);

        addRow(tools, R.string.game_device, 0, settingText(model, 13, false));
        addRow(tools, R.string.game_system, 0, settingText(system, 13, false));
        addRow(tools, R.string.game_screen, 0, screen);
        pages[2].addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> {
            Display display = getDisplay();
            if (display == null) return;

            String info = strings.getString(R.string.game_screen_mode, getWidth(), getHeight(),
                    Math.round(display.getRefreshRate()));
            if (!info.contentEquals(screen.getText())) screen.setText(info);
        });
        addRow(tools, R.string.game_copy_info, 0, action(R.string.game_copy, () -> {
            ClipboardManager clipboard = strings.getSystemService(ClipboardManager.class);
            String info = model + "\n" + system + "\n" + screen.getText();
            clipboard.setPrimaryClip(ClipData.newPlainText(strings.getString(
                    R.string.game_device_info), info));

            if (Build.VERSION.SDK_INT < 33) {
                Toast.makeText(strings, R.string.game_copied, Toast.LENGTH_SHORT).show();
            }
        }));
    }

    private void addDisplayOptions(FrameRateHud.Options options) {
        LinearLayout display = section(pages[1], R.string.game_display, null);
        TextView count = settingText("", 12, false);
        count.setTextColor(colors[5]);
        LinearLayout metrics = section(pages[1], R.string.game_metrics, count);
        FrameRateHud.Metric[] items = FrameRateHud.Metric.values();
        CheckBox[] choices = new CheckBox[items.length];
        Runnable refresh = () -> {
            int size = Integer.bitCount(options.mask);
            count.setText(strings.getString(R.string.game_metric_count, size, items.length));

            for (CheckBox choice : choices) {
                boolean enabled = options.enabled && (size > 1 || !choice.isChecked());
                choice.setEnabled(enabled);
                choice.setAlpha(enabled ? 1f : 0.55f);
            }
        };

        display.addView(settingSwitch(R.string.game_performance, options.enabled, enabled -> {
            options.enabled = enabled;
            options.save();
            refresh.run();
        }));
        LinearLayout line = null;
        for (int i = 0; i < items.length; i++) {
            FrameRateHud.Metric item = items[i];
            if (i % 2 == 0) {
                line = row();
                append(metrics, line);
            } else {
                line.addView(divider(), dp(1), dp(26));
            }

            choices[i] = settingSwitch(item.title, options.includes(item), enabled -> {
                options.mask = enabled ? options.mask | item.bit : options.mask & ~item.bit;
                options.save();
                refresh.run();
            });
            line.addView(choices[i], weighted());
        }

        refresh.run();
    }

    private TextView settingText(String text, float size, boolean bold) {
        TextView label = labelText(text, size, bold);
        label.setIncludeFontPadding(false);
        label.setPadding(0, 0, 0, 0);
        return label;
    }

    private CheckBox settingSwitch(int label, boolean checked, BoolConsumer onChange) {
        CheckBox control = toggle(strings.getString(label), checked, onChange, !reduceMotion);
        control.setTextSize(13);
        control.setIncludeFontPadding(false);
        control.setPadding(dp(12), dp(4), dp(12), dp(4));

        return control;
    }

    void updateProfile(ControlProfile.Profile profile) {
        this.profile = profile;
        profileName.setText(profile.name);
        horizontal.sync();
        vertical.sync();
    }

    void enter(View target, int direction) {
        target.animate().cancel();
        boolean animate = !reduceMotion && ValueAnimator.areAnimatorsEnabled();
        target.setAlpha(animate ? 0.6f : 1f);
        target.setTranslationX(animate ? direction * dp(12) : 0);
        target.setTranslationY(0);

        if (animate) target.animate().alpha(1f).translationX(0).setDuration(160)
                .setInterpolator(new DecelerateInterpolator()).start();
    }

    private void select(int index) {
        if (index == currentPage) return;

        int previous = currentPage;
        currentPage = index;
        if (previous >= 0) pages[previous].animate().cancel();
        for (int i = 0; i < tabs.length; ++i) {
            boolean selected = index == i;
            Button tab = tabs[i];
            int foreground = colors[selected ? 9 : 4];

            tab.setSelected(selected);
            tab.setTextColor(foreground);
            tab.setTypeface(font, selected ? Typeface.BOLD : Typeface.NORMAL);
            icon(tab, ICONS[i], 17, foreground);
            StateListDrawable background = new StateListDrawable();
            background.addState(new int[]{android.R.attr.state_pressed},
                    new ColorDrawable(colors[7]));
            background.addState(new int[]{android.R.attr.state_focused}, surface(colors[8],
                    colors[6]));
            LayerDrawable active = new LayerDrawable(new Drawable[]{
                    new ColorDrawable(colors[8]), new ColorDrawable(colors[6])});
            active.setLayerWidth(1, dp(2));
            active.setLayerGravity(1, Gravity.START | Gravity.FILL_VERTICAL);
            background.addState(new int[]{},
                    selected ? active : new ColorDrawable(Color.TRANSPARENT));
            tab.setBackground(background);
            pages[i].setVisibility(selected ? VISIBLE : GONE);
        }

        content.scrollTo(0, 0);
        View page = pages[index];
        if (previous >= 0 && !reduceMotion && ValueAnimator.areAnimatorsEnabled()) {
            page.setAlpha(0.6f);
            page.setTranslationY(index > previous ? dp(24) : -dp(24));
            page.animate().translationY(0).alpha(1f).setDuration(220)
                    .setInterpolator(new DecelerateInterpolator()).start();
        } else {
            page.setAlpha(1f);
            page.setTranslationY(0);
        }
    }

    private void icon(TextView label, int id, int size, Integer color) {
        Drawable icon = strings.getDrawable(id).mutate();
        if (color != null) icon.setTint(color);

        icon.setBounds(0, 0, dp(size), dp(size));
        label.setCompoundDrawablesRelative(icon, null, null, null);
        label.setCompoundDrawablePadding(dp(8));
    }

    private Button action(int title, Runnable task) {
        Button button = barButton(strings.getString(title), false);
        button.setMinWidth(dp(92));
        button.setOnClickListener(v -> task.run());
        return button;
    }

    private LinearLayout section(LinearLayout page, int title, TextView extra) {
        LinearLayout heading = row();
        heading.setPadding(0, page.getChildCount() == 0 ? 0 : dp(12), 0, dp(8));
        TextView text = settingText(strings.getString(title), 15, true);
        heading.addView(text, weighted());
        if (extra != null) heading.addView(extra);

        page.addView(heading);
        LinearLayout group = column();
        group.setBackground(surface(colors[1], colors[2]));
        page.addView(group, MATCH, WRAP);

        return group;
    }

    private void addRow(LinearLayout group, int title, int hint, View value) {
        LinearLayout line = row();
        line.setMinimumHeight(dp(44));
        line.setPadding(dp(12), dp(6), dp(12), dp(6));
        LinearLayout labels = column();
        labels.setPadding(0, 0, dp(12), 0);
        TextView text = settingText(strings.getString(title), 13, false);
        labels.addView(text);

        if (hint != 0) {
            TextView detail = settingText(strings.getString(hint), 11, false);
            detail.setPadding(0, dp(2), 0, 0);
            detail.setTextColor(colors[5]);
            labels.addView(detail);
        }

        line.addView(labels, weighted());
        line.addView(value, WRAP, value instanceof Button ? dp(32) : WRAP);
        append(group, line);
    }

    private void append(LinearLayout group, View line) {
        if (group.getChildCount() > 0) group.addView(divider(), MATCH, dp(1));
        group.addView(line, MATCH, WRAP);
    }

    private View divider() {
        View line = new View(strings);
        line.setBackgroundColor(colors[2]);
        return line;
    }

    private LinearLayout.LayoutParams weighted() {
        return new LinearLayout.LayoutParams(0, WRAP, 1);
    }

    private LinearLayout row() {
        LinearLayout line = new LinearLayout(strings);
        line.setGravity(Gravity.CENTER_VERTICAL);
        return line;
    }

    private LinearLayout column() {
        LinearLayout column = new LinearLayout(strings);
        column.setOrientation(LinearLayout.VERTICAL);
        return column;
    }
}

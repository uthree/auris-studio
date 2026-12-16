package org.auris.studio;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Context;
import android.content.Intent;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.SeekBar;
import android.widget.TextView;
import java.io.File;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.file.Files;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import org.json.JSONArray;
import org.json.JSONObject;

public final class StudioActivity extends Activity {
    private static final int BACKGROUND = 0xff11151d;
    private static final int SURFACE = 0xff242c3a;
    private static final int DARK_KEY = 0xff1b222e;
    private static final int TEXT = 0xffeef3f8;
    private static final int MUTED = 0xff9daec4;
    private static final int ACCENT = 0xff80e2c3;
    private static final int PLAYHEAD = 0xff416479;
    private static final int ROWS = 12;
    // The session's fader range, in decibels.
    private static final int MIN_VOLUME = -60;
    private static final int MAX_VOLUME = 12;
    private static final int COLUMNS = 8;
    private static final int PAGES_PER_BAR = 2;
    private static final int EXPORT_WAVE = 41;
    private static final int EXPORT_PROJECT = 42;

    // Serializes lifecycle writes and keeps the native session on one owner thread.
    private static final ExecutorService SESSION = Executors.newSingleThreadExecutor();

    static {
        System.loadLibrary("auris_mobile");
    }

    private static native String openEditor(Context application, String cache, String files);
    private static native String edit(String action, int step, int pitch, String text);

    private final Handler handler = new Handler(Looper.getMainLooper());
    private final TextView[][] cells = new TextView[ROWS][COLUMNS];
    private final TextView[] columns = new TextView[COLUMNS];
    private final TextView[] keys = new TextView[ROWS];
    private final LinearLayout[] lines = new LinearLayout[ROWS];
    // The rows the native editor lists for the selected track, from the top of the roll down.
    private final int[] rowPitches = new int[ROWS];
    private final String[] rowLabels = new String[ROWS];
    private final boolean[] rowDark = new boolean[ROWS];
    private int rowCount;
    private boolean[][] notes = new boolean[ROWS][COLUMNS * PAGES_PER_BAR];
    private JSONArray tracks = new JSONArray();
    private int track;
    private boolean canAddTrack;
    private Button trackButton;
    private Button sound;
    private Button mix;
    private JSONArray effects = new JSONArray();
    private boolean canAddEffect;
    private Button play;
    private Button undo;
    private Button redo;
    private Button save;
    private Button export;
    private Button early;
    private Button late;
    private Button tempo;
    private Button previousBar;
    private Button nextBar;
    private Button addBar;
    private TextView barLabel;
    private TextView status;
    private boolean ready;
    private boolean playing;
    private boolean canAddBar;
    private int bars = 1;
    private int bpm = 120;
    private int restoredPage;
    private int restoredTrack;
    private int page;
    private int displayedPage = -1;
    private int playhead = -1;
    private AudioManager audio;
    private AudioFocusRequest focus;

    private final Runnable poll = new Runnable() {
        @Override
        public void run() {
            if (playing) {
                command("state", 0, 0, null);
            }
        }
    };

    @Override
    public void onCreate(Bundle state) {
        super.onCreate(state);
        if (state != null) {
            restoredPage = state.getInt("page");
            restoredTrack = state.getInt("track");
        }
        getWindow().setStatusBarColor(BACKGROUND);
        getWindow().setNavigationBarColor(BACKGROUND);
        audio = getSystemService(AudioManager.class);
        focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(new AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                .build())
            .setOnAudioFocusChangeListener(change -> {
                if (change < 0 && playing) {
                    stopPlayback("stop");
                }
            }, handler)
            .build();
        buildInterface();
        SESSION.execute(() -> {
            try {
                JSONObject initial = new JSONObject(openEditor(
                    getApplicationContext(), getCacheDir().getAbsolutePath(),
                    getFilesDir().getAbsolutePath()));
                runOnUiThread(() -> apply(initial, null));
            } catch (Exception error) {
                showError(error);
            }
        });
    }

    private void buildInterface() {
        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.setBackgroundColor(BACKGROUND);
        LinearLayout layout = new LinearLayout(this);
        layout.setOrientation(LinearLayout.VERTICAL);
        layout.setPadding(dp(16), dp(10), dp(16), dp(12));
        scroll.addView(layout);
        setContentView(scroll);

        LinearLayout heading = row(layout, 0);
        heading.setGravity(Gravity.CENTER_VERTICAL);
        TextView title = label("Sketch", 27, TEXT);
        title.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        heading.addView(title, new LinearLayout.LayoutParams(0, -2, 3));
        tempo = button(heading, "120 BPM", this::chooseTempo);

        LinearLayout tracking = row(layout, 6);
        trackButton = button(tracking, "Track", this::chooseTrack);
        sound = button(tracking, "Sound", () -> command("instruments", 0, 0, null));
        mix = button(tracking, "Mix", this::showMixer);
        LinearLayout.LayoutParams narrow = columnParams(42);
        narrow.width = dp(64);
        narrow.weight = 0;
        mix.setLayoutParams(narrow);

        LinearLayout actions = row(layout, 8);
        play = button(actions, "Play", this::togglePlayback);
        undo = button(actions, "Undo", () -> command("undo", 0, 0, null));
        redo = button(actions, "Redo", () -> command("redo", 0, 0, null));
        save = button(actions, "Save", () -> command("save", 0, 0, "Sketch saved"));
        export = button(actions, "Export", this::chooseExport);

        LinearLayout navigation = row(layout, 6);
        navigation.setGravity(Gravity.CENTER_VERTICAL);
        previousBar = button(navigation, "Prev", () -> setPage((page / PAGES_PER_BAR - 1) * PAGES_PER_BAR));
        barLabel = label("", 13, TEXT);
        barLabel.setGravity(Gravity.CENTER);
        navigation.addView(barLabel, new LinearLayout.LayoutParams(0, -2, 2));
        nextBar = button(navigation, "Next", () -> setPage((page / PAGES_PER_BAR + 1) * PAGES_PER_BAR));
        addBar = button(navigation, "+ Bar", () -> command("add_bar", 0, 0, null));

        LinearLayout pages = row(layout, 4);
        early = button(pages, "Beats 1–2", () -> setPage(page / PAGES_PER_BAR * PAGES_PER_BAR));
        late = button(pages, "Beats 3–4", () -> setPage(page / PAGES_PER_BAR * PAGES_PER_BAR + 1));
        early.setLayoutParams(columnParams(34));
        late.setLayoutParams(columnParams(34));

        LinearLayout header = row(layout, 6);
        TextView piano = label("Note", 12, MUTED);
        header.addView(piano, new LinearLayout.LayoutParams(dp(72), dp(24)));
        for (int col = 0; col < COLUMNS; col++) {
            columns[col] = label("", 12, MUTED);
            columns[col].setGravity(Gravity.CENTER);
            header.addView(columns[col], columnParams(24));
        }

        for (int r = 0; r < ROWS; r++) {
            LinearLayout line = row(layout, 0);
            TextView key = label("", 12, TEXT);
            key.setGravity(Gravity.CENTER_VERTICAL);
            key.setSingleLine(true);
            key.setEllipsize(android.text.TextUtils.TruncateAt.END);
            line.addView(key, new LinearLayout.LayoutParams(dp(72), dp(29)));
            for (int col = 0; col < COLUMNS; col++) {
                int index = r;
                int column = col;
                TextView cell = new TextView(this);
                cell.setFocusable(true);
                cell.setOnClickListener(view -> {
                    if (ready && index < rowCount) {
                        command("toggle", page * COLUMNS + column, rowPitches[index], null);
                    }
                });
                line.addView(cell, columnParams(27));
                cells[r][col] = cell;
            }
            keys[r] = key;
            lines[r] = line;
            line.setVisibility(View.GONE);
        }

        status = label("Opening sketch…", 13, MUTED);
        status.setPadding(0, dp(10), 0, 0);
        layout.addView(status);
        setPage(page);
        enableControls(false, false);
    }

    private LinearLayout row(LinearLayout parent, int top) {
        LinearLayout row = new LinearLayout(this);
        row.setBaselineAligned(false);
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(-1, -2);
        params.topMargin = dp(top);
        parent.addView(row, params);
        return row;
    }

    private TextView label(String value, int size, int color) {
        TextView label = new TextView(this);
        label.setText(value);
        label.setTextSize(size);
        label.setTextColor(color);
        return label;
    }

    private LinearLayout.LayoutParams columnParams(int height) {
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(0, dp(height), 1);
        params.setMargins(dp(2), dp(1), dp(2), dp(1));
        return params;
    }

    private Button button(LinearLayout row, String label, Runnable action) {
        Button button = new Button(this);
        button.setText(label);
        button.setAllCaps(false);
        button.setTextSize(12);
        button.setMinWidth(0);
        button.setPadding(0, 0, 0, 0);
        button.setOnClickListener(view -> action.run());
        row.addView(button, columnParams(42));
        return button;
    }

    private void color(TextView view, int fill, int foreground) {
        if (Integer.valueOf(fill).equals(view.getTag())) {
            return;
        }
        GradientDrawable shape = new GradientDrawable();
        shape.setCornerRadius(dp(6));
        shape.setColor(fill);
        view.setBackground(shape);
        view.setTextColor(foreground);
        view.setTag(fill);
    }

    private void setPage(int selected) {
        page = Math.max(0, Math.min(selected, bars * PAGES_PER_BAR - 1));
        int bar = page / PAGES_PER_BAR + 1;
        boolean firstHalf = page % PAGES_PER_BAR == 0;
        color(early, firstHalf ? ACCENT : SURFACE, firstHalf ? BACKGROUND : TEXT);
        color(late, firstHalf ? SURFACE : ACCENT, firstHalf ? TEXT : BACKGROUND);
        early.setSelected(firstHalf);
        late.setSelected(!firstHalf);
        String label = "Bar " + bar + " / " + bars;
        if (!label.contentEquals(barLabel.getText())) {
            barLabel.setText(label);
        }
        setEnabled(previousBar, ready && bar > 1);
        setEnabled(nextBar, ready && bar < bars);
        setEnabled(addBar, ready && canAddBar);
        if (displayedPage != page) {
            displayedPage = page;
            for (int col = 0; col < COLUMNS; col++) {
                int step = page * COLUMNS + col;
                int beat = step / 4 % 4 + 1;
                columns[col].setText(col % 4 == 0 ? String.valueOf(beat) : "·");
            }
            describeCells();
        }
        paintRoll();
    }

    private void describeCells() {
        for (int r = 0; r < rowCount; r++) {
            for (int col = 0; col < COLUMNS; col++) {
                cells[r][col].setContentDescription(
                    rowLabels[r] + ", step " + (page * COLUMNS + col + 1));
            }
        }
    }

    private void paintRoll() {
        for (int r = 0; r < rowCount; r++) {
            boolean sharp = rowDark[r];
            for (int col = 0; col < COLUMNS; col++) {
                int step = page * COLUMNS + col;
                boolean enabled = notes[r][step];
                TextView cell = cells[r][col];
                cell.setSelected(enabled);
                cell.setEnabled(ready);
                int empty = sharp ? DARK_KEY : SURFACE;
                int background = step == playhead ? PLAYHEAD : empty;
                color(cell, enabled ? ACCENT : background, TEXT);
            }
        }
        for (int col = 0; col < COLUMNS; col++) {
            columns[col].setTextColor(page * COLUMNS + col == playhead ? ACCENT : MUTED);
        }
    }

    private void enableControls(boolean canUndo, boolean canRedo) {
        setEnabled(play, ready);
        setEnabled(undo, canUndo);
        setEnabled(redo, canRedo);
        setEnabled(save, ready);
        setEnabled(export, ready);
        color(play, ACCENT, BACKGROUND);
        setEnabled(tempo, ready);
        setEnabled(early, ready);
        setEnabled(late, ready);
        setEnabled(trackButton, ready);
        setEnabled(sound, ready);
        setEnabled(mix, ready);
        for (Button secondary : new Button[] {
            undo, redo, save, export, tempo, previousBar, nextBar, addBar, trackButton, sound, mix
        }) {
            color(secondary, SURFACE, TEXT);
        }
    }

    private void setEnabled(Button button, boolean enabled) {
        button.setEnabled(enabled);
        button.setAlpha(enabled ? 1 : 0.43f);
    }

    private int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    private void togglePlayback() {
        if (playing) {
            stopPlayback("stop");
            return;
        }
        if (audio.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
            status.setText("Audio focus unavailable");
            return;
        }
        playing = true;
        play.setText("Stop");
        command("play", 0, 0, null);
    }

    private void stopPlayback(String action) {
        playing = false;
        handler.removeCallbacks(poll);
        audio.abandonAudioFocusRequest(focus);
        play.setText("Play");
        command(action, 0, 0, null);
    }

    private void command(String action, int step, int pitch, String confirmation) {
        command(action, step, pitch, "", confirmation);
    }

    private void command(String action, int step, int pitch, String text, String confirmation) {
        SESSION.execute(() -> {
            try {
                JSONObject snapshot = new JSONObject(edit(action, step, pitch, text));
                runOnUiThread(() -> {
                    if (isDestroyed()) {
                        return;
                    }
                    if (action.equals("play") && snapshot.has("error")) {
                        stopPlayback("stop");
                    }
                    if (action.equals("add_bar") && !snapshot.has("error")) {
                        page = (snapshot.optInt("bars", bars) - 1) * PAGES_PER_BAR;
                    }
                    apply(snapshot, confirmation);
                    if (action.equals("instruments") && !snapshot.has("error")) {
                        chooseSound(snapshot.optJSONArray("instruments"));
                    }
                    if (action.equals("effects") && !snapshot.has("error")) {
                        chooseEffect(snapshot.optJSONArray("choices"));
                    }
                    if (playing && (action.equals("play") || action.equals("state"))) {
                        handler.removeCallbacks(poll);
                        handler.postDelayed(poll, 75);
                    }
                });
            } catch (Exception error) {
                showError(error);
            }
        });
    }

    private void apply(JSONObject snapshot, String confirmation) {
        if (isDestroyed()) {
            return;
        }
        JSONArray active = snapshot.optJSONArray("notes");
        if (active != null) {
            int snapshotBars = snapshot.optInt("bars", 1);
            if (snapshotBars != bars) {
                bars = snapshotBars;
                notes = new boolean[ROWS][bars * PAGES_PER_BAR * COLUMNS];
            }
            if (!ready) {
                // The first layout may have clamped the page before the saved length arrived.
                page = restoredPage;
                if (restoredTrack > 0) {
                    command("select", restoredTrack, 0, null);
                }
            }
            ready = true;
            applyTracks(snapshot);
            canAddBar = snapshot.optBoolean("add_bar");
            bpm = snapshot.optInt("bpm", bpm);
            String tempoText = bpm + " BPM";
            if (!tempoText.contentEquals(tempo.getText())) {
                tempo.setText(tempoText);
            }
            for (boolean[] row : notes) {
                java.util.Arrays.fill(row, false);
            }
            for (int i = 0; i < active.length(); i++) {
                JSONArray note = active.optJSONArray(i);
                int step = note.optInt(0, -1);
                int r = rowOf(note.optInt(1, -1));
                if (r >= 0 && step >= 0 && step < notes[r].length) {
                    notes[r][step] = true;
                }
            }
            playhead = playing ? snapshot.optInt("step", -1) : -1;
            setPage(page);
            enableControls(snapshot.optBoolean("undo"), snapshot.optBoolean("redo"));
        }
        if (snapshot.has("error")) {
            status.setText(snapshot.optString("error"));
        } else if (confirmation != null) {
            status.setText(confirmation);
        } else if (active != null && !playing) {
            status.setText(snapshot.optBoolean("dirty") ? "Unsaved changes" : "Tap a cell to add or remove a note");
        }
    }

    private void applyTracks(JSONObject snapshot) {
        tracks = snapshot.optJSONArray("tracks");
        if (tracks == null) {
            tracks = new JSONArray();
        }
        track = snapshot.optInt("track", 0);
        canAddTrack = snapshot.optBoolean("add_track");
        effects = snapshot.optJSONArray("effects");
        if (effects == null) {
            effects = new JSONArray();
        }
        canAddEffect = snapshot.optBoolean("add_effect");
        JSONObject selected = tracks.optJSONObject(track);
        String trackText = "Track " + (track + 1) + " / " + tracks.length()
            + (selected == null ? "" : " · " + selected.optString("name"));
        if (!trackText.contentEquals(trackButton.getText())) {
            trackButton.setText(trackText);
        }
        String soundText = selected == null ? "Sound" : selected.optString("instrument");
        if (!soundText.contentEquals(sound.getText())) {
            sound.setText(soundText);
        }

        JSONArray rows = snapshot.optJSONArray("rows");
        int count = rows == null ? 0 : Math.min(rows.length(), ROWS);
        boolean changed = count != rowCount;
        for (int r = 0; r < count; r++) {
            JSONArray row = rows.optJSONArray(r);
            int pitch = row.optInt(0, -1);
            String name = row.optString(1);
            boolean dark = row.optBoolean(2);
            if (pitch != rowPitches[r] || !name.equals(rowLabels[r]) || dark != rowDark[r]) {
                rowPitches[r] = pitch;
                rowLabels[r] = name;
                rowDark[r] = dark;
                keys[r].setText(name);
                changed = true;
            }
        }
        rowCount = count;
        if (changed) {
            for (int r = 0; r < ROWS; r++) {
                lines[r].setVisibility(r < rowCount ? View.VISIBLE : View.GONE);
            }
            describeCells();
        }
    }

    private int rowOf(int pitch) {
        for (int r = 0; r < rowCount; r++) {
            if (rowPitches[r] == pitch) {
                return r;
            }
        }
        return -1;
    }

    private void chooseTrack() {
        java.util.List<String> items = new java.util.ArrayList<>();
        for (int i = 0; i < tracks.length(); i++) {
            JSONObject entry = tracks.optJSONObject(i);
            String flags = (entry.optBoolean("mute") ? "  [M]" : "")
                + (entry.optBoolean("solo") ? "  [S]" : "");
            items.add((i == track ? "● " : "    ") + (i + 1) + ". " + entry.optString("name")
                + " — " + entry.optString("instrument") + flags);
        }
        int listed = items.size();
        if (canAddTrack) {
            items.add("+ Instrument track");
            items.add("+ Drum track");
        }
        if (tracks.length() > 1) {
            items.add("Delete this track");
        }
        new AlertDialog.Builder(this).setTitle("Tracks")
            .setItems(items.toArray(new String[0]), (dialog, index) -> {
                if (index < listed) {
                    command("select", index, 0, null);
                } else if (canAddTrack && index == listed) {
                    command("add_track", 0, 0, "Instrument track added");
                } else if (canAddTrack && index == listed + 1) {
                    command("add_track", 1, 0, "Drum track added");
                } else {
                    confirmDelete();
                }
            }).show();
    }

    private void confirmDelete() {
        JSONObject selected = tracks.optJSONObject(track);
        String name = selected == null ? "this track" : selected.optString("name");
        new AlertDialog.Builder(this)
            .setTitle("Delete " + name + "?")
            .setMessage("Undo brings it back.")
            .setNegativeButton("Cancel", null)
            .setPositiveButton("Delete", (dialog, which) ->
                command("remove_track", 0, 0, "Track deleted"))
            .show();
    }

    private void chooseSound(JSONArray choices) {
        if (choices == null || choices.length() == 0) {
            return;
        }
        JSONObject selected = tracks.optJSONObject(track);
        String current = selected == null ? "" : selected.optString("instrument");
        String[] ids = new String[choices.length()];
        String[] names = new String[choices.length()];
        int checked = -1;
        for (int i = 0; i < choices.length(); i++) {
            JSONArray choice = choices.optJSONArray(i);
            ids[i] = choice.optString(0);
            names[i] = choice.optString(1);
            if (names[i].equals(current)) {
                checked = i;
            }
        }
        new AlertDialog.Builder(this).setTitle("Sound")
            .setSingleChoiceItems(names, checked, (dialog, index) -> {
                dialog.dismiss();
                if (!names[index].equals(current)) {
                    command("instrument", 0, 0, ids[index], null);
                }
            })
            .setNegativeButton("Cancel", null)
            .show();
    }

    private void showMixer() {
        JSONObject selected = tracks.optJSONObject(track);
        if (selected == null) {
            return;
        }
        LinearLayout panel = new LinearLayout(this);
        panel.setOrientation(LinearLayout.VERTICAL);
        panel.setPadding(dp(20), dp(8), dp(20), 0);

        TextView volumeLabel = label("", 14, TEXT);
        slider(panel, volumeLabel, MIN_VOLUME, MAX_VOLUME,
            selected.optInt("volume"), value -> {
                volumeLabel.setText("Volume  " + (value > 0 ? "+" : "") + value + " dB");
                return "volume";
            });
        TextView panLabel = label("", 14, TEXT);
        slider(panel, panLabel, -100, 100, selected.optInt("pan"), value -> {
            panLabel.setText("Pan  " + (value == 0 ? "centre"
                : value < 0 ? "L " + -value : "R " + value));
            return "pan";
        });

        LinearLayout toggles = row(panel, 8);
        CheckBox muted = new CheckBox(this);
        muted.setText("Mute");
        muted.setTextColor(TEXT);
        muted.setChecked(selected.optBoolean("mute"));
        muted.setOnCheckedChangeListener((view, on) -> command("mute", on ? 1 : 0, 0, null));
        toggles.addView(muted, new LinearLayout.LayoutParams(0, -2, 1));
        CheckBox solo = new CheckBox(this);
        solo.setText("Solo");
        solo.setTextColor(TEXT);
        solo.setChecked(selected.optBoolean("solo"));
        solo.setOnCheckedChangeListener((view, on) -> command("solo", on ? 1 : 0, 0, null));
        toggles.addView(solo, new LinearLayout.LayoutParams(0, -2, 1));

        new AlertDialog.Builder(this)
            .setTitle(selected.optString("name"))
            .setView(panel)
            .setNeutralButton("Effects", (dialog, which) -> showEffects())
            .setPositiveButton("Done", null)
            .show();
    }

    private interface SliderChange {
        // Relabels the slider for a value and names the command that sets it.
        String apply(int value);
    }

    private void slider(LinearLayout panel, TextView caption, int min, int max, int value,
            SliderChange change) {
        panel.addView(caption);
        SeekBar bar = new SeekBar(this);
        bar.setMin(min);
        bar.setMax(max);
        bar.setProgress(Math.max(min, Math.min(value, max)));
        change.apply(bar.getProgress());
        bar.setContentDescription(caption.getText());
        bar.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override
            public void onProgressChanged(SeekBar seek, int progress, boolean fromUser) {
                String action = change.apply(progress);
                seek.setContentDescription(caption.getText());
                if (fromUser) {
                    command(action, progress, 0, null);
                }
            }

            @Override
            public void onStartTrackingTouch(SeekBar seek) {
            }

            @Override
            public void onStopTrackingTouch(SeekBar seek) {
            }
        });
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(-1, dp(40));
        params.bottomMargin = dp(6);
        panel.addView(bar, params);
    }

    private void showEffects() {
        java.util.List<String> items = new java.util.ArrayList<>();
        for (int i = 0; i < effects.length(); i++) {
            JSONArray effect = effects.optJSONArray(i);
            items.add((i + 1) + ". " + effect.optString(1)
                + (effect.optBoolean(2) ? "" : "  (bypassed)"));
        }
        int listed = items.size();
        if (canAddEffect) {
            items.add("+ Add effect");
        }
        AlertDialog.Builder builder = new AlertDialog.Builder(this).setTitle("Effects");
        if (items.isEmpty()) {
            builder.setMessage("This track has no effects.");
        } else {
            builder.setItems(items.toArray(new String[0]), (dialog, index) -> {
                if (index < listed) {
                    editEffect(effects.optJSONArray(index));
                } else {
                    command("effects", 0, 0, null);
                }
            });
        }
        builder.setPositiveButton("Done", null).show();
    }

    private void editEffect(JSONArray effect) {
        String slot = effect.optString(0);
        boolean enabled = effect.optBoolean(2);
        new AlertDialog.Builder(this)
            .setTitle(effect.optString(1))
            .setItems(new String[] {enabled ? "Bypass" : "Enable", "Remove"}, (dialog, index) -> {
                if (index == 0) {
                    command("effect_on", enabled ? 0 : 1, 0, slot, null);
                } else {
                    command("remove_effect", 0, 0, slot, "Effect removed");
                }
            })
            .setNegativeButton("Cancel", null)
            .show();
    }

    private void chooseEffect(JSONArray choices) {
        if (choices == null || choices.length() == 0) {
            return;
        }
        String[] ids = new String[choices.length()];
        String[] names = new String[choices.length()];
        for (int i = 0; i < choices.length(); i++) {
            JSONArray choice = choices.optJSONArray(i);
            ids[i] = choice.optString(0);
            names[i] = choice.optString(1);
        }
        new AlertDialog.Builder(this).setTitle("Add effect")
            .setItems(names, (dialog, index) ->
                command("add_effect", 0, 0, ids[index], names[index] + " added"))
            .setNegativeButton("Cancel", null)
            .show();
    }

    private void chooseTempo() {
        EditText input = new EditText(this);
        input.setInputType(InputType.TYPE_CLASS_NUMBER);
        input.setSingleLine(true);
        input.setText(String.valueOf(bpm));
        input.setSelectAllOnFocus(true);
        AlertDialog dialog = new AlertDialog.Builder(this)
            .setTitle("Tempo (BPM)")
            .setView(input)
            .setNegativeButton("Cancel", null)
            .setPositiveButton("Apply", null)
            .create();
        dialog.show();
        dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener(view -> {
            try {
                int value = Integer.parseInt(input.getText().toString());
                command("tempo", value, 0, null);
                dialog.dismiss();
            } catch (NumberFormatException error) {
                input.setError("Enter a whole number");
            }
        });
    }

    private void chooseExport() {
        new AlertDialog.Builder(this).setTitle("Export")
            .setItems(new String[] {"WAV audio", "Auris project"}, (dialog, index) -> {
                boolean wave = index == 0;
                Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType(wave ? "audio/wav" : "application/octet-stream")
                    .putExtra(Intent.EXTRA_TITLE, wave ? "Sketch.wav" : "Sketch.auris");
                startActivityForResult(intent, wave ? EXPORT_WAVE : EXPORT_PROJECT);
            }).show();
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if ((request != EXPORT_WAVE && request != EXPORT_PROJECT)
            || result != RESULT_OK || data == null || data.getData() == null) {
            return;
        }
        Uri destination = data.getData();
        boolean wave = request == EXPORT_WAVE;
        status.setText("Exporting…");
        SESSION.execute(() -> {
            File temporary = null;
            try {
                temporary = File.createTempFile("auris-export-", wave ? ".wav" : ".auris", getCacheDir());
                JSONObject snapshot = new JSONObject(edit(
                    wave ? "wave" : "project", 0, 0, temporary.getAbsolutePath()));
                if (snapshot.has("error")) {
                    throw new IOException(snapshot.getString("error"));
                }
                try (OutputStream stream = getContentResolver().openOutputStream(destination, "wt")) {
                    if (stream == null) {
                        throw new IOException("The destination could not be opened");
                    }
                    Files.copy(temporary.toPath(), stream);
                }
                runOnUiThread(() -> apply(snapshot, wave ? "WAV exported" : "Project exported"));
            } catch (Exception error) {
                showError(error);
            } finally {
                if (temporary != null) {
                    temporary.delete();
                }
            }
        });
    }

    private void showError(Exception error) {
        runOnUiThread(() -> {
            if (!isDestroyed()) {
                status.setText(error.getMessage());
            }
        });
    }

    @Override
    protected void onSaveInstanceState(Bundle state) {
        super.onSaveInstanceState(state);
        state.putInt("page", page);
        state.putInt("track", track);
    }

    @Override
    protected void onPause() {
        stopPlayback("suspend");
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        SESSION.execute(() -> edit("close", 0, 0, ""));
        super.onDestroy();
    }
}

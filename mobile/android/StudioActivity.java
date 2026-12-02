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
import android.view.Gravity;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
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
    private static final int PITCHES = 12;
    private static final int STEPS = 16;
    private static final int COLUMNS = 8;
    private static final int EXPORT_WAVE = 41;
    private static final int EXPORT_PROJECT = 42;
    private static final String[] NOTE_NAMES = {
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"
    };

    // Serializes lifecycle writes and keeps the native session on one owner thread.
    private static final ExecutorService SESSION = Executors.newSingleThreadExecutor();

    static {
        System.loadLibrary("auris_mobile");
    }

    private static native String openEditor(Context application, String cache, String files);
    private static native String edit(String action, int step, int pitch, String destination);

    private final Handler handler = new Handler(Looper.getMainLooper());
    private final TextView[][] cells = new TextView[PITCHES][COLUMNS];
    private final TextView[] columns = new TextView[COLUMNS];
    private final boolean[][] notes = new boolean[PITCHES][STEPS];
    private Button play;
    private Button undo;
    private Button redo;
    private Button save;
    private Button export;
    private Button early;
    private Button late;
    private TextView status;
    private boolean ready;
    private boolean playing;
    private int page;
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
            page = state.getInt("page");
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

        TextView title = label("Sketch", 27, TEXT);
        title.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        layout.addView(title);
        layout.addView(label("Piano  ·  120 BPM  ·  1 bar", 14, MUTED));

        LinearLayout actions = row(layout, 8);
        play = button(actions, "Play", this::togglePlayback);
        undo = button(actions, "Undo", () -> command("undo", 0, 0, null));
        redo = button(actions, "Redo", () -> command("redo", 0, 0, null));
        save = button(actions, "Save", () -> command("save", 0, 0, "Sketch saved"));
        export = button(actions, "Export", this::chooseExport);

        LinearLayout pages = row(layout, 8);
        early = button(pages, "Beats 1–2", () -> setPage(0));
        late = button(pages, "Beats 3–4", () -> setPage(1));

        LinearLayout header = row(layout, 6);
        TextView piano = label("Note", 12, MUTED);
        header.addView(piano, new LinearLayout.LayoutParams(dp(43), dp(24)));
        for (int col = 0; col < COLUMNS; col++) {
            columns[col] = label("", 12, MUTED);
            columns[col].setGravity(Gravity.CENTER);
            header.addView(columns[col], columnParams(24));
        }

        for (int pitch = PITCHES - 1; pitch >= 0; pitch--) {
            LinearLayout line = row(layout, 0);
            TextView key = label(noteName(pitch), 13, TEXT);
            key.setGravity(Gravity.CENTER_VERTICAL);
            line.addView(key, new LinearLayout.LayoutParams(dp(43), dp(31)));
            for (int col = 0; col < COLUMNS; col++) {
                int note = pitch;
                int column = col;
                TextView cell = new TextView(this);
                cell.setFocusable(true);
                cell.setOnClickListener(view -> {
                    if (ready) {
                        command("toggle", page * COLUMNS + column, 60 + note, null);
                    }
                });
                line.addView(cell, columnParams(29));
                cells[pitch][col] = cell;
            }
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
        page = selected;
        color(early, page == 0 ? ACCENT : SURFACE, page == 0 ? BACKGROUND : TEXT);
        color(late, page == 1 ? ACCENT : SURFACE, page == 1 ? BACKGROUND : TEXT);
        early.setSelected(page == 0);
        late.setSelected(page == 1);
        for (int col = 0; col < COLUMNS; col++) {
            int step = page * COLUMNS + col;
            columns[col].setText(col % 4 == 0 ? String.valueOf(step / 4 + 1) : "·");
            for (int pitch = 0; pitch < PITCHES; pitch++) {
                cells[pitch][col].setContentDescription(noteName(pitch) + ", step " + (step + 1));
            }
        }
        paintRoll();
    }

    private void paintRoll() {
        for (int pitch = 0; pitch < PITCHES; pitch++) {
            boolean sharp = NOTE_NAMES[pitch].endsWith("♯");
            for (int col = 0; col < COLUMNS; col++) {
                int step = page * COLUMNS + col;
                boolean enabled = notes[pitch][step];
                TextView cell = cells[pitch][col];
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
        for (Button secondary : new Button[] {undo, redo, save, export}) {
            color(secondary, SURFACE, TEXT);
        }
    }

    private void setEnabled(Button button, boolean enabled) {
        button.setEnabled(enabled);
        button.setAlpha(enabled ? 1 : 0.43f);
    }

    private String noteName(int pitch) {
        return NOTE_NAMES[pitch] + "4";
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
        SESSION.execute(() -> {
            try {
                JSONObject snapshot = new JSONObject(edit(action, step, pitch, ""));
                runOnUiThread(() -> {
                    if (isDestroyed()) {
                        return;
                    }
                    if (action.equals("play") && snapshot.has("error")) {
                        stopPlayback("stop");
                    }
                    apply(snapshot, confirmation);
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
            ready = true;
            for (boolean[] pitch : notes) {
                java.util.Arrays.fill(pitch, false);
            }
            for (int i = 0; i < active.length(); i++) {
                JSONArray note = active.optJSONArray(i);
                int step = note.optInt(0, -1);
                int pitch = note.optInt(1, -1) - 60;
                if (step >= 0 && step < STEPS && pitch >= 0 && pitch < PITCHES) {
                    notes[pitch][step] = true;
                }
            }
            playhead = playing ? snapshot.optInt("step", -1) : -1;
            paintRoll();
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

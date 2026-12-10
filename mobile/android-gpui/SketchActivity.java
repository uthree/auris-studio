package org.auris.studio.gpui;

import android.app.AlertDialog;
import android.app.NativeActivity;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.provider.OpenableColumns;
import android.text.InputType;
import android.view.WindowManager;
import android.widget.EditText;
import android.widget.FrameLayout;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.nio.file.StandardOpenOption;
import java.util.Locale;

/** Hosts GPUI and delegates text entry and document selection to Android. */
public final class SketchActivity extends NativeActivity {
    static {
        System.loadLibrary("auris_mobile");
    }

    private static native void finishTextInput(boolean accepted, String value);
    private static native void finishSoundFontPick(String directory, String name, String error);

    private static final int PICK_SOUNDFONT = 42;
    private AlertDialog textDialog;
    private String soundFontDirectory;
    private long soundFontLimit;

    public void requestSoundFont(String directory, long limit) {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed()) {
                finishSoundFontPick(directory, "", "");
                return;
            }
            if (soundFontDirectory != null) {
                finishSoundFontPick(directory, "", "A file picker is already open");
                return;
            }
            Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            intent.addCategory(Intent.CATEGORY_OPENABLE);
            // Providers often classify .sf2 as generic binary files or omit the type.
            intent.setType("*/*");
            soundFontDirectory = directory;
            soundFontLimit = limit;
            try {
                startActivityForResult(intent, PICK_SOUNDFONT);
            } catch (RuntimeException error) {
                soundFontDirectory = null;
                finishSoundFontPick(directory, "", "Android could not open the file picker");
            }
        });
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request != PICK_SOUNDFONT || soundFontDirectory == null) {
            return;
        }
        String directory = soundFontDirectory;
        long limit = soundFontLimit;
        soundFontDirectory = null;
        Uri uri = data == null ? null : data.getData();
        if (result != RESULT_OK || uri == null) {
            finishSoundFontPick(directory, "", "");
            return;
        }
        new Thread(() -> copySoundFont(uri, directory, limit), "Auris file import").start();
    }

    private void copySoundFont(Uri uri, String directory, long limit) {
        try {
            String name = "SoundFont.sf2";
            try (Cursor cursor = getContentResolver().query(
                uri, new String[] { OpenableColumns.DISPLAY_NAME }, null, null, null
            )) {
                if (cursor != null && cursor.moveToFirst() && !cursor.isNull(0)) {
                    name = cursor.getString(0);
                }
            }
            if (!name.toLowerCase(Locale.ROOT).endsWith(".sf2")) {
                throw new IOException("Choose a SoundFont (.sf2) file");
            }
            name = name.replace('/', '_').replace('\\', '_').replace('\0', '_');
            Path destination = Paths.get(directory, name);
            try (InputStream input = getContentResolver().openInputStream(uri)) {
                if (input == null) {
                    throw new IOException("The selected file could not be opened");
                }
                try (OutputStream output = Files.newOutputStream(destination,
                    StandardOpenOption.CREATE_NEW, StandardOpenOption.WRITE)) {
                    byte[] buffer = new byte[64 * 1024];
                    long copied = 0;
                    for (int read; (read = input.read(buffer)) != -1;) {
                        copied += read;
                        if (copied > limit) {
                            throw new IOException("The SoundFont exceeds " + (limit / (1024 * 1024)) + " MiB");
                        }
                        output.write(buffer, 0, read);
                    }
                }
            }
            finishSoundFontPick(directory, name, "");
        } catch (IOException | RuntimeException error) {
            finishSoundFontPick(directory, "", "Could not import SoundFont: " + error.getMessage());
        }
    }

    public void requestTextInput(String title, String current, boolean multiline) {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed()) {
                finishTextInput(false, "");
                return;
            }
            EditText input = new EditText(this);
            input.setInputType(InputType.TYPE_CLASS_TEXT | (multiline
                ? InputType.TYPE_TEXT_FLAG_MULTI_LINE | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
                : InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS));
            input.setText(current);
            input.setSelection(input.length());
            FrameLayout content = new FrameLayout(this);
            int padding = Math.round(20 * getResources().getDisplayMetrics().density);
            content.setPadding(padding, 0, padding, 0);
            content.addView(input);
            textDialog = new AlertDialog.Builder(this)
                .setTitle(title)
                .setView(content)
                .setNegativeButton(android.R.string.cancel, null)
                .setPositiveButton(android.R.string.ok, (d, which) -> {
                    textDialog = null;
                    finishTextInput(true, input.getText().toString());
                })
                .create();
            textDialog.setOnDismissListener(dialog -> {
                if (textDialog == dialog) {
                    textDialog = null;
                    finishTextInput(false, "");
                }
            });
            input.requestFocus();
            textDialog.getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE);
            textDialog.show();
        });
    }

    @Override
    protected void onDestroy() {
        if (soundFontDirectory != null) {
            finishSoundFontPick(soundFontDirectory, "", "");
            soundFontDirectory = null;
        }
        if (textDialog != null) {
            textDialog.dismiss();
        }
        super.onDestroy();
    }
}

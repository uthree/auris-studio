package org.auris.studio.gpui;

import android.app.AlertDialog;
import android.app.NativeActivity;
import android.text.InputType;
import android.view.WindowManager;
import android.widget.EditText;
import android.widget.FrameLayout;

/** Hosts GPUI and delegates text entry to Android's IME. */
public final class SketchActivity extends NativeActivity {
    static {
        System.loadLibrary("auris_mobile");
    }

    private static native void finishTextInput(boolean accepted, String value);

    private AlertDialog textDialog;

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
        if (textDialog != null) {
            textDialog.dismiss();
        }
        super.onDestroy();
    }
}

package org.auris.probe;

import android.app.Activity;
import android.content.Context;
import android.os.Bundle;
import android.util.Log;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

public final class MainActivity extends Activity {
    private static final String TAG = "AurisMobileProbe";

    static {
        System.loadLibrary("mobile_probe_android");
    }

    private static native String runProbe(Context application, String cache, boolean play, boolean sing);

    @Override
    public void onCreate(Bundle state) {
        super.onCreate(state);
        LinearLayout layout = new LinearLayout(this);
        layout.setOrientation(LinearLayout.VERTICAL);
        int padding = Math.round(20 * getResources().getDisplayMetrics().density);
        layout.setPadding(padding, padding, padding, padding);
        Button button = new Button(this);
        boolean sing = getIntent().getBooleanExtra("sing", false);
        button.setText(sing ? "Run offline singing check" : "Run edit, export and playback checks");
        layout.addView(button);
        TextView report = new TextView(this);
        report.setTextIsSelectable(true);
        layout.addView(report);
        ScrollView scroll = new ScrollView(this);
        scroll.addView(layout);
        setContentView(scroll);

        button.setOnClickListener(view -> {
            button.setEnabled(false);
            report.setText("Running…");
            new Thread(() -> {
                String result;
                try {
                    result = runProbe(getApplicationContext(), getCacheDir().getAbsolutePath(), !sing, sing);
                } catch (RuntimeException error) {
                    result = "Probe failed: " + error.getMessage();
                }
                Log.i(TAG, result);
                String text = result;
                runOnUiThread(() -> {
                    report.setText(text);
                    button.setEnabled(true);
                });
            }, "Auris probe").start();
        });
        if (getIntent().getBooleanExtra("run", false)) {
            button.performClick();
        }
    }
}

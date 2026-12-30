package org.auris.studio.gpui;

import android.Manifest;
import android.view.accessibility.AccessibilityNodeInfo;
import android.app.AlertDialog;
import android.app.NativeActivity;
import android.content.ClipData;
import android.content.Context;
import android.content.res.Configuration;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.media.AudioAttributes;
import android.media.AudioDeviceInfo;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.DocumentsContract;
import android.provider.DocumentsContract.Document;
import android.provider.OpenableColumns;
import android.text.InputType;
import android.util.Log;
import android.view.KeyEvent;
import android.view.WindowManager;
import android.webkit.MimeTypeMap;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.FrameLayout;
import java.io.IOException;
import java.io.File;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.DirectoryStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.nio.file.StandardOpenOption;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;

/** Hosts GPUI and connects it to Android services and dialogs. */
public final class SketchActivity extends NativeActivity {
    static {
        System.loadLibrary("auris_mobile");
    }

    private static native void previewSearch(String value);
    private static native void updateTextConfiguration(float logicalPixels, String languageTag, boolean dark, int theme);
    private static native void composerHeight(int heightDp);
    private static native void finishTextInput(boolean accepted, String value);
    private static native void finishDocumentPick(String location, String name, String error);
    private static native void finishProjectFolder(String directory, boolean accepted, String error);
    private static native void finishMicrophonePermission(boolean granted);
    private static native void outputFocusChanged(long requestId, int change);
    private static native void receiveViewedProject(String uri);
    private static native void showPendingAgentApproval();
    private static native void showGenerationProgress();
    private static native void showGenerationFailure(long token);

    private static final int PICK_DOCUMENT = 42;
    private static final int PICK_PROJECT_FOLDER = 43;
    private static final int MICROPHONE_PERMISSION = 44;
    private static final int GENERATION_PERMISSION = 6174;
    private boolean requestingMicrophone;
    private boolean microphoneGrantedOnFocus;
    private AlertDialog planDialog;
    private Runnable refreshPlanLanguage;
    private static native String planLabels(String tag);
    private AlertDialog textDialog;
    private AlertDialog actionDialog;
    private Runnable refreshActionLanguage;
    private DocumentRequest documentRequest;
    private String projectDirectory;
    private static final int EXPORT_PROJECT = 1;
    private static final int IMPORT_VOICE = 2;
    private static final int EXPORT_AUDIO_FOLDER = 3;
    private static final int IMPORT_DICTIONARY = 4;
    private int folderMode;
    private AudioFocusRequest outputFocus;
    private long outputFocusId;
    private boolean outputFocusClosed;
    private boolean transportRunning;
    private boolean resumed;
    private String signInStatus;
    private String agentGeneration;

    // Keep the local callback server runnable while a browser covers the activity.
    void signInStatus(String status) {
        runOnUiThread(() -> {
            if (generationClosed || isDestroyed() || isFinishing()) return;
            signInStatus = status;
            if (generationChannel == null) generationChannel = "Auris Studio";
            refreshGeneration();
        });
    }
    private String workshopGeneration;
    private String generationChannel;
    private boolean generationStarted;
    private boolean generationClosed;
    private boolean requestingGenerationNotifications;
    private final Runnable[] pendingGenerationFailures = new Runnable[2];

    private boolean hidden;
    private String approvalDetails;
    private String approvalChannel;

    @Override protected void onStart() {
        super.onStart();
        hidden = false;
        GenerationService.clearApproval(this);
    }

    @Override protected void onStop() {
        hidden = true;
        showPendingApproval();
        super.onStop();
    }

    private void showPendingApproval() {
        if (hidden && approvalDetails != null && agentGeneration != null
                && !generationClosed && !isFinishing() && !isChangingConfigurations()) {
            GenerationService.notifyApproval(this, agentGeneration, approvalDetails, approvalChannel);
        }
    }

    public void setGeneration(boolean workshop, String status, String channel,
                              String approval, String approvalLabel) {
        runOnUiThread(() -> {
            if (generationClosed || isFinishing() || isDestroyed()) return;
            generationChannel = channel;
            if (workshop) workshopGeneration = status;
            else {
                agentGeneration = status;
                if (approvalDetails != null && approval == null) GenerationService.clearApproval(this);
                approvalDetails = approval;
                approvalChannel = approvalLabel;
                showPendingApproval();
            }
            refreshGeneration();
        });
    }

    public void notifyGenerationFailure(boolean workshop, long token, String title, String details, String channel) {
        runOnUiThread(() -> {
            if (generationClosed || isFinishing() || isDestroyed()) return;
            Runnable post = () -> GenerationService.notifyFailure(this, workshop, token, title, details, channel);
            requestGenerationNotifications();
            if (requestingGenerationNotifications) {
                pendingGenerationFailures[workshop ? 1 : 0] = post;
            } else {
                post.run();
            }
        });
    }

    private void requestGenerationNotifications() {
        if (android.os.Build.VERSION.SDK_INT >= 33 && resumed && !requestingMicrophone
                && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
                && !getPreferences(MODE_PRIVATE).getBoolean("askedGenerationNotifications", false)) {
            requestingGenerationNotifications = true;
            getPreferences(MODE_PRIVATE).edit().putBoolean("askedGenerationNotifications", true).apply();
            requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, GENERATION_PERMISSION);
        }
    }

    private void refreshGeneration() {
        String composition = agentGeneration == null ? workshopGeneration
            : workshopGeneration == null ? agentGeneration : agentGeneration + "\n" + workshopGeneration;
        String message = signInStatus != null ? signInStatus : composition;
        GenerationService.update(message);
        Intent service = new Intent(this, GenerationService.class);
        if (message == null) {
            if (generationStarted) stopService(service);
            generationStarted = false;
            return;
        }
        if (!generationStarted) {
            // A queued turn may begin while hidden. Retry on resume if Android disallows a start.
            try {
                startForegroundService(service.putExtra("status", message).putExtra("channel", generationChannel));
                generationStarted = true;
            } catch (IllegalStateException | SecurityException denied) {
                Log.w("Auris", "Background generation unavailable", denied);
            }
        }
        if (composition != null) requestGenerationNotifications();
    }

    // The window belongs to this activity. Ignore callbacks from previous focus requests.
    public synchronized void setTransportRunning(long requestId, boolean running) {
        if (outputFocus == null || requestId != outputFocusId || outputFocusClosed) {
            return;
        }
        transportRunning = running;
        runOnUiThread(this::updateScreenPolicy);
    }

    private synchronized void updateScreenPolicy() {
        if (resumed && transportRunning && outputFocus != null && !isFinishing()) {
            getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        } else {
            getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        }
    }

    // Convert a 16sp body size to GPUI logical pixels using Android's current font curve.
    private void publishTextConfiguration() {
        android.util.DisplayMetrics metrics = getResources().getDisplayMetrics();
        boolean dark = isDarkMode(this);
        refreshComposerColors(dark);
        if (refreshPlanLanguage != null) refreshPlanLanguage.run();
        if (refreshComposerLanguage != null) refreshComposerLanguage.run();
        if (refreshDialogLanguage != null) refreshDialogLanguage.run();
        if (refreshActionLanguage != null) refreshActionLanguage.run();
        updateTextConfiguration(android.util.TypedValue.applyDimension(
            android.util.TypedValue.COMPLEX_UNIT_SP, 16f, metrics) / metrics.density,
            getResources().getConfiguration().getLocales().get(0).toLanguageTag(), dark, themeChoice(this));
    }

    @Override
    public void onConfigurationChanged(android.content.res.Configuration config) {
        super.onConfigurationChanged(config);
        if (refreshComposerMetrics != null) refreshComposerMetrics.run();
        publishTextConfiguration();
    }

    @Override
    protected void onResume() {
        super.onResume();
        publishTextConfiguration();
        resumed = true;
        refreshGeneration();
        updateScreenPolicy();
    }

    @Override
    protected void onPause() {
        resumed = false;
        updateScreenPolicy();
        super.onPause();
    }

    @Override
    protected void onCreate(Bundle savedState) {
        publishTextConfiguration();
        super.onCreate(savedState);
        setVolumeControlStream(AudioManager.STREAM_MUSIC);
        if (savedState == null) {
            viewProject(getIntent());
        }
    }

    // Keep the URL, transcript, scroll position and selection intact during locale changes.
    private void showActionDialog(AlertDialog target, java.util.function.Supplier<String> title,
                                  java.util.function.Supplier<String> positive) {
        actionDialog = target;
        refreshActionLanguage = () -> {
            if (!target.isShowing()) return;
            target.setTitle(title.get());
            target.getButton(AlertDialog.BUTTON_POSITIVE).setText(positive.get());
            Button cancel = target.getButton(AlertDialog.BUTTON_NEGATIVE);
            if (cancel != null) cancel.setText(getString(android.R.string.cancel));
        };
        target.setOnDismissListener(dialog -> {
            if (actionDialog == dialog) {
                actionDialog = null;
                refreshActionLanguage = null;
            }
        });
        target.show();
    }

    public void markdownAction(String value, boolean open, String labelData, String failureData) {
        final java.util.function.Supplier<String> label, failure;
        try {
            label = dialogLabel(labelData);
            failure = dialogLabel(failureData);
        } catch (org.json.JSONException invalid) {
            return;
        }
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed()) return;
            if (!open) {
                boolean copied = copyPrivateText(value);
                if (!copied || android.os.Build.VERSION.SDK_INT < 33) {
                    android.widget.Toast.makeText(this, copied ? label.get() : failure.get(),
                            android.widget.Toast.LENGTH_SHORT).show();
                }
                return;
            }
            Uri uri = Uri.parse(value);
            if (!("https".equals(uri.getScheme()) || "http".equals(uri.getScheme()))
                    || uri.getHost() == null || uri.getUserInfo() != null) return;
            if (actionDialog != null) return;
            AlertDialog confirm = systemDialog(this).setTitle(label.get()).setMessage(value)
                    .setNegativeButton(android.R.string.cancel, null)
                    .setPositiveButton(label.get(), (dialog, which) -> {
                        if (!openWebPage(value)) {
                            android.widget.Toast.makeText(this, failure.get(),
                                    android.widget.Toast.LENGTH_SHORT).show();
                        }
                    }).create();
            showActionDialog(confirm, label, label);
        });
    }

    public boolean openWebPage(String destination) {
        try {
            startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(destination)));
            return true;
        } catch (android.content.ActivityNotFoundException | SecurityException unavailable) {
            return false;
        }
    }

    public boolean copyPrivateText(String text) {
        try {
            ClipData data = ClipData.newPlainText("Auris Studio", text);
            android.os.PersistableBundle extras = new android.os.PersistableBundle();
            extras.putBoolean("android.content.extra.IS_SENSITIVE", true);
            data.getDescription().setExtras(extras);
            getSystemService(android.content.ClipboardManager.class).setPrimaryClip(data);
            return true;
        } catch (RuntimeException error) {
            return false;
        }
    }

    public String bundledPluginDirectory() {
        return getApplicationInfo().nativeLibraryDir;
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        // A cold launch has no live worker. Navigation never approves a tool.
        if (GenerationService.OPEN_PROGRESS.equals(intent.getAction())) {
            if (!generationClosed && signInStatus == null
                    && (agentGeneration != null || workshopGeneration != null)) {
                showGenerationProgress();
            }
            return;
        }
        if (GenerationService.OPEN_FAILURE.equals(intent.getAction())) {
            long token = intent.getLongExtra(GenerationService.FAILURE_TOKEN, 0);
            if (token != 0 && !generationClosed) showGenerationFailure(token);
            return;
        }
        if (GenerationService.OPEN_APPROVAL.equals(intent.getAction())) {
            if (approvalDetails != null && !generationClosed) showPendingAgentApproval();
            return;
        }
        viewProject(intent);
    }

    private void viewProject(Intent intent) {
        Uri source = intent.getData();
        if (Intent.ACTION_VIEW.equals(intent.getAction())
                && source != null && "content".equals(source.getScheme())) {
            receiveViewedProject(source.toString());
        }
    }

    public String stageViewedProject(String source, String directory) {
        try {
            Uri uri = Uri.parse(source);
            if (!"content".equals(uri.getScheme())) {
                throw new PickerFailure("DocumentUri");
            }
            String type = getContentResolver().getType(uri);
            String extensions = "application/zip".equals(type) ? "zip,auris" : "auris,zip";
            copyDocumentImport(uri, new DocumentRequest(directory, extensions, -1));
            return "";
        } catch (IOException | RuntimeException error) {
            return "View:" + pickerDetail(error);
        }
    }

    public String packProject(String folder, String destination) {
        try {
            ProjectArchive.pack(Paths.get(folder), Paths.get(destination));
            return "";
        } catch (IOException | RuntimeException error) {
            return "Pack:" + pickerDetail(error);
        }
    }

    public String unpackProject(String archive, String folder) {
        try {
            ProjectArchive.unpack(Paths.get(archive), Paths.get(folder));
            return "";
        } catch (IOException | RuntimeException error) {
            return "Unpack:" + pickerDetail(error);
        }
    }

    public String showFileShare(String path, String mimeType) {
        try {
            File file = new File(path);
            Uri uri = ShareFiles.uriFor(this, file);
            Intent share = new Intent(Intent.ACTION_SEND);
            share.setType(mimeType);
            share.putExtra(Intent.EXTRA_STREAM, uri);
            share.setClipData(ClipData.newUri(getContentResolver(), file.getName(), uri));
            share.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            startActivity(Intent.createChooser(share, null));
            return "";
        } catch (IOException | RuntimeException error) {
            return "Share:" + pickerDetail(error);
        }
    }

    // Respect the system touch feedback preference and ignore a queued tap after pause.
    public void notePlaced() {
        runOnUiThread(() -> {
            if (resumed && !isFinishing() && hasWindowFocus()) {
                getWindow().getDecorView().performHapticFeedback(
                    android.view.HapticFeedbackConstants.CLOCK_TICK);
            }
        });
    }

    private static AudioAttributes musicAttributes() {
        return new AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
            .build();
    }

    // The expected media route, not every connected device. No names or addresses cross JNI.
    // Zero means unknown. The low bit identifies a Bluetooth route.
    public long musicOutputRoute() {
        if (android.os.Build.VERSION.SDK_INT < 33) return 0;
        try {
            AudioManager audio = getSystemService(AudioManager.class);
            if (audio == null) return 0;
            java.util.List<AudioDeviceInfo> devices = audio.getAudioDevicesForAttributes(musicAttributes());
            if (devices.isEmpty()) return 0;
            int[] ids = new int[devices.size()];
            boolean bluetooth = false;
            int index = 0;
            for (AudioDeviceInfo device : devices) {
                ids[index++] = device.getId();
                switch (device.getType()) {
                    case AudioDeviceInfo.TYPE_BLUETOOTH_A2DP:
                    case AudioDeviceInfo.TYPE_BLUETOOTH_SCO:
                    case AudioDeviceInfo.TYPE_BLE_HEADSET:
                    case AudioDeviceInfo.TYPE_BLE_SPEAKER:
                    case AudioDeviceInfo.TYPE_BLE_BROADCAST:
                    case AudioDeviceInfo.TYPE_HEARING_AID:
                        bluetooth = true;
                        break;
                }
            }
            java.util.Arrays.sort(ids);
            return ((1L + Integer.toUnsignedLong(java.util.Arrays.hashCode(ids))) << 1)
                | (bluetooth ? 1L : 0L);
        } catch (RuntimeException unavailable) {
            return 0;
        }
    }

    public synchronized boolean acquireOutputFocus(long requestId) {
        if (outputFocusClosed || isFinishing()) {
            return false;
        }
        AudioManager audio = getSystemService(AudioManager.class);
        if (audio == null) {
            return false;
        }
        AudioFocusRequest request = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(musicAttributes())
            // Let Android attenuate media for notifications without stopping the transport.
            // AAudio can require client-side attenuation instead.
            .setWillPauseWhenDucked(false)
            .setOnAudioFocusChangeListener(change -> {
                synchronized (SketchActivity.this) {
                    if (outputFocus != null && outputFocusId == requestId && !outputFocusClosed) {
                        outputFocusChanged(requestId, change);
                    }
                }
            }, new Handler(Looper.getMainLooper()))
            .build();
        if (audio.requestAudioFocus(request) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
            return false;
        }
        outputFocus = request;
        outputFocusId = requestId;
        outputFocusChanged(requestId, AudioManager.AUDIOFOCUS_GAIN);
        return true;
    }

    public synchronized void abandonOutputFocus(long requestId) {
        if (outputFocus != null && outputFocusId == requestId) {
            AudioManager audio = getSystemService(AudioManager.class);
            if (audio != null) {
                audio.abandonAudioFocusRequest(outputFocus);
            }
            outputFocus = null;
            outputFocusChanged(requestId, 0);
            if (transportRunning) {
                transportRunning = false;
                runOnUiThread(this::updateScreenPolicy);
            }
        }
    }

    public void requestMicrophonePermission() {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed()) {
                finishMicrophonePermission(false);
            } else if (checkSelfPermission(Manifest.permission.RECORD_AUDIO)
                    == PackageManager.PERMISSION_GRANTED) {
                finishMicrophonePermission(true);
            } else {
                requestingMicrophone = true;
                requestPermissions(new String[]{Manifest.permission.RECORD_AUDIO},
                        MICROPHONE_PERMISSION);
            }
        });
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(request, permissions, results);
        if (request == GENERATION_PERMISSION) {
            requestingGenerationNotifications = false;
            boolean granted = results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED;
            if (granted) showPendingApproval();
            for (int i = 0; i < pendingGenerationFailures.length; i++) {
                Runnable pending = pendingGenerationFailures[i];
                pendingGenerationFailures[i] = null;
                if (granted && pending != null && !generationClosed) pending.run();
            }
        } else if (request == MICROPHONE_PERMISSION) {
            requestingMicrophone = false;
            boolean granted = results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED;
            if (granted && !hasWindowFocus()) {
                microphoneGrantedOnFocus = true;
            } else {
                finishMicrophonePermission(granted);
            }
        }
    }

    @Override
    public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused && microphoneGrantedOnFocus) {
            microphoneGrantedOnFocus = false;
            finishMicrophonePermission(checkSelfPermission(Manifest.permission.RECORD_AUDIO)
                    == PackageManager.PERMISSION_GRANTED);
        }
    }

    private static final class DocumentRequest {
        final String location;
        final String extensions;
        final long limit;
        final String largerExtensions;
        final long largerLimit;
        int maxFiles = 1;
        String suggestedName;

        DocumentRequest(String location, String extensions, long limit) {
            this(location, extensions, limit, "", 0);
        }

        DocumentRequest(String location, String extensions, long limit,
                        String largerExtensions, long largerLimit) {
            this.location = location;
            this.extensions = extensions;
            this.limit = limit;
            this.largerExtensions = largerExtensions;
            this.largerLimit = largerLimit;
        }
    }

    public void requestDocumentImport(String directory, String extensions, long limit,
                                      String largerExtensions, long largerLimit, int maxFiles) {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        // Document providers sometimes report valid audio, MIDI and SoundFonts as binary files.
        intent.setType("*/*");
        DocumentRequest request = new DocumentRequest(directory, extensions, limit,
            largerExtensions, largerLimit);
        request.maxFiles = maxFiles;
        if (maxFiles > 1) {
            intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
        }
        requestDocument(intent, request);
    }

    public void requestDocumentExport(String path, String suggestedName, String mimeType) {
        Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT);
        intent.setType(mimeType);
        intent.putExtra(Intent.EXTRA_TITLE, suggestedName);
        DocumentRequest request = new DocumentRequest(path, null, -1);
        request.suggestedName = suggestedName;
        requestDocument(intent, request);
    }

    private void requestDocument(Intent intent, DocumentRequest request) {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed()) {
                finishDocumentPick(request.location, "", "");
                return;
            }
            if (documentRequest != null || projectDirectory != null) {
                finishDocumentPick(request.location, "", "Busy");
                return;
            }
            intent.addCategory(Intent.CATEGORY_OPENABLE);
            documentRequest = request;
            try {
                startActivityForResult(intent, PICK_DOCUMENT);
            } catch (RuntimeException error) {
                documentRequest = null;
                finishDocumentPick(request.location, "", "OpenFile");
            }
        });
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request == PICK_PROJECT_FOLDER) {
            onProjectFolderResult(result, data);
            return;
        }
        if (request != PICK_DOCUMENT || documentRequest == null) {
            return;
        }
        DocumentRequest pending = documentRequest;
        documentRequest = null;
        Uri uri = data == null ? null : data.getData();
        ClipData files = data == null ? null : data.getClipData();
        if (result == RESULT_OK && pending.maxFiles > 1 && files != null && files.getItemCount() > 0) {
            new Thread(() -> transferSamples(files, pending), "Auris sample transfer").start();
            return;
        }
        if (result != RESULT_OK || uri == null) {
            finishDocumentPick(pending.location, "", "");
            return;
        }
        new Thread(() -> transferDocument(uri, pending), "Auris file transfer").start();
    }

    // Keep provider messages opaque, even when they start with a validation code.
    private static final class PickerFailure extends IOException {
        PickerFailure(String code) { super(code); }
    }

    private static String pickerDetail(Exception error) {
        if (error instanceof PickerFailure || error instanceof ProjectArchive.Failure) return error.getMessage();
        return error.getMessage() == null ? "" : "Provider:" + error.getMessage();
    }

    private void transferSamples(ClipData files, DocumentRequest request) {
        try {
            if (files.getItemCount() > request.maxFiles) {
                throw new PickerFailure("SampleLimit:" + request.maxFiles);
            }
            // Keep duplicate display names and the selection order without changing root notes.
            Path batch = Files.createDirectory(Paths.get(request.location, "samples"));
            for (int i = 0; i < files.getItemCount(); i++) {
                Uri uri = files.getItemAt(i).getUri();
                if (uri == null) {
                    throw new PickerFailure("SampleUri");
                }
                Path folder = Files.createDirectory(batch.resolve(Integer.toString(i)));
                copyDocumentImport(uri, new DocumentRequest(folder.toString(), request.extensions, request.limit));
            }
            finishDocumentPick(request.location, "samples", "");
        } catch (IOException | RuntimeException error) {
            finishDocumentPick(request.location, "", "Samples:" + pickerDetail(error));
        }
    }

    private void transferDocument(Uri uri, DocumentRequest request) {
        boolean exporting = request.extensions == null;
        try {
            String name;
            if (exporting) {
                Path file = Paths.get(request.location);
                try (OutputStream output = getContentResolver().openOutputStream(uri, "wt")) {
                    if (output == null) {
                        throw new PickerFailure("Destination");
                    }
                    Files.copy(file, output);
                }
                // The temporary file can be named score.mid regardless of the song title.
                name = request.suggestedName;
                try {
                    String actual = documentName(uri);
                    if (actual != null && !actual.trim().isEmpty()) {
                        name = actual;
                    }
                } catch (IOException | RuntimeException ignored) {
                    // The write succeeded even if the provider denies metadata reads.
                }
            } else {
                name = copyDocumentImport(uri, request);
            }
            finishDocumentPick(request.location, name, "");
        } catch (IOException | RuntimeException error) {
            String detail = pickerDetail(error);
            if (exporting) {
                try {
                    if (!DocumentsContract.isDocumentUri(this, uri)
                        || !DocumentsContract.deleteDocument(getContentResolver(), uri)) {
                        detail = "Incomplete:" + detail;
                    }
                } catch (IOException | RuntimeException ignored) {
                    detail = "Incomplete:" + detail;
                }
            }
            finishDocumentPick(request.location, "", (exporting ? "ExportFile:" : "ImportFile:") + detail);
        }
    }

    private String copyDocumentImport(Uri uri, DocumentRequest request) throws IOException {
        String[] extensions = request.extensions.split(",");
        String name = extensions[0].equals("sf2") ? "SoundFont.sf2" : "Imported." + extensions[0];
        try (Cursor cursor = getContentResolver().query(
            uri, new String[] { OpenableColumns.DISPLAY_NAME }, null, null, null
        )) {
            if (cursor != null && cursor.moveToFirst() && !cursor.isNull(0)) {
                name = cursor.getString(0);
            }
        }
        if (!ShareFiles.validFileName(name)) {
            throw new PickerFailure("FileName");
        }
        String lower = name.toLowerCase(Locale.ROOT);
        boolean supported = false;
        for (String extension : extensions) {
            if (lower.endsWith("." + extension)) {
                supported = true;
                break;
            }
        }
        long limit = request.limit;
        if (!supported && !request.largerExtensions.isEmpty()) {
            for (String extension : request.largerExtensions.split(",")) {
                if (lower.endsWith("." + extension)) {
                    supported = true;
                    limit = request.largerLimit;
                    break;
                }
            }
        }
        if (!supported) {
            String allowed = String.join(", ", extensions);
            if (!request.largerExtensions.isEmpty()) {
                allowed += ", " + request.largerExtensions.replace(",", ", ");
            }
            throw new PickerFailure(extensions[0].equals("sf2") ? "SoundFont"
                : "Types:" + allowed);
        }
        Path destination = Paths.get(request.location, name);
        try (InputStream input = getContentResolver().openInputStream(uri)) {
            if (input == null) {
                throw new PickerFailure("Source");
            }
            try (OutputStream output = Files.newOutputStream(destination,
                StandardOpenOption.CREATE_NEW, StandardOpenOption.WRITE)) {
                byte[] buffer = new byte[64 * 1024];
                long copied = 0;
                for (int count; (count = input.read(buffer)) != -1;) {
                    copied += count;
                    if (limit >= 0 && copied > limit) {
                        throw new PickerFailure("Size:" + (limit / (1024 * 1024)));
                    }
                    output.write(buffer, 0, count);
                }
            }
        }
        return name;
    }

    public void requestProjectFolder(String directory, int mode) {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed()) {
                finishProjectFolder(directory, false, "");
                return;
            }
            if (projectDirectory != null || documentRequest != null) {
                finishProjectFolder(directory, false, "Busy");
                return;
            }
            Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
            intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            if (exportsFolder(mode)) {
                intent.addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
            }
            projectDirectory = directory;
            folderMode = mode;
            try {
                startActivityForResult(intent, PICK_PROJECT_FOLDER);
            } catch (RuntimeException error) {
                projectDirectory = null;
                finishProjectFolder(directory, false, "OpenFolder");
            }
        });
    }

    private void onProjectFolderResult(int result, Intent data) {
        if (projectDirectory == null) {
            return;
        }
        String directory = projectDirectory;
        int mode = folderMode;
        projectDirectory = null;
        Uri tree = data == null ? null : data.getData();
        if (result != RESULT_OK || tree == null) {
            finishProjectFolder(directory, false, "");
            return;
        }
        new Thread(() -> transferFolder(tree, directory, mode), "Auris folder transfer").start();
    }

    private static boolean exportsFolder(int mode) {
        return mode == EXPORT_PROJECT || mode == EXPORT_AUDIO_FOLDER;
    }

    private void transferFolder(Uri tree, String directory, int mode) {
        boolean export = exportsFolder(mode);
        Uri created = null;
        try {
            Path folder = Paths.get(directory);
            String root = DocumentsContract.getTreeDocumentId(tree);
            if (export) {
                Uri parent = DocumentsContract.buildDocumentUriUsingTree(tree, root);
                created = DocumentsContract.createDocument(getContentResolver(), parent,
                    Document.MIME_TYPE_DIR, folder.getFileName().toString());
                if (created == null) {
                    throw new PickerFailure("CreateFolder");
                }
                copyProjectToTree(folder, created);
            } else {
                List<ProjectChild> children = projectChildren(tree, root);
                if (mode == IMPORT_DICTIONARY) {
                    copyDictionary(tree, folder, children);
                    finishProjectFolder(directory, true, "");
                    return;
                }
                long documents = children.stream().filter(child -> !child.directory
                    && child.name.toLowerCase(Locale.ROOT).endsWith(".auris")).count();
                if (mode == IMPORT_VOICE) {
                    String name = documentName(DocumentsContract.buildDocumentUriUsingTree(tree, root));
                    if (!ShareFiles.validFileName(name)) {
                        throw new PickerFailure("VoiceName");
                    }
                    folder = Files.createDirectory(folder.resolve(name));
                } else if (documents != 1) {
                    throw new PickerFailure("ProjectFolder");
                }
                Set<String> parents = new HashSet<>();
                parents.add(root);
                copyProjectFromTree(tree, folder, children, parents);
            }
            finishProjectFolder(directory, true, "");
        } catch (IOException | RuntimeException error) {
            String detail = pickerDetail(error);
            if (created != null) {
                try {
                    if (!DocumentsContract.deleteDocument(getContentResolver(), created)) {
                        detail = "Incomplete:" + detail;
                    }
                } catch (IOException | RuntimeException ignored) {
                    detail = "Incomplete:" + detail;
                }
            }
            String operation;
            if (mode == IMPORT_DICTIONARY) {
                operation = "Dictionary";
            } else if (mode == EXPORT_AUDIO_FOLDER) {
                operation = "Audio";
            } else if (mode == EXPORT_PROJECT) {
                operation = "ExportProject";
            } else if (mode == IMPORT_VOICE) {
                operation = "Voice";
            } else {
                operation = "ImportProject";
            }
            finishProjectFolder(directory, false, operation + ":" + detail);
        }
    }

    private static final class ProjectChild {
        final String id;
        final String name;
        final boolean directory;

        ProjectChild(String id, String name, boolean directory) {
            this.id = id;
            this.name = name;
            this.directory = directory;
        }
    }

    private List<ProjectChild> projectChildren(Uri tree, String parent) throws IOException {
        Uri listing = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parent);
        List<ProjectChild> files = new ArrayList<>();
        try (Cursor cursor = getContentResolver().query(listing, new String[] {
                Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE
            }, null, null, null)) {
            if (cursor == null) {
                throw new PickerFailure("Unavailable");
            }
            while (cursor.moveToNext()) {
                String id = cursor.getString(0);
                String name = cursor.getString(1);
                if (id == null || !ShareFiles.validFileName(name)) {
                    throw new PickerFailure("ChildName");
                }
                files.add(new ProjectChild(id, name, Document.MIME_TYPE_DIR.equals(cursor.getString(2))));
            }
        }
        return files;
    }

    // Read only the compiled dictionary tables. Never recurse into unrelated folders.
    private void copyDictionary(Uri tree, Path folder, List<ProjectChild> children) throws IOException {
        List<String> required = java.util.Arrays.asList("char_def.bin", "dict.da", "dict.vals",
            "dict.words", "dict.wordsidx", "matrix.mtx", "unk.bin", "metadata.json");
        long remaining = 256L * 1024 * 1024;
        byte[] buffer = new byte[64 * 1024];
        for (ProjectChild child : children) {
            if (child.directory || !required.contains(child.name)) {
                continue;
            }
            Uri source = DocumentsContract.buildDocumentUriUsingTree(tree, child.id);
            try (InputStream input = getContentResolver().openInputStream(source);
                 OutputStream output = Files.newOutputStream(folder.resolve(child.name),
                    StandardOpenOption.CREATE_NEW, StandardOpenOption.WRITE)) {
                if (input == null) {
                    throw new PickerFailure("Read:" + child.name);
                }
                for (int count; (count = input.read(buffer)) != -1;) {
                    remaining -= count;
                    if (remaining < 0) {
                        throw new PickerFailure("DictionarySize");
                    }
                    output.write(buffer, 0, count);
                }
            }
        }
    }

    private void copyProjectFromTree(Uri tree, Path folder, List<ProjectChild> children,
        Set<String> parents) throws IOException {
        for (ProjectChild child : children) {
            Path target = folder.resolve(child.name);
            if (child.directory) {
                if (!parents.add(child.id) || parents.size() > 128) {
                    throw new PickerFailure("Depth");
                }
                Files.createDirectory(target);
                copyProjectFromTree(tree, target, projectChildren(tree, child.id), parents);
                parents.remove(child.id);
            } else {
                Uri source = DocumentsContract.buildDocumentUriUsingTree(tree, child.id);
                try (InputStream input = getContentResolver().openInputStream(source)) {
                    if (input == null) {
                        throw new PickerFailure("Read:" + child.name);
                    }
                    Files.copy(input, target);
                }
            }
        }
    }

    private String mimeType(String name) {
        if (name.toLowerCase(Locale.ROOT).endsWith(".auris")) {
            return "application/x-auris-project";
        }
        int dot = name.lastIndexOf('.');
        String type = dot < 0 ? null : MimeTypeMap.getSingleton()
            .getMimeTypeFromExtension(name.substring(dot + 1).toLowerCase(Locale.ROOT));
        return type == null ? "application/octet-stream" : type;
    }

    private void copyProjectToTree(Path folder, Uri parent) throws IOException {
        try (DirectoryStream<Path> files = Files.newDirectoryStream(folder)) {
            for (Path file : files) {
                String name = file.getFileName().toString();
                if (name.equals(".auris-write.lock") || Files.isSymbolicLink(file)) {
                    continue;
                }
                boolean directory = Files.isDirectory(file);
                String mime = directory ? Document.MIME_TYPE_DIR : mimeType(name);
                Uri target = DocumentsContract.createDocument(getContentResolver(), parent, mime, name);
                if (target == null || !name.equals(documentName(target))) {
                    throw new PickerFailure("Rename:" + name);
                }
                if (directory) {
                    copyProjectToTree(file, target);
                } else {
                    try (OutputStream output = getContentResolver().openOutputStream(target, "w")) {
                        if (output == null) {
                            throw new PickerFailure("Write:" + name);
                        }
                        Files.copy(file, output);
                    }
                }
            }
        }
    }

    private String documentName(Uri document) throws IOException {
        try (Cursor cursor = getContentResolver().query(document, new String[] {
                Document.COLUMN_DISPLAY_NAME
            }, null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                return cursor.getString(0);
            }
        }
        throw new PickerFailure("ExportName");
    }

    /** Starts ChatGPT account operations and returns the current nonblocking session snapshot. */
    // The same notice is available after first sign-in from the account settings.
    public void showChatGptPlan(boolean automatic) {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed() || planDialog != null) return;
            android.content.SharedPreferences preferences = getSharedPreferences("chatgpt-ui", MODE_PRIVATE);
            if (automatic && preferences.getBoolean("welcome_shown", false)) return;

            AlertDialog.Builder builder = systemDialog(this);
            Context context = builder.getContext();
            ScrollView scroll = new ScrollView(context);
            LinearLayout content = new LinearLayout(context);
            content.setOrientation(LinearLayout.VERTICAL);
            int gap = Math.round(16 * getResources().getDisplayMetrics().density);
            content.setPadding(gap, gap, gap, gap);
            TextView title = new TextView(context);
            title.setAccessibilityHeading(true);
            title.setTextSize(20);
            TextView message = new TextView(context);
            message.setTextSize(16);
            message.setPadding(0, gap, 0, gap);
            Button manage = new Button(context);
            Button dismiss = new Button(context, null, android.R.attr.borderlessButtonStyle);
            content.addView(title);
            content.addView(message);
            for (Button button : new Button[]{manage, dismiss}) {
                button.setSingleLine(false);
                button.setAllCaps(false);
                button.setMinHeight(3 * gap);
                content.addView(button);
            }
            scroll.addView(content);
            AlertDialog target = builder.setView(scroll).create();
            planDialog = target;
            refreshPlanLanguage = () -> {
                try {
                    String tag = getResources().getConfiguration().getLocales().get(0).toLanguageTag();
                    org.json.JSONObject labels = new org.json.JSONObject(planLabels(tag));
                    title.setText(labels.getString("title"));
                    message.setText(labels.getString("message"));
                    manage.setText(labels.getString("manage"));
                    dismiss.setText(labels.getString("dismiss"));
                    String failure = labels.getString("failure");
                    manage.setOnClickListener(v -> {
                        if (openWebPage(ChatGptAuth.USAGE)) {
                            target.dismiss();
                        } else {
                            android.widget.Toast.makeText(this, failure, android.widget.Toast.LENGTH_SHORT).show();
                        }
                    });
                } catch (org.json.JSONException invalid) {
                    Log.w("Auris", "Invalid plan dialog labels");
                    if (target.isShowing()) target.dismiss();
                    planDialog = null;
                    refreshPlanLanguage = null;
                }
            };
            dismiss.setOnClickListener(v -> target.dismiss());
            target.setOnDismissListener(dialog -> {
                if (planDialog == dialog) {
                    planDialog = null;
                    refreshPlanLanguage = null;
                }
            });
            if (automatic) {
                target.setOnShowListener(dialog -> preferences.edit().putBoolean("welcome_shown", true).apply());
            }
            refreshPlanLanguage.run();
            if (planDialog == target) target.show();
        });
    }

    public String chatGpt(String action) {
        return ChatGptAuth.run(this, action);
    }

    public String readAgentCredential(String endpoint) {
        return AgentCredentials.read(this, endpoint);
    }

    public void writeAgentCredential(String endpoint, String credential) {
        AgentCredentials.write(this, endpoint, credential);
    }

    // Keep the default independent of the device until the user opts into system colours.
    private static int themeChoice(Context context) {
        int choice = context.getSharedPreferences("appearance", MODE_PRIVATE).getInt("theme", 0);
        return choice == 1 || choice == 2 ? choice : 0;
    }

    public void setAurisTheme(int choice) {
        if (choice < 0 || choice > 2) return;
        getSharedPreferences("appearance", MODE_PRIVATE).edit().putInt("theme", choice).apply();
        runOnUiThread(this::publishTextConfiguration);
    }

    private static boolean isDarkMode(Context context) {
        switch (themeChoice(context)) {
            case 1: return false;
            case 2: return (context.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
                    != Configuration.UI_MODE_NIGHT_NO;
            default: return true;
        }
    }

    // The Activity handles uiMode without restarting. Resolve the theme for each
    // new dialog, keeping any in-progress IME composition in the existing one.
    static AlertDialog.Builder systemDialog(Context context) {
        int theme = isDarkMode(context)
                ? android.R.style.Theme_Material_Dialog_Alert
                : android.R.style.Theme_Material_Light_Dialog_Alert;
        return new AlertDialog.Builder(context, theme);
    }

    public void selectTranscript(String value, String titleData, String closeData, String failureData) {
        final java.util.function.Supplier<String> title, close, failure;
        try {
            title = dialogLabel(titleData);
            close = dialogLabel(closeData);
            failure = dialogLabel(failureData);
        } catch (org.json.JSONException invalid) {
            return;
        }
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed() || actionDialog != null) return;
            AlertDialog.Builder builder = systemDialog(this);
            android.widget.TextView text = new android.widget.TextView(builder.getContext()) {
                @Override
                public boolean onTextContextMenuItem(int id) {
                    if (id != android.R.id.copy) return super.onTextContextMenuItem(id);
                    int a = getSelectionStart();
                    int b = getSelectionEnd();
                    if (a < 0 || b < 0 || a == b) return false;
                    String selected = getText().subSequence(Math.min(a, b), Math.max(a, b)).toString();
                    if (!copyPrivateText(selected)) {
                        android.widget.Toast.makeText(SketchActivity.this, failure.get(),
                                android.widget.Toast.LENGTH_SHORT).show();
                    } else {
                        clearFocus();
                    }
                    return true;
                }
            };
            int padding = Math.round(20 * getResources().getDisplayMetrics().density);
            text.setPadding(padding, padding, padding, padding);
            text.setTextSize(16);
            text.setTextIsSelectable(true);
            text.setText(value);
            android.widget.ScrollView scroll = new android.widget.ScrollView(builder.getContext());
            scroll.addView(text);
            AlertDialog transcript = builder
                    .setTitle(title.get())
                    .setView(scroll)
                    .setPositiveButton(close.get(), null)
                    .create();
            showActionDialog(transcript, title, close);
        });
    }

    // NativeActivity owns the surface input queue. Give the focused composer a
    // separate input connection so Japanese composition and selection stay native.
    private android.widget.PopupWindow composer;
    private Runnable refreshComposerMetrics;
    private java.util.function.Consumer<int[]> applyComposerColors;

    private static native int[] composerColors(boolean dark);

    private void refreshComposerColors(boolean dark) {
        if (applyComposerColors != null) applyComposerColors.accept(composerColors(dark));
    }

    private static void tintComposerButton(android.widget.TextView button, int ink, int fill) {
        button.setTextColor(ink);
        ((android.graphics.drawable.GradientDrawable) button.getBackground()).setColor(fill);
    }

    private static native void requestBriefSuggestion(long id, String draft);
    private static long nextBriefRequest;
    private java.util.function.BiConsumer<Long, String> briefResult;

    public void showBriefSuggestion(long id, String suffix) {
        runOnUiThread(() -> {
            if (briefResult != null) briefResult.accept(id, suffix);
        });
    }

    // Preserve line-based sizing on editable fields, including compact IME layouts.
    private void minimumTouchTarget(TextView view) {
        int size = Math.round(48 * getResources().getDisplayMetrics().density);
        view.setMinimumWidth(Math.max(size, view.getMinimumWidth()));
        view.setMinimumHeight(Math.max(size, view.getMinimumHeight()));
    }

    private Runnable refreshComposerLanguage;
    private Runnable refreshDialogLanguage;

    private String translationCode(org.json.JSONObject labels, String fallback) {
        java.util.Locale locale = getResources().getConfiguration().getLocales().get(0);
        if (labels.has(locale.toLanguageTag())) return locale.toLanguageTag();
        return labels.has(locale.getLanguage()) ? locale.getLanguage() : fallback;
    }

    public void focusComposer(String current, String catalogue, boolean search) {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed() || composer != null) {
                finishTextInput(false, "");
                return;
            }
            final float density = getResources().getDisplayMetrics().density;
            final int pad = Math.round(8 * density);
            android.widget.LinearLayout row = new android.widget.LinearLayout(this);
            row.setGravity(android.view.Gravity.CENTER_VERTICAL);
            row.setPadding(pad, pad, pad, pad);

            EditText input = new EditText(this);
            input.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE);
            if (search) {
                input.setSingleLine(true);
                input.setImeOptions(android.view.inputmethod.EditorInfo.IME_ACTION_DONE);
                input.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
            } else {
                input.setMinLines(2);
                input.setMaxLines(4);
            }
            input.setImeOptions(input.getImeOptions()
                    | android.view.inputmethod.EditorInfo.IME_FLAG_NO_EXTRACT_UI
                    | android.view.inputmethod.EditorInfo.IME_FLAG_NO_FULLSCREEN);
            input.setVerticalScrollBarEnabled(!search);
            input.setTextSize(16);
            minimumTouchTarget(input);
            input.setText(current);
            input.setSelection(input.length());
            row.addView(input, new android.widget.LinearLayout.LayoutParams(0, -2, 1));
            android.widget.Button send = new android.widget.Button(this);

            send.setAllCaps(false);
            android.graphics.drawable.GradientDrawable background = new android.graphics.drawable.GradientDrawable();
            background.setCornerRadius(24 * density);
            send.setBackground(background);
            send.setSingleLine(true);
            send.setEllipsize(android.text.TextUtils.TruncateAt.END);
            minimumTouchTarget(send);
            row.addView(send, new android.widget.LinearLayout.LayoutParams(-2, -2));
            android.widget.LinearLayout options = new android.widget.LinearLayout(this);
            android.widget.LinearLayout panel = new android.widget.LinearLayout(this) {
                @Override protected void onMeasure(int widthSpec, int heightSpec) {
                    int width = MeasureSpec.getSize(widthSpec);
                    int height = MeasureSpec.getSize(heightSpec);
                    float scale = getResources().getDisplayMetrics().density;
                    // Measure the space above the keyboard again after rotation or IME changes.
                    boolean shortWindow = MeasureSpec.getMode(heightSpec) != MeasureSpec.UNSPECIFIED
                            && height < Math.max(220 * scale, 6 * input.getLineHeight());
                    boolean beside = shortWindow && width >= 480 * scale;
                    setOrientation(beside ? HORIZONTAL : VERTICAL);
                    setGravity(android.view.Gravity.START | android.view.Gravity.CENTER_VERTICAL);
                    // The suggestion strip can be narrower than the Activity in split
                    // mode. Reflow existing command buttons as the divider moves.
                    int optionWidth = Math.max(1, Math.round(width * (beside ? 0.4f : 0.8f)));
                    for (int i = 0; i < options.getChildCount(); i++) {
                        TextView option = (TextView)options.getChildAt(i);
                        if (option.getMaxWidth() != optionWidth) option.setMaxWidth(optionWidth);
                    }
                    int available = height;
                    for (int i = 0; i < getChildCount(); i++) {
                        android.view.View child = getChildAt(i);
                        LayoutParams params = (LayoutParams)child.getLayoutParams();
                        params.width = beside ? (child == row ? 0 : width * 2 / 5) : -1;
                        params.weight = beside && child == row ? 1 : 0;
                        params.height = -2;
                        if (shortWindow && !beside && child != row && child.getVisibility() != GONE) {
                            params.height = Math.min(height / 3, Math.round(56 * scale));
                            available -= params.height;
                        }
                    }
                    int limit = Math.round(width * (beside ? 0.24f : 0.4f));
                    if (send.getMaxWidth() != limit) send.setMaxWidth(limit);
                    if (!search) {
                        int lines = shortWindow ? Math.max(1, Math.min(4, (available - row.getPaddingTop() - row.getPaddingBottom()
                                - input.getCompoundPaddingTop() - input.getCompoundPaddingBottom())
                                / Math.max(1, input.getLineHeight()))) : 4;
                        int minimum = shortWindow ? 1 : 2;
                        if (input.getMinLines() != minimum) input.setMinLines(minimum);
                        if (input.getMaxLines() != lines) input.setMaxLines(lines);
                    }
                    super.onMeasure(widthSpec, heightSpec);
                }
            };
            panel.setOrientation(android.widget.LinearLayout.VERTICAL);
            android.widget.HorizontalScrollView suggestions = new android.widget.HorizontalScrollView(this);
            suggestions.addView(options);
            panel.addView(suggestions, -1, -2);
            panel.addView(row, -1, -2);
            android.widget.PopupWindow bar = new android.widget.PopupWindow(panel, -1, -2, true);
            final int[] colors = new int[6];
            java.util.List<String[]> entries = new java.util.ArrayList<>();
            final org.json.JSONObject translations;
            final String fallback;
            try {
                org.json.JSONObject data = new org.json.JSONObject(catalogue);
                translations = data.getJSONObject("labels");
                fallback = data.getString("fallback");
                org.json.JSONArray list = data.getJSONArray("commands");
                for (int i = 0; i < list.length(); i++) {
                    entries.add(new String[]{list.getString(i), ""});
                }
            } catch (org.json.JSONException invalid) {
                finishTextInput(false, "");
                return;
            }
            class Labels {
                org.json.JSONObject active;
                Runnable updateAssist;

                void refresh() {
                    org.json.JSONObject next = translations.optJSONObject(translationCode(translations, fallback));
                    if (active == next) return;
                    active = next;
                    input.setHint(active.optString("hint"));
                    send.setText(active.optString("action"));
                    if (updateAssist != null) updateAssist.run();
                    org.json.JSONArray descriptions = active.optJSONArray("descriptions");
                    for (int i = 0; i < entries.size(); i++) {
                        entries.get(i)[1] = descriptions.optString(i);
                    }
                    // Rebind in place, keeping the scroll offset and the current IME session.
                    for (int i = 0; i < options.getChildCount(); i++) {
                        TextView option = (TextView)options.getChildAt(i);
                        label(option, (String[])option.getTag());
                    }
                    if (bar.isShowing()) bar.update();
                }

                void label(TextView option, String[] entry) {
                    option.setText(entry[0].trim() + "\n" + entry[1]);
                }
            }
            Labels labels = new Labels();
            labels.refresh();
            refreshComposerLanguage = labels::refresh;
            class CommandFilter implements android.text.TextWatcher {
                final CommandSuggestions matches = new CommandSuggestions(entries);

                void append() {
                    int before = options.getChildCount();
                    int count = matches.append(this::bind);
                    if (count > before && bar.isShowing()) bar.update();
                }

                void bind(int index, String[] entry) {
                    TextView option = choice(index);
                    option.setTag(entry);
                    labels.label(option, entry);
                    option.setVisibility(android.view.View.VISIBLE);
                }

                public void beforeTextChanged(CharSequence s, int start, int count, int after) {}
                public void onTextChanged(CharSequence s, int start, int before, int count) {}

                private android.widget.TextView choice(int index) {
                    if (index < options.getChildCount()) {
                        return (android.widget.TextView)options.getChildAt(index);
                    }
                    Button option = new Button(input.getContext(), null, android.R.attr.borderlessButtonStyle);
                    option.setAllCaps(false);
                    option.setSingleLine(false);
                    option.setFocusable(true);

                    option.setTextSize(14);
                    option.setGravity(android.view.Gravity.CENTER_VERTICAL);
                    float density = getResources().getDisplayMetrics().density;
                    int pad = Math.round(8 * density);
                    option.setPadding(pad, pad, pad, pad);
                    android.graphics.drawable.GradientDrawable pill = new android.graphics.drawable.GradientDrawable();
                    pill.setCornerRadius(14 * density);
                    option.setBackground(pill);
                    tintComposerButton(option, colors[1], colors[3]);
                    minimumTouchTarget(option);
                    option.setOnClickListener(v -> {
                        input.setText(((String[])v.getTag())[0]);
                        input.setSelection(input.length());
                    });
                    android.widget.LinearLayout.LayoutParams layout = new android.widget.LinearLayout.LayoutParams(-2, -2);
                    layout.setMargins(pad, pad, 0, 0);
                    options.addView(option, layout);
                    return option;
                }

                public void afterTextChanged(android.text.Editable s) {
                    if (search) {
                        previewSearch(s.toString());
                        return;
                    }
                    matches.reset(s.toString());
                    int count = matches.append(this::bind);
                    for (int i = count; i < options.getChildCount(); i++) {
                        options.getChildAt(i).setVisibility(android.view.View.GONE);
                    }
                    suggestions.setVisibility(count > 0 ? android.view.View.VISIBLE : android.view.View.GONE);
                    suggestions.scrollTo(0, 0);
                    if (bar.isShowing()) bar.update();
                }
            }
            CommandFilter filter = new CommandFilter();
            suggestions.setOnScrollChangeListener((v, x, y, oldX, oldY) -> {
                // Bind the next batch within one viewport of the end.
                if (x > oldX && x + 2 * v.getWidth() >= options.getWidth()) filter.append();
            });
            final Button assist = labels.active.optString("suggest").isEmpty() ? null : new Button(this);
            if (assist != null) {
                assist.setAllCaps(false);
                assist.setMaxLines(3);
                assist.setEllipsize(android.text.TextUtils.TruncateAt.END);
                assist.setAccessibilityLiveRegion(android.view.View.ACCESSIBILITY_LIVE_REGION_POLITE);
                android.graphics.drawable.GradientDrawable pill = new android.graphics.drawable.GradientDrawable();
                pill.setCornerRadius(22 * density);
                assist.setBackground(pill);
                minimumTouchTarget(assist);
                assist.setPadding(pad, pad, pad, pad);
                panel.addView(assist, 0, new android.widget.LinearLayout.LayoutParams(-1, -2));
                class Brief implements android.text.TextWatcher {
                    long request;
                    String suffix;
                    boolean atEnd() {
                        return input.getSelectionStart() == input.length()
                            && input.getSelectionEnd() == input.length()
                            && android.view.inputmethod.BaseInputConnection.getComposingSpanStart(input.getText()) < 0;
                    }
                    void reset() {
                        if (request != 0) requestBriefSuggestion(request, "");
                        request = 0;
                        suffix = null;
                        assist.setContentDescription(null);
                        assist.setText(labels.active.optString("suggest"));
                    }
                    public void beforeTextChanged(CharSequence s, int start, int count, int after) {}
                    public void onTextChanged(CharSequence s, int start, int before, int count) {}
                    public void afterTextChanged(android.text.Editable s) {
                        reset();
                        int n = Character.codePointCount(s, 0, s.length());
                        String trimmed = s.toString().trim();
                        boolean eligible = n >= 4 && n <= 2048 && !trimmed.isEmpty() && !trimmed.startsWith("/");
                        assist.setVisibility(eligible ? android.view.View.VISIBLE : android.view.View.GONE);
                        if (bar.isShowing()) bar.update();
                    }
                    void tap() {
                        if (request != 0) { reset(); return; }
                        if (!atEnd()) {
                            android.widget.Toast.makeText(SketchActivity.this, labels.active.optString("confirm"),
                                    android.widget.Toast.LENGTH_SHORT).show();
                            return;
                        }
                        if (suffix != null) {
                            input.append(suffix);
                            input.setSelection(input.length());
                        } else {
                            request = ++nextBriefRequest;
                            assist.setContentDescription(getString(android.R.string.cancel));
                            assist.setText("...  \u00d7");
                            requestBriefSuggestion(request, input.getText().toString());
                        }
                    }
                    void result(long id, String value) {
                        if (id != request || composer != bar) return;
                        request = 0;
                        if (!atEnd()) { reset(); return; }
                        suffix = value.isEmpty() ? null : value;
                        assist.setContentDescription(null);
                        assist.setText(suffix == null ? "\u21bb " + labels.active.optString("suggest") : "+ " + suffix);
                        bar.update();
                    }
                }
                Brief brief = new Brief();
                labels.updateAssist = () -> {
                    if (brief.request != 0) {
                        assist.setContentDescription(getString(android.R.string.cancel));
                    } else if (brief.suffix == null) {
                        assist.setText(labels.active.optString("suggest"));
                    }
                };
                briefResult = brief::result;
                assist.setOnClickListener(v -> brief.tap());
                input.addTextChangedListener(brief);
                brief.afterTextChanged(input.getText());
            }
            input.addTextChangedListener(filter);
            filter.afterTextChanged(input.getText());
            if (search) {
                input.setOnEditorActionListener((v, id, event) -> {
                    if (id != android.view.inputmethod.EditorInfo.IME_ACTION_DONE) return false;
                    bar.dismiss();
                    return true;
                });
            }
            // Search results also need to clear the native bar above the IME.
            panel.addOnLayoutChangeListener((v, l, t, r, b, oldL, oldT, oldR, oldB) -> {
                if (composer == bar) {
                    float scale = v.getResources().getDisplayMetrics().density;
                    composerHeight((int)Math.ceil((b - t) / scale));
                }
            });
            composer = bar;
            // Keep the same EditText, selection and IME session across configuration changes.
            refreshComposerMetrics = () -> {
                float scale = getResources().getDisplayMetrics().density;
                int gap = Math.round(8 * scale);
                int target = Math.round(48 * scale);
                input.setMinimumHeight(target);
                input.setMinimumWidth(target);
                send.setMinimumHeight(target);
                send.setMinimumWidth(target);
                row.setPadding(gap, gap, gap, gap);
                background.setCornerRadius(24 * scale);
                input.setTextSize(16);
                send.setTextSize(14);
                if (assist != null) {
                    assist.setMinimumHeight(target);
                    assist.setMinimumWidth(target);
                    assist.setTextSize(14);
                    assist.setPadding(gap, gap, gap, gap);
                }
                for (int i = 0; i < options.getChildCount(); i++) {
                    TextView option = (TextView)options.getChildAt(i);
                    option.setMinimumHeight(target);
                    option.setMinimumWidth(target);
                    option.setTextSize(14);
                    option.setPadding(gap, gap, gap, gap);
                    android.widget.LinearLayout.LayoutParams params =
                            (android.widget.LinearLayout.LayoutParams)option.getLayoutParams();
                    params.setMargins(gap, gap, 0, 0);
                    option.setLayoutParams(params);
                }
                panel.requestLayout();
                if (bar.isShowing()) bar.update();
            };
            bar.setOutsideTouchable(true);
            bar.setTouchModal(false);
            android.graphics.drawable.ColorDrawable popupBackground =
                    new android.graphics.drawable.ColorDrawable();
            bar.setBackgroundDrawable(popupBackground);
            applyComposerColors = palette -> {
                System.arraycopy(palette, 0, colors, 0, colors.length);
                popupBackground.setColor(colors[0]);
                row.setBackgroundColor(colors[0]);
                input.setTextColor(colors[1]);
                input.setHintTextColor(colors[2]);
                input.setBackgroundTintList(android.content.res.ColorStateList.valueOf(colors[2]));
                tintComposerButton(send, colors[5], colors[4]);
                if (assist != null) tintComposerButton(assist, colors[1], colors[3]);
                for (int i = 0; i < options.getChildCount(); i++) {
                    tintComposerButton((android.widget.TextView) options.getChildAt(i), colors[1], colors[3]);
                }
            };
            refreshComposerColors(isDarkMode(this));
            bar.setInputMethodMode(android.widget.PopupWindow.INPUT_METHOD_NEEDED);
            bar.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE
                | WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE);
            boolean[] submitted = {false};
            send.setOnClickListener(v -> {
                submitted[0] = true;
                bar.dismiss();
            });
            bar.setOnDismissListener(() -> {
                composer = null;
                refreshComposerLanguage = null;
                refreshComposerMetrics = null;
                applyComposerColors = null;
                if (briefResult != null) requestBriefSuggestion(0, "");
                briefResult = null;
                finishTextInput(true, (search ? "" : submitted[0] ? "S" : "D") + input.getText().toString());
            });
            if (!search) {
                // Offer the same actions while accessibility focus stays in the editor.
                // The APK packager links resources without generating a Java R class.
                int submitId = getResources().getIdentifier("composer_submit", "id", getPackageName());
                int draftId = getResources().getIdentifier("composer_keep_draft", "id", getPackageName());
                input.setAccessibilityDelegate(new android.view.View.AccessibilityDelegate() {
                    @Override public void onInitializeAccessibilityNodeInfo(android.view.View host,
                            android.view.accessibility.AccessibilityNodeInfo info) {
                        super.onInitializeAccessibilityNodeInfo(host, info);
                        if (composer != bar || !bar.isShowing()) return;
                        String draft = labels.active.optString("keepDraft");
                        if (draftId != 0 && !draft.isEmpty()) {
                            info.addAction(new android.view.accessibility.AccessibilityNodeInfo
                                .AccessibilityAction(draftId, draft));
                        }
                        if (submitId != 0 && send.isEnabled() && send.length() > 0) {
                            info.addAction(new android.view.accessibility.AccessibilityNodeInfo
                                .AccessibilityAction(submitId, send.getText()));
                        }
                    }

                    @Override public boolean performAccessibilityAction(android.view.View host,
                            int action, Bundle args) {
                        if (action != 0 && (action == submitId || action == draftId)) {
                            if (composer != bar || !bar.isShowing()) return false;
                            if (action == submitId) return send.isEnabled() && send.performClick();
                            bar.dismiss();
                            return true;
                        }
                        return super.performAccessibilityAction(host, action, args);
                    }
                });
            }
            bar.showAtLocation(getWindow().getDecorView(), android.view.Gravity.BOTTOM, 0, 0);
            input.requestFocus();
            input.post(() -> {
                if (bar.isShowing()) getSystemService(android.view.inputmethod.InputMethodManager.class)
                    .showSoftInput(input, android.view.inputmethod.InputMethodManager.SHOW_IMPLICIT);
            });
        });
    }

    // With a landscape keyboard the stock title and button panels can leave
    // the custom view zero pixels. Measure again when the IME or rotation changes.
    private AlertDialog multilineDialog(AlertDialog.Builder builder, java.util.function.Supplier<String> title, EditText input) {
        Context context = builder.getContext();
        float density = getResources().getDisplayMetrics().density;
        int gap = Math.round(8 * density);
        TextView description = new TextView(context);
        description.setText(title.get());
        input.setId(android.view.View.generateViewId());
        description.setLabelFor(input.getId());
        description.setTextSize(16);
        description.setPadding(gap, gap, gap, gap);
        ScrollView help = new ScrollView(context);
        help.addView(description);
        help.setVerticalScrollBarEnabled(true);
        help.setScrollbarFadingEnabled(false);
        input.setGravity(android.view.Gravity.TOP | android.view.Gravity.START);
        input.setMaxLines(8);
        input.setImeOptions(android.view.inputmethod.EditorInfo.IME_FLAG_NO_EXTRACT_UI);
        LinearLayout actions = new LinearLayout(context);
        actions.setGravity(android.view.Gravity.END);
        Button cancel = new Button(context, null, android.R.attr.borderlessButtonStyle);
        cancel.setText(android.R.string.cancel);
        Button accept = new Button(context, null, android.R.attr.borderlessButtonStyle);
        accept.setText(android.R.string.ok);
        refreshDialogLanguage = () -> {
            description.setText(title.get());
            cancel.setText(getString(android.R.string.cancel));
            accept.setText(getString(android.R.string.ok));
        };
        minimumTouchTarget(cancel);
        minimumTouchTarget(accept);
        actions.addView(cancel);
        actions.addView(accept);
        android.widget.HorizontalScrollView actionStrip = new android.widget.HorizontalScrollView(context);
        actionStrip.setFillViewport(true);
        actionStrip.setScrollbarFadingEnabled(false);
        actionStrip.addView(actions);
        LinearLayout panel = new LinearLayout(context) {
            @Override
            protected void onMeasure(int widthSpec, int heightSpec) {
                int height = MeasureSpec.getSize(heightSpec);
                boolean compact = MeasureSpec.getMode(heightSpec) != MeasureSpec.UNSPECIFIED
                    && height < 240 * density && MeasureSpec.getSize(widthSpec) >= 400 * density;
                // Measure translated labels at the current font scale. Stack only if both
                // touch targets fit above the keyboard, otherwise allow horizontal scrolling.
                int available = Math.max(0, MeasureSpec.getSize(widthSpec) - getPaddingLeft() - getPaddingRight());
                int limit = compact ? available / 2 : available;
                boolean stack = false;
                if (MeasureSpec.getMode(widthSpec) != MeasureSpec.UNSPECIFIED) {
                    int natural = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
                    cancel.measure(natural, natural);
                    accept.measure(natural, natural);
                    int rows = cancel.getMeasuredHeight() + accept.getMeasuredHeight();
                    stack = (compact || cancel.getMeasuredWidth() + accept.getMeasuredWidth() > limit)
                        && rows + (compact ? 0 : input.getMinimumHeight() + height / 3) <= height;
                }
                actions.setOrientation(stack ? VERTICAL : HORIZONTAL);
                setOrientation(compact ? HORIZONTAL : VERTICAL);
                setGravity(android.view.Gravity.CENTER_VERTICAL);
                LinearLayout.LayoutParams label = (LinearLayout.LayoutParams) help.getLayoutParams();
                LinearLayout.LayoutParams field = (LinearLayout.LayoutParams) input.getLayoutParams();
                label.width = compact ? 0 : LayoutParams.MATCH_PARENT;
                label.weight = compact ? 2 : 0;
                label.height = LayoutParams.WRAP_CONTENT;
                if (!compact && height > 0) {
                    help.measure(widthSpec, MeasureSpec.makeMeasureSpec(height / 3, MeasureSpec.AT_MOST));
                    label.height = help.getMeasuredHeight();
                }
                field.width = compact ? 0 : LayoutParams.MATCH_PARENT;
                // Let long drafts shrink and scroll before pushing the actions off screen.
                field.weight = compact ? 3 : 1;
                LinearLayout.LayoutParams buttons = (LinearLayout.LayoutParams) actionStrip.getLayoutParams();
                buttons.width = LayoutParams.MATCH_PARENT;
                if (compact) {
                    int naturalWidth = stack ? Math.max(cancel.getMeasuredWidth(), accept.getMeasuredWidth())
                        : cancel.getMeasuredWidth() + accept.getMeasuredWidth();
                    buttons.width = Math.min(naturalWidth, limit);
                }
                field.height = LayoutParams.WRAP_CONTENT;
                int lines = compact ? 3 : 8;
                if (input.getMaxLines() != lines) input.setMaxLines(lines);
                super.onMeasure(widthSpec, heightSpec);
            }
        };
        panel.setPadding(gap, 0, gap, 0);
        panel.addView(help);
        panel.addView(input);
        panel.addView(actionStrip, LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        AlertDialog dialog = builder.setView(panel).create();
        cancel.setOnClickListener(v -> dialog.cancel());
        accept.setOnClickListener(v -> {
            textDialog = null;
            dialog.dismiss();
            finishTextInput(true, input.getText().toString());
        });
        return dialog;
    }

    // Keep one IME connection across notes. Replacing the window for every
    // syllable can leave Android showing a non-interactive keyboard snapshot.
    private EditText advancingLyric;

    // Called only when Rust finished accepting a lyric without a follow-up
    // request (for example, when the project changed during editing).
    public void endLyricAdvance() {
        runOnUiThread(() -> {
            if (advancingLyric != null && textDialog != null) {
                AlertDialog previous = textDialog;
                advancingLyric = null;
                textDialog = null;
                previous.dismiss();
            }
        });
    }

    private void bindLyric(AlertDialog target, EditText input, String current, boolean hasNext) {
        advancingLyric = null;
        input.setText(current);
        input.selectAll();
        input.setImeOptions(hasNext ? android.view.inputmethod.EditorInfo.IME_ACTION_NEXT
                                     : android.view.inputmethod.EditorInfo.IME_ACTION_DONE);
        android.widget.Button ok = target.getButton(AlertDialog.BUTTON_POSITIVE);
        ok.setText(inputAction(input));
        ok.setEnabled(true);
        ok.setOnClickListener(v -> {
            if (target != textDialog || !ok.isEnabled()) return;
            ok.setEnabled(false);
            String value = input.getText().toString();
            if (hasNext) {
                advancingLyric = input;
            } else {
                textDialog = null;
                target.dismiss();
            }
            finishTextInput(true, value);
        });
        // Some keyboards pass Enter through while a candidate is still
        // composing. Consume the complete press even if the span clears on key-up.
        boolean[] composingPress = {false};
        input.setOnEditorActionListener((v, action, event) -> {
            boolean composing = android.view.inputmethod.BaseInputConnection
                .getComposingSpanStart(input.getText()) >= 0;
            if (event != null) {
                int key = event.getKeyCode();
                if (key != KeyEvent.KEYCODE_ENTER && key != KeyEvent.KEYCODE_NUMPAD_ENTER) return false;
                if (event.getAction() == KeyEvent.ACTION_DOWN && event.getRepeatCount() == 0) {
                    composingPress[0] = composing;
                }
                if (event.getAction() != KeyEvent.ACTION_UP || event.isCanceled()) return true;
                if (composingPress[0]) {
                    composingPress[0] = false;
                    composing = true;
                }
            } else if (action != android.view.inputmethod.EditorInfo.IME_ACTION_NEXT
                    && action != android.view.inputmethod.EditorInfo.IME_ACTION_DONE) {
                return false;
            }
            // Predictive keyboards can keep an ordinary word marked as
            // composing even after an explicit Next or Done action.
            if (event != null && composing) {
                input.clearComposingText();
                return true;
            }
            if (ok.isEnabled()) ok.performClick();
            return true;
        });
        if (input.hasWindowFocus()) {
            getSystemService(android.view.inputmethod.InputMethodManager.class).restartInput(input);
        }
    }

    private java.util.function.Supplier<String> dialogLabel(String catalogue)
            throws org.json.JSONException {
        org.json.JSONObject data = new org.json.JSONObject(catalogue);
        org.json.JSONObject labels = data.getJSONObject("labels");
        String fallback = data.getString("fallback");
        return () -> labels.optString(translationCode(labels, fallback));
    }

    public void requestTextInput(String title, String current, boolean multiline, boolean secret,
                                 boolean lyric, boolean hasNext) {
        try {
            showTextInput(dialogLabel(title), current, multiline, secret, lyric, hasNext, null);
        } catch (org.json.JSONException invalid) {
            finishTextInput(false, "");
        }
    }

    public void requestMidiNote(String title, String current, String hint) {
        try {
            showTextInput(dialogLabel(title), current, false, false, false, false, dialogLabel(hint));
        } catch (org.json.JSONException invalid) {
            finishTextInput(false, "");
        }
    }

    private static native String nextFieldLabel(String localeTag);

    private String inputAction(EditText input) {
        int action = input.getImeOptions() & android.view.inputmethod.EditorInfo.IME_MASK_ACTION;
        if (action == android.view.inputmethod.EditorInfo.IME_ACTION_NEXT) {
            return nextFieldLabel(getResources().getConfiguration().getLocales().get(0).toLanguageTag());
        }
        return getString(android.R.string.ok);
    }

    private Runnable dialogRefresh(AlertDialog target, EditText input,
                                   java.util.function.Supplier<String> label,
                                   java.util.function.Supplier<String> midiHint) {
        return () -> {
            if (target != textDialog || !target.isShowing()) return;
            String updated = label.get();
            int split = updated.indexOf('\n');
            String heading = split < 0 ? updated : updated.substring(0, split);
            target.setTitle(heading);
            input.setHint(heading);
            if (split >= 0) target.setMessage(updated.substring(split + 1));
            if (midiHint != null && input.getError() != null) input.setError(midiHint.get());
            target.getButton(AlertDialog.BUTTON_NEGATIVE).setText(getString(android.R.string.cancel));
            target.getButton(AlertDialog.BUTTON_POSITIVE).setText(inputAction(input));
        };
    }

    private void showTextInput(java.util.function.Supplier<String> label, String current,
                               boolean multiline, boolean secret, boolean lyric, boolean hasNext,
                               java.util.function.Supplier<String> midiHint) {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed()) {
                finishTextInput(false, "");
                return;
            }
            String title = label.get();
            if (advancingLyric != null && textDialog != null) {
                if (lyric && title.indexOf('\n') < 0 && textDialog.isShowing()) {
                    textDialog.setTitle(title);
                    advancingLyric.setHint(title);
                    textDialog.setMessage(null);
                    refreshDialogLanguage = dialogRefresh(textDialog, advancingLyric, label, null);
                    bindLyric(textDialog, advancingLyric, current, hasNext);
                    return;
                }
                AlertDialog previous = textDialog;
                advancingLyric = null;
                textDialog = null;
                previous.dismiss();
            }
            AlertDialog.Builder builder = systemDialog(this);
            EditText input = new EditText(builder.getContext());
            minimumTouchTarget(input);
            int variant = multiline
                ? InputType.TYPE_TEXT_FLAG_MULTI_LINE | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
                : InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            if (secret) {
                variant |= InputType.TYPE_TEXT_VARIATION_PASSWORD;
                input.setImportantForAutofill(android.view.View.IMPORTANT_FOR_AUTOFILL_NO);
            }
            input.setInputType(midiHint != null ? InputType.TYPE_CLASS_NUMBER
                                                : InputType.TYPE_CLASS_TEXT | variant);
            if (midiHint != null) {
                input.setImeOptions(android.view.inputmethod.EditorInfo.IME_ACTION_DONE
                    | android.view.inputmethod.EditorInfo.IME_FLAG_NO_EXTRACT_UI);
                input.setSelectAllOnFocus(true);
            }
            if (lyric) {
                input.setSingleLine(true);
                input.setSelectAllOnFocus(true);
            }
            input.setText(current);
            input.setSelection(input.length());
            if (multiline) {
                textDialog = multilineDialog(builder, label, input);
            } else {
                FrameLayout content = new FrameLayout(builder.getContext());
                int padding = Math.round(20 * getResources().getDisplayMetrics().density);
                content.setPadding(padding, 0, padding, 0);
                content.addView(input);
                // Keep a validation explanation in the scrollable message area.
                int detail = title.indexOf('\n');
                input.setHint(detail < 0 ? title : title.substring(0, detail));
                textDialog = builder
                    .setTitle(detail < 0 ? title : title.substring(0, detail))
                    .setMessage(detail < 0 ? null : title.substring(detail + 1))
                    .setView(content)
                    .setNegativeButton(android.R.string.cancel, null)
                    .setPositiveButton(android.R.string.ok, (d, which) -> {
                        textDialog = null;
                        finishTextInput(true, input.getText().toString());
                    })
                    .create();
                refreshDialogLanguage = dialogRefresh(textDialog, input, label, midiHint);
            }
            textDialog.setOnDismissListener(dialog -> {
                if (textDialog == null || textDialog == dialog) refreshDialogLanguage = null;
                if (textDialog == dialog) {
                    textDialog = null;
                    boolean pending = advancingLyric == null;
                    advancingLyric = null;
                    if (pending) finishTextInput(false, "");
                }
            });
            input.requestFocus();
            if (secret) {
                textDialog.getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
            }
            textDialog.getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE);
            textDialog.show();
            if (lyric) bindLyric(textDialog, input, current, hasNext);
            if (midiHint != null) {
                AlertDialog target = textDialog;
                android.widget.Button ok = target.getButton(AlertDialog.BUTTON_POSITIVE);
                ok.setOnClickListener(v -> {
                    if (target != textDialog) return;
                    int note;
                    try {
                        note = Integer.parseInt(input.getText().toString());
                    } catch (NumberFormatException invalid) {
                        note = -1;
                    }
                    if (note < 0 || note > 127) {
                        input.setError(midiHint.get());
                        input.selectAll();
                        return;
                    }
                    textDialog = null;
                    finishTextInput(true, Integer.toString(note));
                    target.dismiss();
                });
                input.setOnEditorActionListener((v, id, event) -> {
                    if (id != android.view.inputmethod.EditorInfo.IME_ACTION_DONE) return false;
                    ok.performClick();
                    return true;
                });
                input.selectAll();
            }
        });
    }

    private long backTarget;
    private Object backCallback;
    private static native void activateAccessibleControl(long token, int action);
    private static native void adjustAccessibleControl(long token, int action, float value);
    private long accessTokenForScreen;
    private FrameLayout accessLayer;

    // GPUI handles ordinary touches. These transparent peers supply Android's
    // accessibility tree with the clipped bounds and labels of the same controls.
    private final class AccessiblePeer extends android.view.View {
        final long token;
        final int action;

        final boolean textOnly;
        int scrollRegion;
        boolean slider;
        float minimum, maximum, current, step;
        boolean canScrollUp, canScrollDown;

        AccessiblePeer(long token, int action, boolean textOnly, boolean live) {
            super(SketchActivity.this);
            this.token = token;
            this.action = action;
            this.textOnly = textOnly;
            setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_YES);
            if (textOnly) {
                if (live) setAccessibilityLiveRegion(ACCESSIBILITY_LIVE_REGION_POLITE);
                return;
            }
            setOnClickListener(v -> {
                if (accessTokenForScreen == token && accessLayer != null && isShown()) {
                    activateAccessibleControl(token, action);
                }
            });
        }

        @Override public CharSequence getAccessibilityClassName() {
            if (slider) return android.widget.SeekBar.class.getName();
            return textOnly ? android.widget.TextView.class.getName() : Button.class.getName();
        }

        @Override public void onInitializeAccessibilityNodeInfo(
                android.view.accessibility.AccessibilityNodeInfo info) {
            super.onInitializeAccessibilityNodeInfo(info);
            if (slider) {
                info.setRangeInfo(AccessibilityNodeInfo.RangeInfo.obtain(
                        AccessibilityNodeInfo.RangeInfo.RANGE_TYPE_FLOAT, minimum, maximum, current));
                info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS);
                if (current > minimum) info.addAction(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD);
                if (current < maximum) info.addAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD);
                return;
            }
            info.setScrollable(canScrollUp || canScrollDown);
            if (canScrollUp) info.addAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD);
            if (canScrollDown) info.addAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_SCROLL_FORWARD);
        }

        @Override public boolean performAccessibilityAction(int id, Bundle args) {
            if (accessTokenForScreen != token || accessLayer == null || !isShown()) return false;
            if (slider) {
                float next;
                if (id == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD) next = current + step;
                else if (id == AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD) next = current - step;
                else if (id == AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS.getId()) {
                    if (args == null) return false;
                    next = args.getFloat(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE, Float.NaN);
                } else return super.performAccessibilityAction(id, args);
                if (!Float.isFinite(next)) return false;
                next = Math.max(minimum, Math.min(maximum, next));
                if (next == current) return false;
                adjustAccessibleControl(token, action, next);
                return true;
            }
            if (canScrollUp && id == android.view.accessibility.AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD) {
                activateAccessibleControl(token, -1 - 2 * scrollRegion);
                return true;
            }
            if (canScrollDown && id == android.view.accessibility.AccessibilityNodeInfo.ACTION_SCROLL_FORWARD) {
                activateAccessibleControl(token, -2 - 2 * scrollRegion);
                return true;
            }
            return super.performAccessibilityAction(id, args);
        }
    }

    public void setAccessibleControls(long token, String data) {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed() || token < accessTokenForScreen) return;
            if ((token != accessTokenForScreen || data.isEmpty()) && accessLayer != null) {
                ((android.view.ViewGroup) accessLayer.getParent()).removeView(accessLayer);
                accessLayer = null;
            }
            accessTokenForScreen = token;
            if (data.isEmpty()) return;
            try {
                org.json.JSONArray frame = new org.json.JSONArray(data);
                org.json.JSONArray nodes = frame.getJSONArray(2);
                if (accessLayer == null) {
                    accessLayer = new FrameLayout(this) {
                        private final int[] origin = new int[2];

                        @Override protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
                            // GPUI reports window coordinates. NativeActivity may inset the
                            // content frame below the status bar or beside a navigation bar.
                            getLocationInWindow(origin);
                            for (int i = 0; i < getChildCount(); i++) {
                                android.view.View child = getChildAt(i);
                                FrameLayout.LayoutParams p = (FrameLayout.LayoutParams) child.getLayoutParams();
                                int x = p.leftMargin - origin[0];
                                int y = p.topMargin - origin[1];
                                child.layout(x, y, x + p.width, y + p.height);
                            }
                        }

                        @Override public boolean dispatchTouchEvent(android.view.MotionEvent event) {
                            return false;
                        }
                    };
                    accessLayer.setImportantForAccessibility(android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO);
                    addContentView(accessLayer, new FrameLayout.LayoutParams(-1, -1));
                }
                // Remove offscreen peers first so newly revealed rows can be inserted
                // in paint order without detaching the row that still has focus.
                android.util.SparseBooleanArray visible = new android.util.SparseBooleanArray();
                for (int i = 0; i < nodes.length(); i++) {
                    visible.put(nodes.getJSONArray(i).getInt(0), true);
                }
                for (int i = accessLayer.getChildCount() - 1; i >= 0; i--) {
                    AccessiblePeer peer = (AccessiblePeer) accessLayer.getChildAt(i);
                    if (!visible.get(peer.action)) accessLayer.removeViewAt(i);
                }
                for (int i = 0; i < nodes.length(); i++) {
                    org.json.JSONArray node = nodes.getJSONArray(i);
                    int action = node.getInt(0);
                    AccessiblePeer peer = null;
                    for (int j = 0; j < accessLayer.getChildCount(); j++) {
                        AccessiblePeer candidate = (AccessiblePeer) accessLayer.getChildAt(j);
                        if (candidate.action == action) peer = candidate;
                    }
                    if (peer == null) {
                        peer = new AccessiblePeer(token, action, node.getBoolean(7), node.getBoolean(8));
                        accessLayer.addView(peer, Math.min(i, accessLayer.getChildCount()));
                    }
                    peer.scrollRegion = node.getInt(9);
                    org.json.JSONArray range = node.optJSONArray(10);
                    peer.slider = range != null;
                    if (peer.slider) {
                        peer.minimum = (float)range.getDouble(0);
                        peer.maximum = (float)range.getDouble(1);
                        peer.current = (float)range.getDouble(2);
                        peer.step = (float)range.getDouble(3);
                    }
                    // Frame slot 2 contains the nodes, between the primary and nested limits.
                    int limits = peer.scrollRegion == 0 ? 0 : 1 + 2 * peer.scrollRegion;
                    boolean up = frame.getBoolean(limits);
                    boolean down = frame.getBoolean(limits + 1);
                    if (peer.canScrollUp != up || peer.canScrollDown != down) {
                        peer.canScrollUp = up;
                        peer.canScrollDown = down;
                        peer.sendAccessibilityEvent(android.view.accessibility.AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED);
                    }
                    String label = node.getString(1);
                    if (!android.text.TextUtils.equals(label, peer.getContentDescription())) {
                        peer.setContentDescription(label);
                    }
                    peer.setSelected(node.getBoolean(6));
                    FrameLayout.LayoutParams bounds = new FrameLayout.LayoutParams(
                        node.getInt(4), node.getInt(5));
                    bounds.leftMargin = node.getInt(2);
                    bounds.topMargin = node.getInt(3);
                    peer.setLayoutParams(bounds);
                }
            } catch (org.json.JSONException invalid) {
                Log.w("Auris", "Invalid accessibility tree");
            }
        });
    }

    private static native void commitBack(long token);

    public void setBackTarget(long token) {
        runOnUiThread(() -> {
            if (!isDestroyed() && !isFinishing()) updateBackTarget(token);
        });
    }

    private void updateBackTarget(long token) {
        backTarget = token;
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            if (token != 0 && backCallback == null) {
                android.window.OnBackInvokedCallback callback = () -> commitBack(backTarget);
                getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                        android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback);
                backCallback = callback;
            } else if (token == 0 && backCallback != null) {
                getOnBackInvokedDispatcher().unregisterOnBackInvokedCallback(
                        (android.window.OnBackInvokedCallback) backCallback);
                backCallback = null;
            }
        }
    }

    @Override
    public void onBackPressed() {
        if (backTarget != 0) commitBack(backTarget);
        else super.onBackPressed();
    }

    @Override
    protected void onDestroy() {
        generationClosed = true;
        GenerationService.clearApproval(this);
        signInStatus = agentGeneration = workshopGeneration = null;
        refreshGeneration();
        if (planDialog != null) planDialog.dismiss();
        if (composer != null) composer.dismiss();
        updateBackTarget(0);
        synchronized (this) {
            outputFocusClosed = true;
            abandonOutputFocus(outputFocusId);
        }
        if (requestingMicrophone || microphoneGrantedOnFocus) {
            requestingMicrophone = false;
            microphoneGrantedOnFocus = false;
            finishMicrophonePermission(false);
        }
        if (documentRequest != null) {
            finishDocumentPick(documentRequest.location, "", "");
            documentRequest = null;
        }
        if (actionDialog != null) {
            actionDialog.dismiss();
        }
        if (textDialog != null) {
            textDialog.dismiss();
        }
        if (projectDirectory != null) {
            finishProjectFolder(projectDirectory, false, "");
            projectDirectory = null;
        }
        super.onDestroy();
    }
}

package org.auris.studio.gpui;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.util.List;

/** Serves a single staged export through Android's temporary read grants. */
public final class ShareFiles extends ContentProvider {
    private static final String CACHE = "auris-share";

    static boolean validFileName(String name) {
        return name != null && !name.isEmpty() && !name.equals(".") && !name.equals("..")
            && name.indexOf('/') < 0 && name.indexOf('\\') < 0 && name.indexOf('\0') < 0;
    }

    static Uri uriFor(Context context, File file) throws IOException {
        File canonical = file.getCanonicalFile();
        File relativeRoot = canonical.getParentFile();
        if (relativeRoot == null
                || !new File(context.getCacheDir(), CACHE).getCanonicalFile().equals(relativeRoot.getParentFile())
                || type(canonical.getName()) == null
                || !canonical.isFile()) {
            throw new IOException("The file is outside the share cache");
        }
        return new Uri.Builder().scheme("content")
            .authority(context.getPackageName() + ".share")
            .appendPath(relativeRoot.getName())
            .appendPath(canonical.getName())
            .build();
    }

    private static String type(String name) {
        if (name.endsWith(".wav")) {
            return "audio/wav";
        }
        if (name.endsWith(".flac")) {
            return "audio/flac";
        }
        if (name.endsWith(".mp3")) {
            return "audio/mpeg";
        }
        if (name.endsWith(".ogg")) {
            return "audio/ogg";
        }
        if (name.endsWith(".auris.zip")) {
            return "application/zip";
        }
        return null;
    }

    private File resolve(Uri uri) throws FileNotFoundException {
        List<String> path = uri.getPathSegments();
        if (path.size() == 2 && validFileName(path.get(0)) && validFileName(path.get(1))) {
            Context context = getContext();
            File folder = new File(new File(context.getCacheDir(), CACHE), path.get(0));
            File requested = new File(folder, path.get(1));
            try {
                if (uri.equals(uriFor(context, requested))) {
                    return requested;
                }
            } catch (IOException ignored) {
                // An expired or malformed reference is reported as missing.
            }
        }
        throw new FileNotFoundException("Export is unavailable");
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public String getType(Uri uri) {
        try {
            return type(resolve(uri).getName());
        } catch (FileNotFoundException ignored) {
            return null;
        }
    }

    @Override
    public Cursor query(Uri uri, String[] columns, String selection, String[] arguments, String order) {
        if (columns == null) {
            columns = new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        }
        MatrixCursor result = new MatrixCursor(columns, 1);
        try {
            File file = resolve(uri);
            MatrixCursor.RowBuilder row = result.newRow();
            for (String column : columns) {
                if (OpenableColumns.DISPLAY_NAME.equals(column)) {
                    row.add(file.getName());
                } else if (OpenableColumns.SIZE.equals(column)) {
                    row.add(file.length());
                } else {
                    row.add(null);
                }
            }
        } catch (FileNotFoundException ignored) {
            // An expired export has no row.
        }
        return result;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) {
            throw new FileNotFoundException("Shared exports are read-only");
        }
        return ParcelFileDescriptor.open(resolve(uri), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException("Shared exports are read-only");
    }

    @Override
    public int delete(Uri uri, String selection, String[] arguments) {
        throw new UnsupportedOperationException("Shared exports are read-only");
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] arguments) {
        throw new UnsupportedOperationException("Shared exports are read-only");
    }
}

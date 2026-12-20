package org.auris.studio.gpui;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Comparator;
import java.util.zip.CRC32;
import java.util.zip.ZipEntry;
import java.util.zip.ZipOutputStream;

/** Run on the host JVM with the Android SDK jar and android-gpui classes on the classpath. */
public final class ProjectArchiveCheck {
    private static void write(Path zip, String name) throws Exception {
        byte[] data = {1, 3, 5, 7};
        CRC32 crc = new CRC32();
        crc.update(data);
        try (ZipOutputStream output = new ZipOutputStream(Files.newOutputStream(zip))) {
            ZipEntry entry = new ZipEntry(name);
            entry.setMethod(ZipEntry.STORED);
            entry.setSize(data.length);
            entry.setCrc(crc.getValue());
            output.putNextEntry(entry);
            output.write(data);
        }
    }

    private static void expect(Path zip, Path target, String code) throws Exception {
        try {
            ProjectArchive.unpack(zip, target);
            throw new AssertionError("Expected " + code);
        } catch (ProjectArchive.Failure failure) {
            if (!code.equals(failure.getMessage())) throw failure;
        }
    }

    public static void main(String[] args) throws Exception {
        Path root = Files.createTempDirectory("auris-archive-check");
        try {
            Path zip = root.resolve("test.zip");
            Files.writeString(zip, "invalid");
            expect(zip, root.resolve("invalid"), "ArchiveFormat");
            write(zip, "../outside");
            expect(zip, root.resolve("unsafe"), "ArchivePath");
            if (Files.exists(root.resolve("outside"))) throw new AssertionError("Escaped staging");
            String name = "Audio/\u6b4c.wav";
            write(zip, name);
            ProjectArchive.unpack(zip, root.resolve("valid"));
            if (Files.size(root.resolve("valid").resolve(name)) != 4) throw new AssertionError(name);
            // The first local header stores little-endian name and extra field lengths.
            byte[] bytes = Files.readAllBytes(zip);
            var header = java.nio.ByteBuffer.wrap(bytes).order(java.nio.ByteOrder.LITTLE_ENDIAN);
            int start = 30 + Short.toUnsignedInt(header.getShort(26))
                + Short.toUnsignedInt(header.getShort(28));
            bytes[start] ^= 1;
            Files.write(zip, bytes);
            expect(zip, root.resolve("corrupt"), "ArchiveEntry:" + name);
            System.out.println("Archive checks passed");
        } finally {
            try (var paths = Files.walk(root)) {
                for (Path path : paths.sorted(Comparator.reverseOrder()).toArray(Path[]::new)) {
                    Files.delete(path);
                }
            }
        }
    }
}

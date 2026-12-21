package org.auris.studio.gpui;

import java.io.BufferedOutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.util.Enumeration;
import java.util.Iterator;
import java.util.stream.Stream;
import java.util.zip.CheckedInputStream;
import java.util.zip.CRC32;
import java.util.zip.ZipEntry;
import java.util.zip.ZipException;
import java.util.zip.ZipFile;
import java.util.zip.ZipOutputStream;

/** Packages a portable project folder and extracts it into private staging storage. */
final class ProjectArchive {
    private ProjectArchive() {}

    static final class Failure extends IOException {
        Failure(String code) { super(code); }
    }

    static void pack(Path folder, Path destination) throws IOException {
        try (ZipOutputStream zip = new ZipOutputStream(
                new BufferedOutputStream(Files.newOutputStream(destination)));
             Stream<Path> paths = Files.walk(folder)) {
            Iterator<Path> walker = paths.iterator();
            while (walker.hasNext()) {
                Path file = walker.next();
                if (file.getFileName().toString().equals(".auris-write.lock")
                        || !Files.isRegularFile(file, LinkOption.NOFOLLOW_LINKS)) {
                    continue;
                }
                String name = folder.relativize(file).toString();
                zip.putNextEntry(new ZipEntry(name));
                Files.copy(file, zip);
                zip.closeEntry();
            }
        }
    }

    static void unpack(Path source, Path directory) throws IOException {
        try (ZipFile zip = new ZipFile(source.toFile())) {
            Enumeration<? extends ZipEntry> entries = zip.entries();
            while (entries.hasMoreElements()) {
                ZipEntry entry = entries.nextElement();
                String name = entry.getName();
                if (entry.isDirectory()) {
                    name = name.substring(0, name.length() - 1);
                }
                Path target = directory;
                for (String part : name.split("/", -1)) {
                    if (!ShareFiles.validFileName(part) || part.indexOf(':') >= 0) {
                        throw new Failure("ArchivePath");
                    }
                    target = target.resolve(part);
                }
                if (entry.isDirectory()) {
                    Files.createDirectories(target);
                } else {
                    Files.createDirectories(target.getParent());
                    try (CheckedInputStream input =
                            new CheckedInputStream(zip.getInputStream(entry), new CRC32())) {
                        long written = Files.copy(input, target);
                        if (written != entry.getSize() || input.getChecksum().getValue() != entry.getCrc()) {
                            throw new Failure("ArchiveEntry:" + name);
                        }
                    }
                }
            }
        } catch (ZipException invalid) {
            Failure failure = new Failure("ArchiveFormat");
            failure.initCause(invalid);
            throw failure;
        }
    }
}

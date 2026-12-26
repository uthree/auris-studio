package org.auris.studio.gpui;

import java.util.List;
import java.util.function.BiConsumer;

/** Incrementally bind the matches for one composer draft, in catalogue order. */
final class CommandSuggestions {
    private final List<String[]> entries;
    private String prefix = "";
    private int cursor;
    private int visible;
    private String first;
    private boolean exact;

    CommandSuggestions(List<String[]> entries) {
        this.entries = entries;
    }

    static String label(String[] entry) {
        String command = entry[0].trim();
        return entry[1].isEmpty() ? command : command + "\n" + entry[1];
    }

    static int lines(int height, int padding, int lineHeight) {
        return Math.max(1, (height - padding) / Math.max(1, lineHeight));
    }

    void reset(String draft) {
        prefix = draft;
        cursor = draft.startsWith("/") ? 0 : entries.size();
        visible = 0;
        first = null;
        exact = false;
    }

    // Leave Tab to focus navigation unless a complete scan found one replacement.
    String completion(int start, int end, boolean composing) {
        return visible == 1 && !exact && cursor == entries.size() && !composing
                && start == end && end == prefix.length() ? first : null;
    }

    int append(BiConsumer<Integer, String[]> bind) {
        boolean argument = prefix.contains(" ");
        int limit = visible + 24;
        while (cursor < entries.size() && visible < limit) {
            String[] entry = entries.get(cursor++);
            String fill = entry[0];
            if (fill.equals(prefix)) exact = true;
            if (argument == fill.trim().contains(" ") && fill.startsWith(prefix)
                    && !fill.equals(prefix)) {
                if (visible == 0) first = fill;
                bind.accept(visible++, entry);
            }
        }
        return visible;
    }
}

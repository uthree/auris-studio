package org.auris.studio.gpui;

import java.util.List;
import java.util.function.BiConsumer;

/** Incrementally bind the matches for one composer draft, in catalogue order. */
final class CommandSuggestions {
    private final List<String[]> entries;
    private String prefix = "";
    private int cursor;
    private int visible;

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
    }

    int append(BiConsumer<Integer, String[]> bind) {
        boolean argument = prefix.contains(" ");
        int limit = visible + 24;
        while (cursor < entries.size() && visible < limit) {
            String[] entry = entries.get(cursor++);
            String fill = entry[0];
            if (argument == fill.trim().contains(" ") && fill.startsWith(prefix)
                    && !fill.equals(prefix)) {
                bind.accept(visible++, entry);
            }
        }
        return visible;
    }
}

package org.auris.studio.gpui;

import java.util.ArrayList;
import java.util.List;

public final class CommandSuggestionsCheck {
    public static void main(String[] args) {
        List<String[]> entries = new ArrayList<>();
        entries.add(new String[]{"/deny ", "deny"});
        for (int i = 0; i < 51; i++) {
            entries.add(new String[]{"/deny tool" + i, "deny"});
            entries.add(new String[]{"/default tool" + i, "default"});
        }
        CommandSuggestions matches = new CommandSuggestions(entries);
        List<String> labels = new ArrayList<>();
        matches.reset("/deny ");
        for (int count : new int[]{24, 48, 51, 51}) {
            if (matches.append((i, entry) -> labels.add(i, entry[0])) != count)
                throw new AssertionError("Incorrect batch size");
        }
        for (int i = 0; i < 51; i++) {
            if (!labels.get(i).equals("/deny tool" + i)) throw new AssertionError("Wrong order");
        }
        matches.reset("/deny tool50");
        if (matches.append((i, entry) -> {}) != 0) throw new AssertionError("Exact match");
        matches.reset("/deny tool");
        matches.append((i, entry) -> {});
        matches.reset("/");
        if (matches.append((i, entry) -> labels.add(i, entry[0])) != 1
                || !labels.get(0).equals("/deny ")) throw new AssertionError("Stale arguments");
        matches.reset("draft");
        if (matches.append((i, entry) -> {}) != 0) throw new AssertionError("Ordinary message");
    }
}

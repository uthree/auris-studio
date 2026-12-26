package org.auris.studio.gpui;

import java.util.ArrayList;
import java.util.List;

public final class CommandSuggestionsCheck {
    public static void main(String[] args) {
        String[] entryLabel = {"/deny ", "拒否するツールを指定"};
        if (!CommandSuggestions.label(entryLabel).equals("/deny\n拒否するツールを指定")
                || !entryLabel[0].equals("/deny ")) throw new AssertionError("Keep the argument separator");
        entryLabel[1] = "Choose a tool to deny";
        if (!CommandSuggestions.label(entryLabel).equals("/deny\nChoose a tool to deny"))
            throw new AssertionError("Refresh the accessible label");
        if (CommandSuggestions.lines(56, 12, 24) != 1 || CommandSuggestions.lines(60, 12, 24) != 2
                || CommandSuggestions.lines(10, 12, 24) != 1 || CommandSuggestions.lines(108, 12, 24) != 4)
            throw new AssertionError("Adapt to IME height and font scale");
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

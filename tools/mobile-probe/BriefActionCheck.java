package org.auris.studio.gpui;

import java.util.function.Function;

public final class BriefActionCheck {
    public static void main(String[] args) {
        for (String locale : new String[]{"en", "ja"}) {
            Function<String, String> label = key -> locale + "/" + key + (key.equals("insertSuggestion") ? " {{text}}" : "");
            BriefAction idle = BriefAction.forState(0, null, false, label);
            if (idle.description != null || !idle.caption.equals(locale + "/suggest"))
                throw new AssertionError("The idle caption is already readable");
            BriefAction pending = BriefAction.forState(1, null, false, label);
            if (!pending.description.equals(locale + "/cancelSuggestion"))
                throw new AssertionError("The pending action cancels the request");
            BriefAction retry = BriefAction.forState(0, null, true, label);
            if (!retry.description.equals(locale + "/retrySuggestion") || retry.caption.equals(idle.caption))
                throw new AssertionError("Preserve the retry indicator on language change");
            String suffix = " 曲 $1 {{text}}";
            BriefAction ready = BriefAction.forState(0, suffix, false, label);
            if (!ready.caption.equals("+ " + suffix) || !ready.description.equals(locale + "/insertSuggestion " + suffix))
                throw new AssertionError("Read the unabridged suggestion literally");
        }
    }
}

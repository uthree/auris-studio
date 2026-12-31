package org.auris.studio.gpui;

import java.util.function.Function;

/** Keep the spoken action synchronized with the compact draft button after locale changes. */
final class BriefAction {
    final String caption;
    final String description;

    private BriefAction(String caption, String description) {
        this.caption = caption;
        this.description = description;
    }

    static BriefAction forState(long request, String suffix, boolean retry, Function<String, String> label) {
        if (request != 0) return new BriefAction("...  \u00d7", label.apply("cancelSuggestion"));
        if (suffix != null) {
            return new BriefAction("+ " + suffix, label.apply("insertSuggestion").replace("{{text}}", suffix));
        }
        if (retry) return new BriefAction("\u21bb " + label.apply("suggest"), label.apply("retrySuggestion"));
        return new BriefAction(label.apply("suggest"), null);
    }
}

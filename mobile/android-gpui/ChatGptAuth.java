package org.auris.studio.gpui;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.net.Uri;
import android.os.SystemClock;
import java.util.List;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Shares a serialized, account-specific ChatGPT session across activity recreations. */
final class ChatGptAuth {
    private static final long REFRESH_MARGIN_MS = 60000;
    private static final String USAGE = "https://chatgpt.com/settings/usage";
    private static final ChatGptAuth INSTANCE = new ChatGptAuth();

    private final ExecutorService worker = Executors.newSingleThreadExecutor();
    private final Map<String, Account> accounts = new LinkedHashMap<>();
    private String host;
    private String active = "";
    private String last = "";
    private String pendingRevocation = "";
    private JSONArray models = new JSONArray();
    private JSONObject labels = new JSONObject();
    private JSONObject windows = new JSONObject();
    private JSONObject efforts = new JSONObject();

    // The bridge reads only published snapshots. Credentials and disk I/O stay on the worker.
    private View view = new View("signed_out", "", "", new JSONArray(), new JSONObject(), new JSONObject(), new JSONObject(), new JSONArray(), null);
    private boolean loaded;
    private boolean busy;
    private boolean logoutQueued;
    private long retryAfter;
    private ChatGptOAuth.Attempt attempt;

    private static final class View {
        final String status;
        final String message;
        final String account;
        final JSONArray models;
        final JSONObject labels;
        final JSONObject efforts, windows;
        final JSONArray accounts;
        final JSONObject tokens;

        View(String status, String message, String account, JSONArray models,
                JSONObject labels, JSONObject efforts, JSONObject windows, JSONArray accounts, JSONObject tokens) {
            this.status = status;
            this.message = message;
            this.account = account;
            this.models = models;
            this.labels = labels;
            this.efforts = efforts;
            this.windows = windows;
            this.accounts = accounts;
            this.tokens = tokens;
        }

        String json(boolean includeToken) {
            try {
                JSONObject output = new JSONObject().put("status", status).put("message", message)
                    .put("models", models).put("model_labels", labels).put("model_efforts", efforts)
                    .put("model_windows", windows).put("account", account)
                    .put("accounts", accounts);
                if (includeToken && "ready".equals(status) && fresh(tokens, 0)) {
                    output.put("token", ChatGptOAuth.string(tokens, "access_token"));
                }
                return output.toString();
            } catch (JSONException impossible) {
                throw new IllegalStateException(impossible);
            }
        }
    }

    private static final class Account {
        final String id;
        final String client;
        final String subject;
        final String email;
        final JSONObject tokens;

        Account(String id, String client, String subject, String email, JSONObject tokens) {
            this.id = id;
            this.client = client;
            this.subject = subject;
            this.email = email;
            this.tokens = tokens;
        }

        Account withTokens(JSONObject replacement) {
            return new Account(id, client, subject, email, replacement);
        }

        String label(boolean japanese) {
            String name = email.isEmpty() ? (japanese ? "ChatGPT アカウント" : "ChatGPT account") : email;
            return name + " · " + id.substring(0, Math.min(id.length(), 8));
        }

        JSONObject json() throws JSONException {
            return new JSONObject().put("id", id).put("client", client).put("subject", subject)
                .put("email", email).put("tokens", tokens);
        }
    }

    private ChatGptAuth() {}

    static String run(Activity activity, String action) {
        return INSTANCE.dispatch(activity, action);
    }

    private synchronized String dispatch(Activity activity, String action) {
        if (action == null) action = "status";
        if ("cancel".equals(action) && attempt != null) attempt.cancel();
        if ("logout".equals(action) && busy && !logoutQueued) {
            if (attempt != null) attempt.cancel();
            logoutQueued = true;
            worker.execute(() -> execute(activity, "logout", null));
        }
        if (busy) {
            return new View("busy", attempt == null ? "" : message(attempt.stage, isJapanese(activity)), view.account, view.models, view.labels, view.efforts, view.windows, view.accounts, null).json(false);
        }
        boolean lookup = "status".equals(action) || "token".equals(action);
        boolean login = "login".equals(action) || "login_new".equals(action) || action.startsWith("login:");
        boolean renewalDue = permitsUsage(view.tokens) && !fresh(view.tokens, REFRESH_MARGIN_MS)
            && SystemClock.elapsedRealtime() >= retryAfter;
        if ((!loaded && lookup) || (lookup && renewalDue) || login
                || "refresh".equals(action) || "logout".equals(action)) {
            final String task = lookup ? "restore" : action;
            final ChatGptOAuth.Attempt auth = login ? new ChatGptOAuth.Attempt(stage -> {
                // Never log the redirect, browser request, OAuth parameters or account.
                android.util.Log.i("Auris", "ChatGPT sign-in: " + stage);
                ((SketchActivity) activity).signInStatus(message(stage, isJapanese(activity)));
            }) : null;
            attempt = auth;
            busy = true;
            logoutQueued = "logout".equals(task);
            if (auth != null) auth.report("preparing");
            worker.execute(() -> {
                try {
                    execute(activity, task, auth);
                } finally {
                    if (auth != null) ((SketchActivity) activity).signInStatus(null);
                }
            });
            return new View("busy", "", view.account, view.models, view.labels, view.efforts, view.windows, view.accounts, null).json(false);
        }
        if ("ready".equals(view.status) && !fresh(view.tokens, 0)) {
            return new View("error", message("expired", isJapanese(activity)), view.account,
                view.models, view.labels, view.efforts, view.windows, view.accounts, null).json(false);
        }
        return view.json("token".equals(action));
    }

    private void execute(Activity activity, String action, ChatGptOAuth.Attempt auth) {
        Context context = activity.getApplicationContext();
        boolean japanese = isJapanese(activity);
        String failure = "";
        boolean initialized = false;
        Account previous = null;
        try {
            load(context);
            initialized = true;
            previous = accounts.get(active);
            if ("logout".equals(action)) {
                failure = signOut(context);
            } else {
                if (!pendingRevocation.isEmpty()) failure = finishSignOut(context);
                if (auth != null) signIn(activity, context, action, auth);
                else if (failure.isEmpty()) syncSession(context, "refresh".equals(action));
            }
        } catch (ChatGptOAuth.Problem problem) {
            failure = problem.key;
        } catch (ChatGptOAuth.ReplyError reply) {
            failure = "invalid_client".equals(reply.code) ? "client"
                : reply.status == 401 ? "expired" : reply.status == 403 ? "permission" : "network";
        } catch (Exception error) {
            failure = error instanceof IllegalStateException || !initialized ? "storage" : "network";
        }
        if (auth != null && auth.cancelled()) failure = "cancelled";
        View result = snapshot(failure, japanese,
            auth != null && previous != null && previous == accounts.get(active));
        synchronized (this) {
            loaded = true;
            if (auth != null && attempt == auth) attempt = null;
            if (!logoutQueued || "logout".equals(action)) {
                view = result;
                busy = false;
                logoutQueued = false;
                retryAfter = SystemClock.elapsedRealtime() + 30000;
            }
        }
    }

    private void load(Context context) throws Exception {
        if (host != null) return;
        String stored = AgentCredentials.readChatGpt(context);
        if (stored == null) {
            host = "urn:uuid:" + UUID.randomUUID();
            try {
                save(context);
            } catch (Exception error) {
                host = null;
                throw error;
            }
            return;
        }
        JSONObject document = new JSONObject(stored);
        String restoredHost = document.getString("host");
        Map<String, Account> restored = new LinkedHashMap<>();
        JSONArray records = document.getJSONArray("accounts");
        for (int i = 0; i < records.length(); i++) {
            JSONObject record = records.getJSONObject(i);
            String id = record.getString("id");
            restored.put(id, new Account(id, record.getString("client"), record.getString("subject"),
                record.getString("email"), record.optJSONObject("tokens")));
        }
        accounts.putAll(restored);
        active = document.optString("active", "");
        last = document.optString("last", "");
        pendingRevocation = document.optString("pending_revocation", "");
        host = restoredHost;
    }

    private void save(Context context) throws JSONException {
        JSONArray records = new JSONArray();
        for (Account account : accounts.values()) records.put(account.json());
        AgentCredentials.writeChatGpt(context, new JSONObject().put("host", host)
            .put("active", active).put("last", last).put("pending_revocation", pendingRevocation)
            .put("accounts", records).toString());
    }

    private void signIn(Activity activity, Context context, String action, ChatGptOAuth.Attempt auth)
            throws Exception {
        Account selected = null;
        if (action.startsWith("login:")) {
            selected = accounts.get(action.substring("login:".length()));
            if (selected == null) throw new ChatGptOAuth.Problem("account");
        } else if ("login".equals(action)) {
            selected = accounts.get(active.isEmpty() ? last : active);
        }
        JSONObject old = selected == null ? null : selected.tokens;
        ChatGptOAuth.Authorization response = ChatGptOAuth.authorize(activity, auth, host,
            selected == null ? "" : selected.client, selected == null ? "" : selected.subject,
            old == null ? "" : ChatGptOAuth.string(old, "id_token"),
            selected == null ? "" : selected.email, old != null && !permitsUsage(old));
        if (auth.cancelled()) {
            // The token exchange can finish while the user cancels the browser attempt.
            String refresh = ChatGptOAuth.string(response.tokens, "refresh_token");
            if (!refresh.isEmpty()) ChatGptOAuth.revoke(response.client, refresh);
            throw new ChatGptOAuth.Problem("cancelled");
        }
        for (Account known : accounts.values()) {
            if (!known.client.equals(response.client)) continue;
            if (!known.subject.equals(response.subject)) throw new ChatGptOAuth.Problem("identity");
            selected = known;
            break;
        }
        Account account = new Account(selected == null ? UUID.randomUUID().toString() : selected.id,
            response.client, response.subject, response.email, response.tokens);
        accounts.put(account.id, account);
        active = account.id;
        last = account.id;
        clearModels();
        save(context);
        if (permitsUsage(account.tokens)) {
            auth.report("catalog");
            showWelcome(activity);
            readModels(context, account);
        }
    }

    private void syncSession(Context context, boolean force) throws Exception {
        Account account = accounts.get(active);
        if (account == null || account.tokens == null || !permitsUsage(account.tokens)) return;
        if (force || !fresh(account.tokens, REFRESH_MARGIN_MS)) account = renew(context, account);
        if (permitsUsage(account.tokens)) readModels(context, account);
    }

    private Account renew(Context context, Account old) throws Exception {
        if (ChatGptOAuth.string(old.tokens, "refresh_token").isEmpty()) {
            if (fresh(old.tokens, 0)) return old;
            expire(context, old);
            throw new ChatGptOAuth.Problem("expired");
        }
        Account updated;
        try {
            updated = old.withTokens(ChatGptOAuth.refresh(old.client, old.tokens));
        } catch (ChatGptOAuth.ReplyError error) {
            if (error.sessionEnded()) {
                expire(context, old);
                throw new ChatGptOAuth.Problem("expired");
            }
            throw error;
        }
        accounts.put(updated.id, updated);
        if (!permitsUsage(updated.tokens)) clearModels();
        save(context);
        return updated;
    }

    private void expire(Context context, Account old) throws JSONException {
        accounts.put(old.id, old.withTokens(null));
        clearModels();
        save(context);
    }

    private void readModels(Context context, Account account) throws Exception {
        JSONArray available;
        try {
            available = ChatGptOAuth.models(ChatGptOAuth.string(account.tokens, "access_token"));
        } catch (ChatGptOAuth.ReplyError error) {
            if (error.status != 401) throw error;
            if (ChatGptOAuth.string(account.tokens, "refresh_token").isEmpty()) {
                expire(context, account);
                throw new ChatGptOAuth.Problem("expired");
            }
            Account refreshed = renew(context, account);
            if (!permitsUsage(refreshed.tokens)) return;
            available = ChatGptOAuth.models(ChatGptOAuth.string(refreshed.tokens, "access_token"));
        }
        JSONArray slugs = new JSONArray();
        JSONObject display = new JSONObject();
        JSONObject levels = new JSONObject();
        JSONObject limits = new JSONObject();
        for (int i = 0; i < available.length(); i++) {
            JSONObject model = available.optJSONObject(i);
            if (model == null || !"list".equals(ChatGptOAuth.string(model, "visibility"))) continue;
            String slug = ChatGptOAuth.string(model, "slug");
            if (slug.isEmpty() || display.has(slug)) continue;
            String name = ChatGptOAuth.string(model, "display_name");
            Object window = model.opt("context_window");
            if (window instanceof Number) {
                double size = ((Number) window).doubleValue();
                if (size > 0 && size <= Integer.MAX_VALUE && size == Math.rint(size)) {
                    limits.put(slug, (int) size);
                }
            }
            // Some catalogs omit reasoning metadata. Keep absence distinct from
            // an explicit empty list, which offers only the model default.
            JSONArray supported = model.optJSONArray("supported_reasoning_levels");
            if (supported != null) {
                JSONArray values = new JSONArray();
                for (int k = 0; k < supported.length(); k++) {
                    JSONObject level = supported.optJSONObject(k);
                    String value = level == null ? supported.optString(k, "")
                            : ChatGptOAuth.string(level, "effort");
                    if (!value.isEmpty() && value.length() <= 16) values.put(value);
                }
                levels.put(slug, values);
            }
            slugs.put(slug);
            display.put(slug, name.isEmpty() ? slug : name);
        }
        models = slugs;
        labels = display;
        efforts = levels;
        windows = limits;
    }

    private String signOut(Context context) throws Exception {
        if (accounts.containsKey(active)) {
            pendingRevocation = active;
            active = "";
            clearModels();
            // Persist the user's intent before network I/O. A restart can resume revocation
            // without reactivating the account during the gap between remote and local sign-out.
            try {
                save(context);
            } catch (IllegalStateException storageUnavailable) {
                // Attempt revocation even if Android cannot persist its pending state.
            }
        }
        return finishSignOut(context);
    }

    private String finishSignOut(Context context) throws Exception {
        if (pendingRevocation.isEmpty()) return "";
        Account account = accounts.get(pendingRevocation);
        boolean confirmed = true;
        if (account != null && account.tokens != null) {
            String refresh = ChatGptOAuth.string(account.tokens, "refresh_token");
            if (!refresh.isEmpty()) {
                try {
                    ChatGptOAuth.revoke(account.client, refresh);
                } catch (Exception unavailable) {
                    confirmed = false;
                }
            }
        }
        if (account != null) accounts.put(account.id, account.withTokens(null));
        String ending = pendingRevocation;
        pendingRevocation = "";
        try {
            save(context);
        } catch (Exception error) {
            pendingRevocation = ending;
            throw error;
        }
        return confirmed ? "" : "revocation";
    }

    private void clearModels() {
        models = new JSONArray();
        labels = new JSONObject();
        efforts = new JSONObject();
        windows = new JSONObject();
    }

    private View snapshot(String failure, boolean japanese, boolean priorSessionPreserved) {
        JSONArray entries = new JSONArray();
        try {
            for (Account entry : accounts.values()) {
                entries.put(new JSONObject().put("id", entry.id).put("label", entry.label(japanese)));
            }
        } catch (JSONException impossible) {
            throw new IllegalStateException(impossible);
        }
        Account account = accounts.get(active);
        JSONObject tokens = account == null ? null : account.tokens;
        if (priorSessionPreserved && permitsUsage(tokens) && fresh(tokens, 0) && models.length() != 0) {
            String statusMessage = failure.isEmpty() || "cancelled".equals(failure) ? "" : message(failure, japanese);
            return new View("ready", statusMessage, active, models, labels, efforts, windows, entries, tokens);
        }
        if (failure.isEmpty() || "cancelled".equals(failure)) {
            if (tokens == null) return new View("signed_out", "", active, models, labels, efforts, windows, entries, null);
            if (!permitsUsage(tokens)) failure = "permission";
            else if (!fresh(tokens, 0)) failure = "expired";
            else if (models.length() == 0) failure = "models";
            else return new View("ready", "", active, models, labels, efforts, windows, entries, tokens);
        }
        return new View("error", message(failure, japanese), active, models, labels, efforts, windows, entries, tokens);
    }

    private static boolean permitsUsage(JSONObject tokens) {
        if (tokens == null) return false;
        List<String> scopes = Arrays.asList(ChatGptOAuth.string(tokens, "scope").split("\\s+"));
        return scopes.contains("chatgpt.tokens.use.direct") && scopes.contains("resource.invoke");
    }

    private static boolean fresh(JSONObject tokens, long margin) {
        return tokens != null && tokens.optLong("expires_at") > System.currentTimeMillis() + margin;
    }

    private static boolean isJapanese(Activity activity) {
        return "ja".equals(activity.getResources().getConfiguration().getLocales().get(0).getLanguage());
    }

    private static void showWelcome(Activity activity) {
        activity.runOnUiThread(() -> {
            if (activity.isFinishing() || activity.isDestroyed()) return;
            SharedPreferences preferences = activity.getSharedPreferences("chatgpt-ui", Context.MODE_PRIVATE);
            if (preferences.getBoolean("welcome_shown", false)) return;
            boolean ja = isJapanese(activity);
            AlertDialog welcome = SketchActivity.systemDialog(activity)
                .setTitle(ja ? "ChatGPT プランをご利用いただけます" : "You’re using your ChatGPT plan")
                .setMessage(ja ? "対象の AI リクエストには、お使いの ChatGPT プランが適用されます。使用量は ChatGPT の設定で確認・管理できます。"
                    : "Eligible AI requests use your ChatGPT plan. You can review and manage usage in ChatGPT settings.")
                .setNegativeButton(ja ? "了解" : "Got it", null)
                .setPositiveButton(ja ? "使用量を管理" : "Manage usage", (dialog, which) -> {
                    try {
                        activity.startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(USAGE)));
                    } catch (android.content.ActivityNotFoundException | SecurityException unavailable) {
                        android.widget.Toast.makeText(activity, message("browser", ja),
                            android.widget.Toast.LENGTH_SHORT).show();
                    }
                }).create();
            welcome.setOnShowListener(dialog -> preferences.edit().putBoolean("welcome_shown", true).apply());
            welcome.show();
        });
    }

    private static String message(String failure, boolean ja) {
        switch (failure) {
            case "preparing":
                return ja ? "ChatGPT ログインを準備中" : "Preparing ChatGPT sign-in";
            case "waiting":
                return ja ? "ブラウザーからの認証応答を待っています。" : "Waiting for the browser callback.";
            case "received":
                return ja ? "認証応答を受信しました。トークンを取得中です。" : "Callback received. Exchanging the authorization code.";
            case "verifying":
                return ja ? "ChatGPT のアカウントを確認中です。" : "Verifying the ChatGPT account.";
            case "catalog":
                return ja ? "利用可能なモデルを取得中です。" : "Loading available models.";
            case "browser":
                return ja ? "ブラウザーを開けませんでした。" : "Could not open your browser.";
            case "timeout":
                return ja ? "サインインの時間が切れました。もう一度お試しください。" : "ChatGPT sign-in timed out. Try again.";
            case "declined":
                return ja ? "ChatGPT のアクセスが許可されませんでした。" : "ChatGPT access was declined.";
            case "permission":
                return ja ? "このアカウントでは ChatGPT プランを利用する権限がありません。"
                    : "This account has not granted permission to use its ChatGPT plan.";
            case "identity":
                return ja ? "ChatGPT のアカウントを確認できませんでした。" : "Could not verify the ChatGPT account.";
            case "expired":
                return ja ? "ChatGPT のセッションが終了しました。再度サインインしてください。"
                    : "Your ChatGPT session ended. Sign in again.";
            case "storage":
                return ja ? "安全な ChatGPT セッションの保存領域にアクセスできませんでした。"
                    : "Could not access secure ChatGPT session storage.";
            case "revocation":
                return ja ? "この端末からサインアウトしました。ChatGPT 側でのセッション終了は確認できませんでした。ChatGPT の設定で接続を解除できます。"
                    : "Signed out on this device. Remote sign-out could not be confirmed. You can disconnect Auris Studio in ChatGPT settings.";
            case "models":
                return ja ? "この ChatGPT アカウントで利用できるモデルがありません。" : "No ChatGPT models are available for this account.";
            case "account":
                return ja ? "保存済みの ChatGPT アカウントが見つかりませんでした。" : "Could not find the saved ChatGPT account.";
            case "client":
                return ja ? "ChatGPT に Auris Studio の登録が認識されませんでした。"
                    : "ChatGPT did not recognize the Auris Studio registration.";
            case "auth":
            case "tokens":
                return ja ? "ChatGPT のサインインを完了できませんでした。" : "Could not complete ChatGPT sign-in.";
            default:
                return ja ? "ChatGPT に接続できませんでした。もう一度お試しください。"
                    : "Could not connect to ChatGPT. Try again.";
        }
    }
}

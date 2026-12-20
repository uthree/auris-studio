package org.auris.studio.gpui;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import java.io.BufferedInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.math.BigInteger;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.net.URI;
import java.net.URL;
import java.net.URLDecoder;
import java.net.URLEncoder;
import java.nio.charset.StandardCharsets;
import java.security.KeyFactory;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.security.Signature;
import java.security.spec.RSAPublicKeySpec;
import java.util.Base64;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;
import javax.net.ssl.HttpsURLConnection;
import org.json.JSONArray;
import org.json.JSONObject;

/** Implements OpenAI's authorization-code flow for an installed public client. */
final class ChatGptOAuth {
    private static final String ISSUER = "https://auth.openai.com";
    private static final String RESOURCE = "https://api.openai.com/v1";
    private static final String AUTH = ISSUER + "/api/accounts/authorize";
    private static final String TOKEN = ISSUER + "/api/accounts/oauth/token";
    private static final String DISCOVERY = ISSUER + "/.well-known/openid-configuration";
    private static final String JWKS = ISSUER + "/.well-known/jwks.json";
    private static final String DYNAMIC_CLIENT = "dynamic_agent_client";
    private static final String CALLBACK = "/auth/callback";
    private static final String SCOPES =
        "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
    private static final SecureRandom RANDOM = new SecureRandom();
    private static final int TIMEOUT_MS = 10000;
    private static final int MAX_RESPONSE_BYTES = 1024 * 1024;

    private ChatGptOAuth() {}

    static final class Problem extends Exception {
        final String key;

        Problem(String key) {
            this.key = key;
        }
    }

    static final class ReplyError extends IOException {
        final int status;
        final String code;

        ReplyError(int status, String code) {
            this.status = status;
            this.code = code;
        }

        boolean sessionEnded() {
            switch (code) {
                case "invalid_grant":
                case "invalid_refresh_token":
                case "token_expired":
                case "refresh_token_expired":
                case "refresh_token_invalidated":
                case "refresh_token_reused":
                    return true;
                default:
                    return false;
            }
        }
    }

    static final class Authorization {
        final String client;
        final String subject;
        final String email;
        final JSONObject tokens;

        Authorization(String client, String subject, String email, JSONObject tokens) {
            this.client = client;
            this.subject = subject;
            this.email = email;
            this.tokens = tokens;
        }
    }

    static final class Attempt {
        private final java.util.function.Consumer<String> progress;
        volatile String stage = "preparing";

        Attempt(java.util.function.Consumer<String> progress) {
            this.progress = progress;
        }

        void report(String next) {
            stage = next;
            progress.accept(next);
        }

        private boolean cancelled;
        private ServerSocket listener;

        synchronized void cancel() {
            cancelled = true;
            if (listener != null) {
                try {
                    listener.close();
                } catch (IOException ignored) {
                    // The worker also closes the listener when it finishes the attempt.
                }
            }
        }

        synchronized boolean cancelled() {
            return cancelled;
        }

        synchronized void listen(ServerSocket socket) throws Problem {
            if (cancelled) throw new Problem("cancelled");
            listener = socket;
        }
    }

    static Authorization authorize(Activity activity, Attempt attempt, String host,
            String savedClient, String savedSubject, String idHint, String email, boolean consent)
            throws Exception {
        String client = savedClient;
        for (int exchange = 0; exchange < 2; exchange++) {
            String verifier = randomValue();
            String state = randomValue();
            String nonce = randomValue();
            String challenge = Base64.getUrlEncoder().withoutPadding().encodeToString(
                MessageDigest.getInstance("SHA-256").digest(verifier.getBytes(StandardCharsets.US_ASCII)));
            final Map<String, String> callback;
            final String redirect;
            try (ServerSocket listener = new ServerSocket()) {
                listener.bind(new InetSocketAddress(InetAddress.getByAddress(new byte[] {127, 0, 0, 1}), 0));
                attempt.listen(listener);
                redirect = "http://127.0.0.1:" + listener.getLocalPort() + CALLBACK;
                Uri.Builder browser = Uri.parse(AUTH).buildUpon()
                    .appendQueryParameter("client_id", client.isEmpty() ? DYNAMIC_CLIENT : client)
                    .appendQueryParameter("ext_agent_host_id", host)
                    .appendQueryParameter("response_type", "code")
                    .appendQueryParameter("redirect_uri", redirect)
                    .appendQueryParameter("scope", SCOPES)
                    .appendQueryParameter("resource", RESOURCE)
                    .appendQueryParameter("state", state)
                    .appendQueryParameter("nonce", nonce)
                    .appendQueryParameter("code_challenge_method", "S256")
                    .appendQueryParameter("code_challenge", challenge);
                if (client.isEmpty()) browser.appendQueryParameter("agent_name_hint", "Auris Studio");
                if (!idHint.isEmpty()) browser.appendQueryParameter("id_token_hint", idHint);
                if (!email.isEmpty()) browser.appendQueryParameter("login_hint", email);
                if (consent) browser.appendQueryParameter("prompt", "consent");
                attempt.report("waiting");
                openBrowser(activity, attempt, browser.build());
                callback = awaitCallback(listener, state);
                attempt.report("received");
            }
            if (callback.containsKey("error")) {
                throw new Problem("access_denied".equals(callback.get("error")) ? "declined" : "auth");
            }
            client = callbackClientId(client, callback.get("client_id"));
            String code = callback.get("code");
            if (code == null || code.isEmpty()) throw new Problem("auth");
            if (attempt.cancelled()) throw new Problem("cancelled");
            JSONObject tokens;
            try {
                tokens = request(TOKEN, form("grant_type", "authorization_code", "client_id", client,
                    "code", code, "code_verifier", verifier, "redirect_uri", redirect, "resource", RESOURCE), null);
            } catch (ReplyError error) {
                if (exchange == 0 && "invalid_grant".equals(error.code)) continue;
                throw error;
            }
            String idToken = string(tokens, "id_token");
            attempt.report("verifying");
            JSONObject identity = validateIdToken(idToken, client, nonce);
            String subject = string(identity, "sub");
            if (!savedSubject.isEmpty() && !savedSubject.equals(subject)) throw new Problem("identity");
            return new Authorization(client, subject, string(identity, "email"),
                normalizeTokens(tokens, idToken, "", ""));
        }
        throw new Problem("auth");
    }

    static String callbackClientId(String expected, String issued) throws Problem {
        if (expected.isEmpty()) {
            if (issued == null || issued.trim().isEmpty() || DYNAMIC_CLIENT.equals(issued)) {
                throw new Problem("auth");
            }
            return issued;
        }
        if (issued != null && !expected.equals(issued)) throw new Problem("auth");
        return expected;
    }

    private static void openBrowser(Activity activity, Attempt attempt, Uri uri) throws Exception {
        FutureTask<Boolean> result = new FutureTask<>(() -> {
            if (attempt.cancelled() || activity.isFinishing() || activity.isDestroyed()) return false;
            try {
                activity.startActivity(new Intent(Intent.ACTION_VIEW, uri).addCategory(Intent.CATEGORY_BROWSABLE));
                return true;
            } catch (android.content.ActivityNotFoundException | SecurityException unavailable) {
                return false;
            }
        });
        activity.runOnUiThread(result);
        try {
            if (!result.get(5, TimeUnit.SECONDS)) throw new Problem("browser");
        } catch (java.util.concurrent.TimeoutException timeout) {
            result.cancel(false);
            throw new Problem("browser");
        }
    }

    static Map<String, String> awaitCallback(ServerSocket listener, String state)
            throws IOException, Problem {
        long deadline = System.nanoTime() + TimeUnit.MINUTES.toNanos(10);
        listener.setSoTimeout(1000);
        while (System.nanoTime() - deadline < 0) {
            try (Socket socket = listener.accept()) {
                socket.setSoTimeout(1000);
                Map<String, String> query = null;
                try {
                    query = callbackQuery(new BufferedInputStream(socket.getInputStream()), listener.getLocalPort());
                } catch (IOException | IllegalArgumentException ignored) {
                    // Invalid requests cannot consume the one-time callback.
                }
                boolean valid = query != null && constantTimeEquals(state, query.get("state"))
                    && ISSUER.equals(query.getOrDefault("iss", ISSUER))
                    && (query.containsKey("error") || query.containsKey("code"));
                try {
                    sendCallbackPage(socket, valid);
                } catch (IOException ignored) {
                    // A browser disconnect can still leave us a valid callback.
                }
                if (valid) return query;
            } catch (SocketTimeoutException ignored) {
                // Recheck the overall deadline.
            }
        }
        throw new Problem("timeout");
    }

    private static Map<String, String> callbackQuery(InputStream input, int port) throws IOException {
        ByteArrayOutputStream requestBytes = new ByteArrayOutputStream();
        long deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(3);
        int tail = 0;
        while (requestBytes.size() < 32768 && System.nanoTime() - deadline < 0) {
            int next = input.read();
            if (next < 0) return null;
            requestBytes.write(next);
            tail = (tail << 8) | next;
            if (tail == 0x0d0a0d0a) break;
        }
        if (tail != 0x0d0a0d0a) return null;
        String[] lines = requestBytes.toString(StandardCharsets.US_ASCII.name()).split("\r\n");
        String[] parts = lines[0].split(" ");
        if (parts.length != 3 || !"GET".equals(parts[0])
                || !("HTTP/1.1".equals(parts[2]) || "HTTP/1.0".equals(parts[2]))) return null;
        String host = null;
        for (int i = 1; i < lines.length; i++) {
            int separator = lines[i].indexOf(':');
            if (separator < 0) return null;
            if ("Host".equalsIgnoreCase(lines[i].substring(0, separator))) {
                if (host != null) return null;
                host = lines[i].substring(separator + 1).trim();
            }
        }
        if (!("127.0.0.1:" + port).equals(host)) return null;
        URI request = URI.create(parts[1]);
        if (request.isAbsolute() || request.getRawAuthority() != null
                || !CALLBACK.equals(request.getRawPath()) || request.getRawFragment() != null
                || request.getRawQuery() == null) return null;
        Map<String, String> query = new HashMap<>();
        for (String field : request.getRawQuery().split("&")) {
            String[] item = field.split("=", 2);
            if (item.length != 2) return null;
            String key = URLDecoder.decode(item[0], "UTF-8");
            String value = URLDecoder.decode(item[1], "UTF-8");
            if (query.put(key, value) != null) return null;
        }
        return query;
    }

    private static void sendCallbackPage(Socket socket, boolean valid) throws IOException {
        // The return link carries no callback parameters and cannot authorize anything.
        String body = valid
            ? "<p>認証の応答を受け取りました。アプリで結果を確認してください。</p>"
                + "<p><a href='intent://chatgpt/return#Intent;scheme=auris-studio;package=org.auris.studio.gpui;end'>"
                + "Auris Studio に戻る / Return to Auris Studio</a></p>"
                + "<p>開かない場合はアプリを手動で開いてください。<br>Or reopen Auris Studio manually.</p>"
            : "<p>This sign-in request did not match. / この認証リクエストは一致しませんでした。</p>";
        byte[] page = ("<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width, initial-scale=1'>"
            + "<title>Auris Studio</title><h2>Auris Studio</h2>" + body).getBytes(StandardCharsets.UTF_8);
        String headers = (valid ? "HTTP/1.1 200 OK" : "HTTP/1.1 400 Bad Request")
            + "\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store"
            + "\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'"
            + "\r\nConnection: close\r\nContent-Length: " + page.length + "\r\n\r\n";
        OutputStream output = socket.getOutputStream();
        output.write(headers.getBytes(StandardCharsets.US_ASCII));
        output.write(page);
        output.flush();
    }

    private static JSONObject validateIdToken(String jwt, String client, String nonce) throws Exception {
        try {
            String[] parts = jwt.split("\\.", -1);
            if (parts.length != 3) throw new Problem("identity");
            Base64.Decoder decoder = Base64.getUrlDecoder();
            JSONObject header = new JSONObject(new String(decoder.decode(parts[0]), StandardCharsets.UTF_8));
            String kid = string(header, "kid");
            if (kid.isEmpty() || !"RS256".equals(string(header, "alg")) || header.has("crit")) {
                throw new Problem("identity");
            }
            JSONArray keys = request(JWKS, null, null).getJSONArray("keys");
            JSONObject jwk = null;
            for (int i = 0; i < keys.length(); i++) {
                JSONObject key = keys.getJSONObject(i);
                if (!kid.equals(string(key, "kid"))) continue;
                if (jwk != null) throw new Problem("identity");
                jwk = key;
            }
            if (jwk == null || !"RSA".equals(string(jwk, "kty"))
                    || !"sig".equals(jwk.optString("use", "sig"))
                    || !"RS256".equals(jwk.optString("alg", "RS256"))) throw new Problem("identity");
            BigInteger n = new BigInteger(1, decoder.decode(jwk.getString("n")));
            BigInteger e = new BigInteger(1, decoder.decode(jwk.getString("e")));
            if (n.bitLength() < 2048) throw new Problem("identity");
            Signature signature = Signature.getInstance("SHA256withRSA");
            signature.initVerify(KeyFactory.getInstance("RSA").generatePublic(new RSAPublicKeySpec(n, e)));
            signature.update((parts[0] + "." + parts[1]).getBytes(StandardCharsets.US_ASCII));
            if (!signature.verify(decoder.decode(parts[2]))) throw new Problem("identity");

            JSONObject claims = new JSONObject(new String(decoder.decode(parts[1]), StandardCharsets.UTF_8));
            long now = System.currentTimeMillis() / 1000;
            Object aud = claims.opt("aud");
            boolean matchingAudience = client.equals(aud);
            boolean multipleAudiences = false;
            if (aud instanceof JSONArray) {
                JSONArray values = (JSONArray) aud;
                for (int i = 0; i < values.length(); i++) matchingAudience |= client.equals(values.opt(i));
                multipleAudiences = values.length() > 1;
            }
            Object expiry = claims.opt("exp");
            Object notBefore = claims.opt("nbf");
            if (!ISSUER.equals(string(claims, "iss")) || !matchingAudience
                    || ((multipleAudiences || claims.has("azp")) && !client.equals(string(claims, "azp")))
                    || !(expiry instanceof Number) || ((Number) expiry).doubleValue() <= now
                    || (claims.has("nbf") && (!(notBefore instanceof Number)
                        || ((Number) notBefore).doubleValue() > now))
                    || !constantTimeEquals(nonce, string(claims, "nonce"))
                    || string(claims, "sub").isEmpty()) throw new Problem("identity");
            return claims;
        } catch (org.json.JSONException | java.security.GeneralSecurityException | IllegalArgumentException malformed) {
            throw new Problem("identity");
        }
    }

    static JSONObject refresh(String client, JSONObject old) throws Exception {
        JSONObject response = request(TOKEN, form("grant_type", "refresh_token",
            "client_id", client, "refresh_token", old.getString("refresh_token"), "resource", RESOURCE), null);
        return normalizeTokens(response, string(old, "id_token"), string(old, "refresh_token"), string(old, "scope"));
    }

    private static JSONObject normalizeTokens(JSONObject response, String idToken,
            String oldRefresh, String oldScope) throws Exception {
        String token = string(response, "access_token");
        long lifetime = response.optLong("expires_in", -1);
        if (!"bearer".equalsIgnoreCase(string(response, "token_type"))
                || !token.matches("[A-Za-z0-9._~+/=-]+") || lifetime <= 0
                || lifetime > TimeUnit.DAYS.toSeconds(365)) throw new Problem("tokens");
        return new JSONObject()
            .put("access_token", token)
            .put("refresh_token", response.has("refresh_token") ? string(response, "refresh_token") : oldRefresh)
            .put("id_token", idToken)
            .put("scope", response.has("scope") ? string(response, "scope") : oldScope)
            .put("expires_at", System.currentTimeMillis() + TimeUnit.SECONDS.toMillis(lifetime));
    }

    static JSONArray models(String token) throws Exception {
        return request(RESOURCE + "/models", null, token).getJSONArray("models");
    }

    static void revoke(String client, String refreshToken) throws Exception {
        for (int retry = 0; ; retry++) {
            try {
                JSONObject metadata = request(DISCOVERY, null, null);
                URI endpoint = URI.create(metadata.getString("revocation_endpoint"));
                if (!ISSUER.equals(string(metadata, "issuer")) || !"https".equals(endpoint.getScheme())
                        || !"auth.openai.com".equals(endpoint.getHost()) || endpoint.getUserInfo() != null
                        || (endpoint.getPort() != -1 && endpoint.getPort() != 443)
                        || endpoint.getFragment() != null) throw new Problem("auth");
                request(endpoint.toASCIIString(), form("token", refreshToken,
                    "token_type_hint", "refresh_token", "client_id", client), null);
                return;
            } catch (IOException error) {
                if (retry == 2 || (error instanceof ReplyError && ((ReplyError) error).status < 500)) throw error;
                Thread.sleep(400L << retry);
            }
        }
    }

    private static JSONObject request(String url, byte[] form, String bearer) throws Exception {
        HttpsURLConnection connection = (HttpsURLConnection) new URL(url).openConnection();
        connection.setConnectTimeout(TIMEOUT_MS);
        connection.setReadTimeout(TIMEOUT_MS);
        connection.setInstanceFollowRedirects(false);
        connection.setUseCaches(false);
        connection.setRequestProperty("Accept", "application/json");
        if (bearer != null) connection.setRequestProperty("Authorization", "Bearer " + bearer);
        try {
            if (form != null) {
                connection.setRequestMethod("POST");
                connection.setRequestProperty("Content-Type", "application/x-www-form-urlencoded");
                connection.setDoOutput(true);
                connection.setFixedLengthStreamingMode(form.length);
                try (OutputStream output = connection.getOutputStream()) {
                    output.write(form);
                }
            }
            int status = connection.getResponseCode();
            if (status != 200) {
                String error = "";
                try (InputStream input = connection.getErrorStream()) {
                    if (input != null) error = string(new JSONObject(readBody(input)), "error");
                } catch (org.json.JSONException | IOException ignored) {
                    // Intermediaries may return bodies which are not OAuth error objects.
                }
                throw new ReplyError(status, error);
            }
            try (InputStream input = connection.getInputStream()) {
                String body = readBody(input).trim();
                return body.isEmpty() ? new JSONObject() : new JSONObject(body);
            }
        } finally {
            connection.disconnect();
        }
    }

    private static String readBody(InputStream input) throws IOException {
        ByteArrayOutputStream body = new ByteArrayOutputStream();
        byte[] buffer = new byte[4096];
        int length;
        while ((length = input.read(buffer)) != -1) {
            if (body.size() + length > MAX_RESPONSE_BYTES) throw new IOException("Oversized response");
            body.write(buffer, 0, length);
        }
        return body.toString(StandardCharsets.UTF_8.name());
    }

    private static byte[] form(String... pairs) throws IOException {
        StringBuilder encoded = new StringBuilder();
        for (int i = 0; i < pairs.length; i += 2) {
            if (i != 0) encoded.append('&');
            encoded.append(URLEncoder.encode(pairs[i], "UTF-8"));
            encoded.append('=').append(URLEncoder.encode(pairs[i + 1], "UTF-8"));
        }
        return encoded.toString().getBytes(StandardCharsets.UTF_8);
    }

    private static String randomValue() {
        byte[] value = new byte[32];
        RANDOM.nextBytes(value);
        return Base64.getUrlEncoder().withoutPadding().encodeToString(value);
    }

    static String string(JSONObject object, String key) {
        Object value = object.opt(key);
        return value instanceof String ? (String) value : "";
    }

    private static boolean constantTimeEquals(String expected, String actual) {
        return actual != null && MessageDigest.isEqual(expected.getBytes(StandardCharsets.UTF_8),
            actual.getBytes(StandardCharsets.UTF_8));
    }
}

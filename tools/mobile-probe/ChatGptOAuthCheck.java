package org.auris.studio.gpui;

import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.Map;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;

/** Exercises the callback protocol with an IPv4 loopback socket and no OpenAI account. */
public final class ChatGptOAuthCheck {
    private ChatGptOAuthCheck() {}

    /** Runs the Android OAuth callback regression checks on the host JDK. */
    public static void main(String[] args) throws Exception {
        checkClientId("", "oaiapp_fixture", "oaiapp_fixture");
        checkClientId("", "issued.fixture", "issued.fixture");
        checkClientId("oaiapp_saved", null, "oaiapp_saved");
        checkClientId("oaiapp_saved", "oaiapp_saved", "oaiapp_saved");
        rejectClientId("", null);
        rejectClientId("", "");
        rejectClientId("", "dynamic_agent_client");
        rejectClientId("oaiapp_saved", "oaiapp_other");

        InetAddress loopback = InetAddress.getByAddress(new byte[] {127, 0, 0, 1});
        try (ServerSocket listener = new ServerSocket(0, 10, loopback)) {
            FutureTask<Map<String, String>> result = new FutureTask<>(
                () -> ChatGptOAuth.awaitCallback(listener, "fresh-state"));
            Thread receiver = new Thread(result, "oauth-callback-check");
            receiver.setDaemon(true);
            receiver.start();

            int port = listener.getLocalPort();
            String host = "127.0.0.1:" + port;
            reject(port, host, "/other?state=fresh-state&code=fixture", "callback path");
            reject(port, host, "/auth/callback?state=other&code=fixture", "callback state");
            reject(port, host, "/auth/callback?state=fresh-state&state=other&code=fixture", "duplicate state");
            reject(port, host, "/auth/callback?state=fresh-state&code=first&code=other", "duplicate code");
            reject(port, host, "/auth/callback?state=fresh-state", "missing authorization result");
            reject(port, host, "/auth/callback?state=fresh-state&code=fixture&iss=https://example.com", "foreign issuer");
            reject(port, "localhost:" + port, "/auth/callback?state=fresh-state&code=fixture", "loopback host");

            String response = exchange(port, host,
                "/auth/callback?state=fresh-state&code=fixture%2Bcode&client_id=oaiapp_fixture");
            check(response.startsWith("HTTP/1.1 200"), "matched callback");
            check(response.contains("Cache-Control: no-store"), "browser cache policy");
            check(!response.contains("fixture") && !response.contains("fresh-state"), "no authorization values echoed");
            check(response.contains("intent://chatgpt/return#Intent;scheme=auris-studio;package=org.auris.studio.gpui;end"),
                "package-specific return link");
            Map<String, String> callback = result.get(3, TimeUnit.SECONDS);
            check("fixture+code".equals(callback.get("code")), "encoded code");
            check("oaiapp_fixture".equals(callback.get("client_id")), "issued client ID");
        }
        System.out.println("Android ChatGPT OAuth callback checks passed.");
    }

    private static void checkClientId(String expected, String issued, String result) throws Exception {
        check(result.equals(ChatGptOAuth.callbackClientId(expected, issued)), "selected client ID");
    }

    private static void rejectClientId(String expected, String issued) throws Exception {
        try {
            ChatGptOAuth.callbackClientId(expected, issued);
        } catch (ChatGptOAuth.Problem error) {
            check("auth".equals(error.key), "client ID error");
            return;
        }
        throw new AssertionError("An invalid issued client ID was accepted.");
    }

    private static void reject(int port, String host, String path, String reason) throws Exception {
        String response = exchange(port, host, path);
        check(response.startsWith("HTTP/1.1 400") && !response.contains("intent://"), reason);
    }

    private static String exchange(int port, String host, String path) throws Exception {
        try (Socket browser = new Socket("127.0.0.1", port)) {
            browser.setSoTimeout(3000);
            String request = "GET " + path + " HTTP/1.1\r\nHost: " + host + "\r\n\r\n";
            browser.getOutputStream().write(request.getBytes(StandardCharsets.US_ASCII));
            return new String(browser.getInputStream().readAllBytes(), StandardCharsets.UTF_8);
        }
    }

    private static void check(boolean condition, String reason) {
        if (!condition) throw new AssertionError(reason);
    }
}

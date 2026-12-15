package org.auris.studio.gpui;

import android.content.Context;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.AtomicFile;
import android.util.Base64;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.security.MessageDigest;
import java.util.Arrays;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/** Stores bound ciphertext in app-private storage excluded from backup. */
final class AgentCredentials {
    private static final String RELAY_ALIAS = "auris.agent.relay";
    private static final String CHATGPT_ALIAS = "auris.agent.chatgpt";
    private static final int NONCE_BYTES = 12;
    private static final int TAG_BITS = 128;

    private AgentCredentials() {}

    static String read(Context context, String endpoint) {
        return read(relayFile(context, endpoint), endpoint, RELAY_ALIAS);
    }

    static void write(Context context, String endpoint, String credential) {
        write(relayFile(context, endpoint), endpoint, RELAY_ALIAS, credential);
    }

    static String readChatGpt(Context context) {
        return read(chatGptFile(context), CHATGPT_ALIAS, CHATGPT_ALIAS);
    }

    static void writeChatGpt(Context context, String credential) {
        write(chatGptFile(context), CHATGPT_ALIAS, CHATGPT_ALIAS, credential);
    }

    private static String read(AtomicFile file, String binding, String alias) {
        try {
            byte[] encrypted;
            try {
                encrypted = file.readFully();
            } catch (FileNotFoundException missing) {
                return null;
            }
            if (encrypted.length <= NONCE_BYTES + TAG_BITS / 8) {
                throw new IOException("Invalid encrypted credential");
            }
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.DECRYPT_MODE, key(alias, false), new GCMParameterSpec(
                TAG_BITS, encrypted, 0, NONCE_BYTES));
            cipher.updateAAD(binding.getBytes(StandardCharsets.UTF_8));
            return new String(cipher.doFinal(encrypted, NONCE_BYTES,
                encrypted.length - NONCE_BYTES), StandardCharsets.UTF_8);
        } catch (GeneralSecurityException | IOException | RuntimeException error) {
            throw new IllegalStateException("Could not open the encrypted credential");
        }
    }

    private static void write(AtomicFile file, String binding, String alias, String credential) {
        try {
            if (credential.isEmpty()) {
                file.delete();
                if (file.getBaseFile().exists()) {
                    throw new IOException("Could not clear the encrypted credential");
                }
                return;
            }
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.ENCRYPT_MODE, key(alias, true));
            cipher.updateAAD(binding.getBytes(StandardCharsets.UTF_8));
            byte[] nonce = cipher.getIV();
            if (nonce.length != NONCE_BYTES) {
                throw new GeneralSecurityException("Unexpected Keystore IV length");
            }
            byte[] plaintext = credential.getBytes(StandardCharsets.UTF_8);
            byte[] encrypted;
            try {
                encrypted = cipher.doFinal(plaintext);
            } finally {
                Arrays.fill(plaintext, (byte) 0);
            }
            FileOutputStream output = file.startWrite();
            try {
                output.write(nonce);
                output.write(encrypted);
                file.finishWrite(output);
            } catch (IOException | RuntimeException error) {
                file.failWrite(output);
                throw error;
            }
        } catch (GeneralSecurityException | IOException | RuntimeException error) {
            throw new IllegalStateException("Could not save the encrypted credential");
        }
    }

    private static AtomicFile relayFile(Context context, String endpoint) {
        try {
            byte[] id = MessageDigest.getInstance("SHA-256")
                .digest(endpoint.getBytes(StandardCharsets.UTF_8));
            return new AtomicFile(new File(context.getNoBackupFilesDir(), "agent-relay-"
                + Base64.encodeToString(id, Base64.NO_WRAP | Base64.NO_PADDING | Base64.URL_SAFE)));
        } catch (GeneralSecurityException error) {
            throw new IllegalStateException("Could not identify the relay credential");
        }
    }

    private static AtomicFile chatGptFile(Context context) {
        return new AtomicFile(new File(context.getNoBackupFilesDir(), "agent-chatgpt"));
    }

    private static SecretKey key(String alias, boolean create) throws GeneralSecurityException, IOException {
        KeyStore store = KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        KeyStore.Entry entry = store.getEntry(alias, null);
        if (entry instanceof KeyStore.SecretKeyEntry) {
            return ((KeyStore.SecretKeyEntry) entry).getSecretKey();
        }
        if (!create) {
            throw new GeneralSecurityException("Missing encrypted credential key");
        }
        KeyGenerator generator = KeyGenerator.getInstance(
            KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        generator.init(new KeyGenParameterSpec.Builder(alias,
            KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build());
        return generator.generateKey();
    }
}

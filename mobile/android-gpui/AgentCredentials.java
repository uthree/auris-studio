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

/** Stores only endpoint-bound ciphertext in app-private storage excluded from backup. */
final class AgentCredentials {
    private static final String ALIAS = "auris.agent.relay";
    private static final int NONCE_BYTES = 12;
    private static final int TAG_BITS = 128;

    private AgentCredentials() {}

    static String read(Context context, String endpoint) {
        try {
            byte[] encrypted;
            try {
                encrypted = file(context, endpoint).readFully();
            } catch (FileNotFoundException missing) {
                return null;
            }
            if (encrypted.length <= NONCE_BYTES + TAG_BITS / 8) {
                throw new IOException("Invalid relay credential");
            }
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.DECRYPT_MODE, key(false), new GCMParameterSpec(
                TAG_BITS, encrypted, 0, NONCE_BYTES));
            cipher.updateAAD(endpoint.getBytes(StandardCharsets.UTF_8));
            return new String(cipher.doFinal(encrypted, NONCE_BYTES,
                encrypted.length - NONCE_BYTES), StandardCharsets.UTF_8);
        } catch (GeneralSecurityException | IOException | RuntimeException error) {
            throw new IllegalStateException("Could not open the relay credential");
        }
    }

    static void write(Context context, String endpoint, String credential) {
        try {
            AtomicFile file = file(context, endpoint);
            if (credential.isEmpty()) {
                file.delete();
                if (file.getBaseFile().exists()) {
                    throw new IOException("Could not clear the relay credential");
                }
                return;
            }
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.ENCRYPT_MODE, key(true));
            cipher.updateAAD(endpoint.getBytes(StandardCharsets.UTF_8));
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
            throw new IllegalStateException("Could not save the relay credential");
        }
    }

    private static AtomicFile file(Context context, String endpoint)
        throws GeneralSecurityException {
        byte[] id = MessageDigest.getInstance("SHA-256")
            .digest(endpoint.getBytes(StandardCharsets.UTF_8));
        return new AtomicFile(new File(context.getNoBackupFilesDir(), "agent-relay-"
            + Base64.encodeToString(id, Base64.NO_WRAP | Base64.NO_PADDING | Base64.URL_SAFE)));
    }

    private static SecretKey key(boolean create) throws GeneralSecurityException, IOException {
        KeyStore store = KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        KeyStore.Entry entry = store.getEntry(ALIAS, null);
        if (entry instanceof KeyStore.SecretKeyEntry) {
            return ((KeyStore.SecretKeyEntry) entry).getSecretKey();
        }
        if (!create) {
            throw new GeneralSecurityException("Missing relay credential key");
        }
        KeyGenerator generator = KeyGenerator.getInstance(
            KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        generator.init(new KeyGenParameterSpec.Builder(ALIAS,
            KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build());
        return generator.generateKey();
    }
}

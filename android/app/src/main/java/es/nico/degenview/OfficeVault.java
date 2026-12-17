package es.nico.degenview;

import android.content.Context;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.AtomicFile;

import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.util.Arrays;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/** One device-local Access secret. No plaintext fallback, backup or diagnostic payload. */
final class OfficeVault {
    private static final String NAME = "es.nico.degenview.office.v1";
    private static final String PROVIDER = "AndroidKeyStore";
    private static final int MAX_BYTES = 8192;
    private OfficeVault() {}

    static synchronized String call(Context app, String op, String value) {
        try {
            AtomicFile file = new AtomicFile(new File(app.getNoBackupFilesDir(), NAME));
            KeyStore ks = KeyStore.getInstance(PROVIDER);
            ks.load(null);
            if ("delete".equals(op)) {
                file.delete();
                if (ks.containsAlias(NAME)) ks.deleteEntry(NAME);
                return !file.getBaseFile().exists() && !ks.containsAlias(NAME) ? "ok" : null;
            }
            if ("read".equals(op)) {
                if (!ks.containsAlias(NAME)) return null;
                return read(file, (SecretKey) ks.getKey(NAME, null));
            }
            if (!"write".equals(op) || value == null || value.isEmpty()) return null;
            byte[] plain = value.getBytes(StandardCharsets.UTF_8);
            if (plain.length > MAX_BYTES) return null;
            SecretKey key;
            if (ks.containsAlias(NAME)) {
                key = (SecretKey) ks.getKey(NAME, null);
            } else {
                KeyGenerator gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER);
                gen.init(new KeyGenParameterSpec.Builder(NAME,
                        KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                        .setKeySize(256).setRandomizedEncryptionRequired(true).build());
                key = gen.generateKey();
            }
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.ENCRYPT_MODE, key);
            byte[] iv = cipher.getIV();
            if (iv.length != 12) return null;
            cipher.updateAAD(NAME.getBytes(StandardCharsets.UTF_8));
            byte[] ciphertext = cipher.doFinal(plain);
            Arrays.fill(plain, (byte) 0);
            FileOutputStream stream = file.startWrite();
            try {
                stream.write(iv);
                stream.write(ciphertext);
                file.finishWrite(stream);
            } catch (Exception ignored) {
                file.failWrite(stream);
                return null;
            }
            return value.equals(read(file, key)) ? "ok" : null;
        } catch (Exception ignored) {
            return null;
        }
    }

    private static String read(AtomicFile file, SecretKey key) throws Exception {
        if (file.getBaseFile().length() > MAX_BYTES + 28) return null;
        byte[] blob = file.readFully();
        if (blob.length <= 28 || blob.length > MAX_BYTES + 28) return null;
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.DECRYPT_MODE, key, new GCMParameterSpec(128, blob, 0, 12));
        cipher.updateAAD(NAME.getBytes(StandardCharsets.UTF_8));
        byte[] plain = cipher.doFinal(blob, 12, blob.length - 12);
        String result = new String(plain, StandardCharsets.UTF_8);
        Arrays.fill(plain, (byte) 0);
        return result;
    }
}

package dev.relay.mobile;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;
import org.json.JSONObject;

final class IdentityStore {
    private static final String ALIAS = "relay.identity.v1";
    private final SharedPreferences preferences;
    IdentityStore(Context context) { preferences = context.getSharedPreferences("relay_secure", Context.MODE_PRIVATE); }
    private SecretKey key(boolean create) throws Exception {
        KeyStore store = KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        if (store.containsAlias(ALIAS)) return (SecretKey) store.getKey(ALIAS, null);
        if (!create) throw new IllegalStateException("Relay identity key is unavailable");
        KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        generator.init(new KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setRandomizedEncryptionRequired(true).build());
        return generator.generateKey();
    }
    synchronized JSONObject load() throws Exception {
        String stored = preferences.getString("identity", null);
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        if (stored != null) {
            byte[] data = Base64.decode(stored, Base64.NO_WRAP);
            if (data.length < 29 || data[0] != 12) throw new IllegalStateException("Invalid stored identity");
            byte[] iv = java.util.Arrays.copyOfRange(data, 1, 13);
            cipher.init(Cipher.DECRYPT_MODE, key(false), new GCMParameterSpec(128, iv));
            return new JSONObject(new String(cipher.doFinal(data, 13, data.length - 13), StandardCharsets.UTF_8));
        }
        JSONObject identity = NativeBridge.identity();
        cipher.init(Cipher.ENCRYPT_MODE, key(true));
        byte[] iv = cipher.getIV();
        if (iv.length != 12) throw new IllegalStateException("Unsupported Keystore IV");
        byte[] encrypted = cipher.doFinal(identity.toString().getBytes(StandardCharsets.UTF_8));
        byte[] data = new byte[1 + iv.length + encrypted.length];
        data[0] = (byte) iv.length;
        System.arraycopy(iv, 0, data, 1, iv.length);
        System.arraycopy(encrypted, 0, data, 1 + iv.length, encrypted.length);
        if (!preferences.edit().putString("identity", Base64.encodeToString(data, Base64.NO_WRAP)).commit())
            throw new IllegalStateException("Could not save Relay identity");
        return identity;
    }
}
// SPDX-License-Identifier: GPL-3.0-or-later
package org.nekozame.tunes;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;
import java.security.KeyStore;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/**
 * Your servers' passwords and tokens, the way the TUI keeps them in the system's keyring:
 * here sealed with a key in Android's keystore (which never leaves it), and only the sealed
 * text kept in the app's own preferences. Never a plain password in a file.
 */
final class Secrets {
    static final String KEY = "nekozame-tunes";

    static SecretKey key() throws Exception {
        KeyStore ks = KeyStore.getInstance("AndroidKeyStore");
        ks.load(null);
        if (!ks.containsAlias(KEY)) {
            KeyGenerator g = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
            g.init(new KeyGenParameterSpec.Builder(KEY, KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .build());
            g.generateKey();
        }
        return (SecretKey) ks.getKey(KEY, null);
    }

    static SharedPreferences prefs(Context c) {
        return c.getSharedPreferences("secrets", Context.MODE_PRIVATE);
    }

    static boolean keep(Context c, String name, String secret) {
        try {
            Cipher ci = Cipher.getInstance("AES/GCM/NoPadding");
            ci.init(Cipher.ENCRYPT_MODE, key());
            byte[] sealed = ci.doFinal(secret.getBytes("UTF-8"));
            String v = Base64.encodeToString(ci.getIV(), Base64.NO_WRAP) + ":" + Base64.encodeToString(sealed, Base64.NO_WRAP);
            return prefs(c).edit().putString(name, v).commit();
        } catch (Exception e) {
            return false;
        }
    }

    static String get(Context c, String name) {
        try {
            String v = prefs(c).getString(name, null);
            if (v == null) return "";
            String[] p = v.split(":", 2);
            Cipher ci = Cipher.getInstance("AES/GCM/NoPadding");
            ci.init(Cipher.DECRYPT_MODE, key(), new GCMParameterSpec(128, Base64.decode(p[0], Base64.NO_WRAP)));
            return new String(ci.doFinal(Base64.decode(p[1], Base64.NO_WRAP)), "UTF-8");
        } catch (Exception e) {
            return "";
        }
    }

    static void forget(Context c, String name) {
        prefs(c).edit().remove(name).commit();
    }
}

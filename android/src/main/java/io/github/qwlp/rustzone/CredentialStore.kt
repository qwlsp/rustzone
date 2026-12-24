package io.github.qwlp.rustzone

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import org.json.JSONObject
import java.nio.charset.StandardCharsets
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Hardware-backed encrypted credential storage using Android Keystore (AES-256-GCM)
 * and private [android.content.SharedPreferences].
 *
 * Requires API 23+ (RustZone targets minSdk 26) and zero third-party dependencies.
 */
object CredentialStore {
    private const val KEYSTORE_PROVIDER = "AndroidKeyStore"
    private const val KEY_ALIAS = "rustzone_dmu_creds_v1"
    private const val PREFS_NAME = "rustzone_secure_creds"
    private const val KEY_IV = "dmu_creds_iv"
    private const val KEY_CT = "dmu_creds_ct"
    private const val TRANSFORMATION = "AES/GCM/NoPadding"
    private const val GCM_TAG_BITS = 128

    data class Credentials(val username: String, val password: String)

    @Synchronized
    fun saveJson(context: Context, jsonPayload: String): Boolean = save(context, jsonPayload, true)

    private fun resetInvalidKey(context: Context) {
        KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null); deleteEntry(KEY_ALIAS) }
        clear(context)
    }

    private fun save(context: Context, jsonPayload: String, retry: Boolean): Boolean {
        return try {
            val secretKey = getOrCreateKey()
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, secretKey)
            val iv = cipher.iv
            val ciphertext = cipher.doFinal(jsonPayload.toByteArray(StandardCharsets.UTF_8))

            val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            prefs.edit()
                .putString(KEY_IV, Base64.encodeToString(iv, Base64.NO_WRAP))
                .putString(KEY_CT, Base64.encodeToString(ciphertext, Base64.NO_WRAP))
                .commit()
        } catch (e: java.security.GeneralSecurityException) {
            if (retry && (e is android.security.keystore.KeyPermanentlyInvalidatedException || e is java.security.UnrecoverableKeyException)) {
                runCatching { resetInvalidKey(context); save(context, jsonPayload, false) }.getOrDefault(false)
            } else false
        } catch (_: Throwable) {
            false
        }
    }

    @Synchronized
    fun loadJson(context: Context): String? {
        return try {
            val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            val ivB64 = prefs.getString(KEY_IV, null) ?: return null
            val ctB64 = prefs.getString(KEY_CT, null) ?: return null
            val iv = Base64.decode(ivB64, Base64.NO_WRAP)
            val ct = Base64.decode(ctB64, Base64.NO_WRAP)

            val secretKey = getExistingKey() ?: return null
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, secretKey, GCMParameterSpec(GCM_TAG_BITS, iv))
            val plain = cipher.doFinal(ct)
            String(plain, StandardCharsets.UTF_8)
        } catch (e: java.security.GeneralSecurityException) {
            if (e is android.security.keystore.KeyPermanentlyInvalidatedException || e is java.security.UnrecoverableKeyException) {
                runCatching { resetInvalidKey(context) }
            }
            null
        } catch (_: Throwable) {
            null
        }
    }

    fun loadParsed(context: Context): Credentials? {
        return parse(loadJson(context).orEmpty())
    }

    fun parse(raw: String): Credentials? {
        if (raw.isEmpty()) return null
        return try {
            val obj = JSONObject(raw)
            val user = obj.optString("username", "").trim()
            val pass = obj.optString("password", "")
            if (user.isNotEmpty() && pass.isNotEmpty()) {
                Credentials(user, pass)
            } else {
                null
            }
        } catch (_: Throwable) {
            null
        }
    }

    @Synchronized
    fun clear(context: Context): Boolean {
        return try {
            val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            prefs.edit().remove(KEY_IV).remove(KEY_CT).commit()
        } catch (_: Throwable) {
            false
        }
    }

    private fun getExistingKey(): SecretKey? {
        val ks = KeyStore.getInstance(KEYSTORE_PROVIDER)
        ks.load(null)
        return ks.getKey(KEY_ALIAS, null) as? SecretKey
    }

    private fun getOrCreateKey(): SecretKey {
        getExistingKey()?.let { return it }
        val keyGen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE_PROVIDER)
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        keyGen.init(spec)
        return keyGen.generateKey()
    }
}

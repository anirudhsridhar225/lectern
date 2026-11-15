package app.lectern.reader

import android.app.Activity
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.security.KeyStore
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

@InvokeArg
class SealArgs {
    var plaintext: String = ""
}

@InvokeArg
class OpenArgs {
    var sealed: String = ""
}

/**
 * Device secrets (the P2P identity key, the sync-server refresh token), sealed with a
 * non-exportable AES-256-GCM key that never leaves the Android Keystore. The Rust core
 * keeps only the sealed bytes in its database (src-tauri/src/secrets.rs), so a copied
 * or backed-up database is useless on any other device.
 *
 * Called from Rust only (PluginHandle::run_mobile_plugin); not exposed to the webview.
 */
@TauriPlugin
class KeystorePlugin(activity: Activity) : Plugin(activity) {
    private val alias = "lectern-device-secrets"
    private val ivBytes = 12
    private val tagBits = 128

    private fun existingKey(): SecretKey? {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        return ks.getKey(alias, null) as? SecretKey
    }

    private fun key(): SecretKey {
        existingKey()?.let { return it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build()
        )
        return gen.generateKey()
    }

    /** plaintext (UTF-8) → base64(iv ‖ ciphertext ‖ tag). */
    @Command
    fun seal(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(SealArgs::class.java)
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, key())
            val out = cipher.iv + cipher.doFinal(args.plaintext.toByteArray(Charsets.UTF_8))
            invoke.resolve(JSObject().put("sealed", Base64.encodeToString(out, Base64.NO_WRAP)))
        } catch (e: Exception) {
            invoke.reject("Keystore seal failed: ${e.message}")
        }
    }

    /**
     * Rejects with code `KEY_GONE` when the value can never be opened on this device (no
     * key, e.g. after "clear data" or a restore onto another phone, or a key that didn't seal
     * it). Rust treats that as "no secret". Any other failure is reported as an error, so a
     * passing glitch can't make the app mint a new device identity.
     */
    @Command
    fun open(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(OpenArgs::class.java)
            val raw = Base64.decode(args.sealed, Base64.NO_WRAP)
            val key = existingKey()
            if (key == null || raw.size <= ivBytes) {
                invoke.reject("No Keystore key can open this value", KEY_GONE)
                return
            }
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(tagBits, raw, 0, ivBytes))
            val plain = cipher.doFinal(raw, ivBytes, raw.size - ivBytes)
            invoke.resolve(JSObject().put("plaintext", String(plain, Charsets.UTF_8)))
        } catch (e: AEADBadTagException) {
            invoke.reject("Sealed with a different Keystore key", KEY_GONE)
        } catch (e: Exception) {
            invoke.reject("Keystore open failed: ${e.message}")
        }
    }

    companion object {
        const val KEY_GONE = "KEY_GONE"
    }
}

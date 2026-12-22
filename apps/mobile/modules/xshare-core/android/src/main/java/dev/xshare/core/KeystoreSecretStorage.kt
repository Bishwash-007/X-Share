package dev.xshare.core

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import uniffi.xshare_ffi.SecretStorage
import uniffi.xshare_ffi.StorageException

/**
 * The core's secret store on Android: each secret is encrypted with AES-256-GCM
 * under a key generated inside Android Keystore (hardware-backed where the
 * device has it) that can never be exported. Only `IV || ciphertext` is written,
 * to app-private storage. A copy of these files is useless off this device.
 */
class KeystoreSecretStorage(private val dir: File) : SecretStorage {
  private companion object {
    const val KEYSTORE = "AndroidKeyStore"
    const val WRAP_ALIAS = "dev.xshare.secret-wrap.v1"
    const val TRANSFORMATION = "AES/GCM/NoPadding"
    const val IV_BYTES = 12
    const val TAG_BITS = 128
    val SAFE_NAME = Regex("^[A-Za-z0-9._-]{1,64}$")
  }

  init {
    dir.mkdirs()
  }

  private fun fail(message: String, cause: Throwable? = null): StorageException {
    val detail = cause?.javaClass?.simpleName?.let { "$message ($it)" } ?: message
    return StorageException.Failed(detail)
  }

  private fun fileFor(name: String): File {
    if (!SAFE_NAME.matches(name)) throw fail("invalid secret name")
    return File(dir, "$name.bin")
  }

  @Synchronized
  private fun wrapKey(): SecretKey {
    val ks = KeyStore.getInstance(KEYSTORE).apply { load(null) }
    (ks.getKey(WRAP_ALIAS, null) as? SecretKey)?.let { return it }
    val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
    gen.init(
      KeyGenParameterSpec.Builder(
          WRAP_ALIAS,
          KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .setKeySize(256)
        .build()
    )
    return gen.generateKey()
  }

  override fun load(name: String): ByteArray? {
    val file = fileFor(name)
    if (!file.exists()) return null
    try {
      val blob = file.readBytes()
      if (blob.size <= IV_BYTES) throw fail("stored secret is damaged")
      val cipher = Cipher.getInstance(TRANSFORMATION)
      cipher.init(
        Cipher.DECRYPT_MODE,
        wrapKey(),
        GCMParameterSpec(TAG_BITS, blob, 0, IV_BYTES),
      )
      return cipher.doFinal(blob, IV_BYTES, blob.size - IV_BYTES)
    } catch (e: StorageException) {
      throw e
    } catch (e: Exception) {
      // Never include the exception message: it could echo key material.
      throw fail("could not unlock the stored secret", e)
    }
  }

  override fun store(name: String, secret: ByteArray) {
    val file = fileFor(name)
    try {
      val cipher = Cipher.getInstance(TRANSFORMATION)
      cipher.init(Cipher.ENCRYPT_MODE, wrapKey())
      val iv = cipher.iv
      check(iv.size == IV_BYTES)
      val sealed = cipher.doFinal(secret)
      val tmp = File(dir, "$name.tmp")
      tmp.writeBytes(iv + sealed)
      if (!tmp.renameTo(file)) throw fail("could not save the secret")
    } catch (e: StorageException) {
      throw e
    } catch (e: Exception) {
      throw fail("could not protect the secret", e)
    }
  }

  override fun delete(name: String) {
    val file = fileFor(name)
    if (file.exists() && !file.delete()) throw fail("could not delete the secret")
  }
}

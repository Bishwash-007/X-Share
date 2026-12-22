package dev.xshare.core

import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.net.Uri
import android.provider.DocumentsContract
import androidx.documentfile.provider.DocumentFile

/**
 * The folder the user chose for received files, through Android's folder
 * picker (Storage Access Framework). No custom folder means Downloads/XShare.
 *
 * XShare keeps a persistable permission for the chosen tree only; it never
 * asks for broad storage access.
 */
class SaveFolder(private val context: Context, private val prefs: SharedPreferences) {
  private val resolver = context.contentResolver

  fun current(): Uri? = prefs.getString(KEY, null)?.let(Uri::parse)

  /** What the Settings row shows. */
  fun label(): String {
    val uri = current() ?: return DEFAULT_LABEL
    val name = runCatching { DocumentFile.fromTreeUri(context, uri)?.name }.getOrNull()
    if (!name.isNullOrBlank()) return name
    // A deleted folder has no name; show the path from the tree id ("primary:Documents/X").
    return runCatching { DocumentsContract.getTreeDocumentId(uri).substringAfter(':') }
      .getOrNull()
      ?.takeIf { it.isNotBlank() } ?: "Chosen folder"
  }

  /** The permission is still held and the folder still exists and takes new files. */
  fun isAvailable(): Boolean {
    val uri = current() ?: return false
    val held = resolver.persistedUriPermissions.any { it.uri == uri && it.isWritePermission }
    if (!held) return false
    val dir = runCatching { DocumentFile.fromTreeUri(context, uri) }.getOrNull() ?: return false
    return runCatching { dir.exists() && dir.isDirectory && dir.canWrite() }.getOrDefault(false)
  }

  fun tree(): DocumentFile? = current()?.let { DocumentFile.fromTreeUri(context, it) }

  /** Keeps access to [uri] across restarts and makes it the save folder. */
  fun set(uri: Uri) {
    resolver.takePersistableUriPermission(uri, FLAGS)
    val old = current()
    if (old != null && old != uri) release(old)
    prefs.edit().putString(KEY, uri.toString()).apply()
  }

  /** Back to Downloads/XShare. */
  fun reset() {
    current()?.let(::release)
    prefs.edit().remove(KEY).apply()
  }

  private fun release(uri: Uri) {
    runCatching { resolver.releasePersistableUriPermission(uri, FLAGS) }
  }

  companion object {
    const val DEFAULT_LABEL = "Downloads/XShare"
    private const val KEY = "saveFolderUri"
    private const val FLAGS =
      Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION

    /**
     * [wanted] if no file in [dir] has that name, else "stem (n).ext" with the
     * smallest free n ≥ 1. A name without a dot gets "name (n)".
     */
    fun freeName(dir: DocumentFile, wanted: String): String =
      freeName(dir.listFiles().mapNotNull { it.name }.toSet(), wanted)

    fun freeName(taken: Set<String>, wanted: String): String {
      if (wanted !in taken) return wanted
      val dot = wanted.lastIndexOf('.')
      val (stem, ext) = if (dot > 0) wanted.substring(0, dot) to wanted.substring(dot) else wanted to ""
      var n = 1
      while ("$stem ($n)$ext" in taken) n++
      return "$stem ($n)$ext"
    }
  }
}

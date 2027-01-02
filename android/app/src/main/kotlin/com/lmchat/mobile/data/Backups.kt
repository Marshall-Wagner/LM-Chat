package com.lmchat.mobile.data

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import com.lmchat.mobile.crypto.Hex
import com.lmchat.mobile.crypto.SealedFile
import com.lmchat.mobile.crypto.SealedFile.Unusable.Kind
import com.lmchat.mobile.crypto.VaultKeys
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONException

/**
 * Backup files: those the user saves, and one a day on its own in a folder of their choice. They are encrypted with a
 * code of 30 digits, which the user writes down. The desktop app can read them, and the other way around.
 */
class Backups(private val context: Context, private val store: Store, private val device: String) {
    private val exchange = Exchange(store)
    private val resolver: ContentResolver = context.contentResolver

    /** Only one file is written or read at a time. */
    private val mutex = Mutex()

    data class Status(
        /** Whether there is a code */
        val ready: Boolean,
        val auto: Boolean,
        /** The name of the folder */
        val folder: String?,
        val last: Long?,
        /** Why the last automatic one failed */
        val problem: String?,
    )

    class Summary(val createdAt: Long, val device: String, val counts: Counts)

    private suspend fun setting(name: String): String? = store.setting(name)?.ifEmpty { null }

    suspend fun status() = Status(code() != null, setting(AUTO) == "1", setting(FOLDER_NAME), setting(LAST)?.toLongOrNull(), setting(PROBLEM))

    /** Null if there is none yet, or if it can't be read anymore. */
    suspend fun code(): String? = store.secrets()[CODE]

    suspend fun saveCode(code: String) = store.saveSecret(CODE, code)

    // Writing

    /** Writes a backup to a file that the user has just created. */
    suspend fun export(to: Uri): Counts = mutex.withLock {
        val code = code() ?: throw Problem("There is no code for backups yet.")
        try {
            write(code, to)
        } catch (e: Problem) {
            // An empty file that looks like a backup is worse than none.
            delete(to)
            throw e
        }
    }

    /** Everything is written to a file of this app and read again before the other file is touched. */
    private suspend fun write(code: String, to: Uri): Counts = withContext(Dispatchers.IO) {
        val own = File(context.cacheDir, "backup.part")
        try {
            val counts = SealedFile.Writer(BufferedOutputStream(FileOutputStream(own)), code).use { out ->
                val writer = RecordWriter(out)
                exchange.export(device, writer::put).also {
                    writer.flush()
                    out.finish()
                }
            }
            val found = look(code) { own.inputStream() }.counts
            if (found.chats != counts.chats || found.messages != counts.messages || found.translations != counts.translations) {
                throw Problem("The backup could not be read again after it was written.")
            }
            val out = resolver.openOutputStream(to, "wt") ?: throw IOException("the file can't be opened")
            own.inputStream().use { file -> out.use { file.copyTo(it) } }
            counts
        } catch (e: IOException) {
            throw Problem("The backup could not be written: ${e.inWords()}")
        } catch (_: SecurityException) {
            throw Problem("LM Chat may not write there anymore. Choose the folder again.")
        } finally {
            own.delete()
        }
    }

    private fun delete(file: Uri): Boolean = try {
        DocumentsContract.deleteDocument(resolver, file)
    } catch (_: Exception) {
        // Other apps provide these files, and they can fail in any way.
        false
    }

    // Reading

    private fun open(file: Uri) = resolver.openInputStream(file) ?: throw IOException("the file can't be opened")

    /** Checks the whole file, before anything of it is used. */
    private fun look(code: String, open: () -> InputStream): Summary = SealedFile.Reader(BufferedInputStream(open()), code).use { input ->
        val reader = RecordReader(input)
        try {
            val head = reader.next()?.takeIf { it.getString("t") == "head" } ?: throw Problem(NOT_A_BACKUP)
            if (head.getInt("version") > RECORDS_VERSION) throw Problem("This backup comes from a newer version of LM Chat. Update the app first.")
            Summary(head.getLong("created_at"), head.getString("device"), Exchange.count(head, reader::next))
        } catch (_: JSONException) {
            throw Problem(UNREADABLE)
        }
    }

    private suspend fun <T> reading(work: suspend () -> T): T = withContext(Dispatchers.IO) {
        try {
            work()
        } catch (e: SealedFile.Unusable) {
            throw Problem(
                when (e.kind!!) {
                    Kind.NOT_A_BACKUP -> NOT_A_BACKUP
                    Kind.WRONG_CODE -> WRONG_CODE
                    Kind.DAMAGED -> "This backup is damaged or incomplete."
                },
            )
        } catch (e: IOException) {
            throw Problem("The file could not be read: ${e.inWords()}")
        } catch (_: SecurityException) {
            throw Problem("LM Chat may not read this file. Choose it again.")
        }
    }

    /** What is in a backup. Without a code from the user, the saved one is tried. Null if that is not the right one. */
    suspend fun look(file: Uri, typed: String?): Summary? = reading {
        // If there is no code, this still finds out whether the file is a backup at all.
        val code = typed ?: code() ?: "0".repeat(VaultKeys.CODE_LENGTH)
        try {
            look(code) { open(file) }
        } catch (e: SealedFile.Unusable) {
            if (typed != null || e.kind != Kind.WRONG_CODE) throw e
            null
        }
    }

    suspend fun import(file: Uri, typed: String?): Counts = mutex.withLock {
        reading {
            val code = typed ?: code() ?: throw Problem(WRONG_CODE)
            look(code) { open(file) }
            SealedFile.Reader(BufferedInputStream(open(file)), code).use { input ->
                val reader = RecordReader(input)
                exchange.merge(Exchange.From.BACKUP, reader::next)
            }
        }
    }

    // Automatic backups

    /** Turns automatic backups on, in a folder that the user has just chosen. */
    suspend fun setFolder(tree: Uri) {
        val access = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        try {
            resolver.takePersistableUriPermission(tree, access)
        } catch (_: SecurityException) {
            throw Problem("LM Chat can't keep the access to this folder. Choose another one.")
        }
        val old = setting(FOLDER)?.let(Uri::parse)
        if (old != null && old != tree) {
            try {
                resolver.releasePersistableUriPermission(old, access)
            } catch (_: SecurityException) {
                // It was taken back already.
            }
        }
        val name = try {
            resolver.query(folderOf(tree), arrayOf(Document.COLUMN_DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
        } catch (_: Exception) {
            null
        }
        store.saveSetting(FOLDER, "$tree")
        store.saveSetting(FOLDER_NAME, name ?: "The chosen folder")
        // The new folder has none yet.
        for (setting in listOf(SEEN, LAST, PROBLEM)) store.saveSetting(setting, "")
        setAuto(true)
    }

    suspend fun setAuto(on: Boolean) = store.saveSetting(AUTO, if (on) "1" else "0")

    /** Makes an automatic backup if one is due, or if the user asks for it. Returns whether it did. */
    suspend fun automatic(asked: Boolean): Boolean = mutex.withLock {
        val folder = setting(FOLDER)?.let(Uri::parse)
        if (setting(AUTO) != "1" || folder == null || store.vault.value == Vault.LOCKED) return false
        val looks = store.read { db -> LOOKS.joinToString { query -> db.rows(query) { it.getString(0) }.single() } }
        // A clock that was wrong once must not stop backups for years.
        val waited = System.currentTimeMillis() - (setting(LAST)?.toLongOrNull() ?: 0)
        if (!asked && (waited in 0..<DAY || looks == setting(SEEN))) return false
        try {
            val code = code() ?: return false
            val own = "lm-chat-auto-${deviceId()}-"
            withContext(Dispatchers.IO) { writeTo(folder, own, code) }
        } catch (e: Problem) {
            // The user can lock the app at any time.
            if (store.vault.value == Vault.LOCKED) return false
            store.saveSetting(PROBLEM, e.message.orEmpty())
            throw e
        }
        store.saveSetting(LAST, "${System.currentTimeMillis()}")
        store.saveSetting(SEEN, looks)
        store.saveSetting(PROBLEM, "")
        true
    }

    private suspend fun writeTo(tree: Uri, own: String, code: String) {
        // One that was cut off, because Android ended the app
        setting(UNFINISHED)?.let { delete(Uri.parse(it)) }
        val time = LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyy-MM-dd-HHmmss", Locale.ROOT))
        val file = try {
            DocumentsContract.createDocument(resolver, folderOf(tree), TYPE, "$own$time$END")
        } catch (_: Exception) {
            null
        } ?: throw Problem("LM Chat can't write to the folder for backups anymore. Choose it again.")
        store.saveSetting(UNFINISHED, "$file")
        try {
            write(code, file)
        } catch (e: Problem) {
            delete(file)
            throw e
        } finally {
            store.saveSetting(UNFINISHED, "")
        }
        cleanUp(tree, own)
    }

    /** Deletes all but the newest automatic backups of this phone. */
    private fun cleanUp(tree: Uri, own: String) {
        val files: List<Pair<String, String>>? = try {
            val all = DocumentsContract.buildChildDocumentsUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
            resolver.query(all, arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME), null, null, null)?.use { row ->
                buildList { while (row.moveToNext()) add(row.getString(0) to row.getString(1).orEmpty()) }
            }
        } catch (_: Exception) {
            null
        }
        // The date is in the name.
        val backups = files.orEmpty().filter { (_, name) -> name.startsWith(own) && name.endsWith(END) }.sortedByDescending { it.second }
        for ((id, _) in backups.drop(KEPT)) delete(DocumentsContract.buildDocumentUriUsingTree(tree, id))
    }

    private fun folderOf(tree: Uri): Uri = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))

    /** Tells the files of this phone from those of other devices in the same folder. */
    private suspend fun deviceId(): String = setting(DEVICE) ?: Hex.encode(VaultKeys.newSalt().copyOf(3)).also { store.saveSetting(DEVICE, it) }

    companion object {
        const val KEPT = 5
        const val END = ".lmchat"

        /** There is no better one for a format of its own. */
        const val TYPE = "application/octet-stream"

        private const val DAY = 24 * 60 * 60 * 1000L
        private const val NOT_A_BACKUP = "This file is not a backup of LM Chat."
        private const val WRONG_CODE = "This code doesn't fit the backup."

        /** The secret with the code */
        private const val CODE = "backup_code"

        // Settings
        private const val AUTO = "backup_auto"
        private const val FOLDER = "backup_folder"
        private const val FOLDER_NAME = "backup_folder_name"
        private const val DEVICE = "backup_device"
        private const val PROBLEM = "backup_problem"
        private const val UNFINISHED = "backup_unfinished"
        /** When the last automatic one was made, and what the database looked like then */
        private const val LAST = "backup_last"
        private const val SEEN = "backup_seen"

        /** These give something else after every change that is worth a backup. */
        private val LOOKS = listOf(
            "SELECT COUNT(*) || ' ' || COALESCE(MAX(id), 0) FROM messages",
            "SELECT COUNT(*) || ' ' || COALESCE(SUM(edited_at), 0) FROM chats",
            "SELECT COUNT(*) || ' ' || COALESCE(SUM(edited_at), 0) FROM assistants",
            "SELECT COUNT(*) || ' ' || COALESCE(MAX(id), 0) FROM translations",
            "SELECT COUNT(*) || ' ' || COALESCE(MAX(id), 0) FROM providers",
        )

        /** The digits of a code that the user typed, or null if it can't be one. */
        fun digits(typed: String): String? = typed.filterNot { it.isWhitespace() || it == '-' }.takeIf { it.length == VaultKeys.CODE_LENGTH && it.all { c -> c in '0'..'9' } }
    }
}

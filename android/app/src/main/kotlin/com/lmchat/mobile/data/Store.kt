package com.lmchat.mobile.data

import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.SQLException
import android.database.sqlite.SQLiteDatabase
import com.lmchat.mobile.crypto.DeviceKey
import com.lmchat.mobile.crypto.Passphrase
import com.lmchat.mobile.crypto.SecretBox
import com.lmchat.mobile.crypto.VaultKeys
import java.io.IOException
import java.security.GeneralSecurityException
import java.security.ProviderException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

enum class Vault {
    /** Not known yet, right after the start. */
    UNKNOWN,
    /** There is no passphrase. Everything except API keys is saved as plain text. */
    OFF,
    LOCKED,
    OPEN,
}

/** Something the user should be told, in words they understand. */
open class Problem(message: String) : Exception(message)

/**
 * Everything that is saved. With a passphrase, it is encrypted on the way in and decrypted on the
 * way out. One lock covers the database and the key, because a value must never be saved under a
 * key that is being replaced.
 */
class Store(context: Context, name: String? = "lmchat.db") {
    private val database = Database(context, name)
    private val mutex = Mutex()
    private var box: SecretBox? = null

    private val vaultState = MutableStateFlow(Vault.UNKNOWN)
    val vault: StateFlow<Vault> = vaultState

    private val askState = MutableStateFlow(false)
    /** Whether a new user still has to decide about a passphrase. */
    val asks: StateFlow<Boolean> = askState

    private val changeCount = MutableStateFlow(0)
    /** Goes up whenever something was saved or deleted. */
    val changes: StateFlow<Int> = changeCount

    internal suspend fun <T> read(work: (SQLiteDatabase) -> T): T = withContext(Dispatchers.IO) {
        mutex.withLock {
            try {
                val db = database.writableDatabase
                if (vaultState.value == Vault.UNKNOWN) {
                    askState.value = setting(db, Database.ASK) == "1"
                    vaultState.value = if (savedVault(db) == null) Vault.OFF else Vault.LOCKED
                }
                work(db)
            } catch (e: SQLException) {
                throw Problem("The database could not be read or changed: ${e.message}")
            } catch (e: GeneralSecurityException) {
                throw Problem("Something could not be encrypted or decrypted: ${e.message}")
            } catch (e: ProviderException) {
                throw Problem("The protected storage of this phone did not work: ${e.message}")
            }
        }
    }

    /** Finishes what it started, even if the screen that asked for it is gone. */
    private suspend fun <T> write(work: (SQLiteDatabase) -> T): T = withContext(NonCancellable) {
        read(work).also { changed() }
    }

    private fun changed() = changeCount.update { it + 1 }

    private val mergeCount = MutableStateFlow(0)
    /** Goes up whenever something came from a backup or another device. */
    val merges: StateFlow<Int> = mergeCount

    internal fun merged() {
        mergeCount.update { it + 1 }
        changed()
    }

    suspend fun open() = read { }

    // Encryption

    /** Fails instead of ever saving plain text while encryption is on. */
    internal fun hide(text: String): String = when {
        text.isEmpty() || vaultState.value == Vault.OFF -> text
        else -> key().encrypt(text)
    }

    private fun show(stored: String): String = showOrNull(stored) ?: "[This text could not be decrypted]"

    /** Null if it can't be decrypted. */
    internal fun showOrNull(stored: String): String? = when {
        stored.isEmpty() || vaultState.value == Vault.OFF -> stored
        else -> try {
            key().decrypt(stored)
        } catch (_: GeneralSecurityException) {
            null
        }
    }

    internal fun hide(picture: ByteArray): ByteArray = if (vaultState.value == Vault.OFF) picture else key().encrypt(picture)

    internal fun showOrNull(picture: ByteArray): ByteArray? = try {
        if (vaultState.value == Vault.OFF) picture else key().decrypt(picture)
    } catch (_: GeneralSecurityException) {
        null
    }

    private fun key(): SecretBox = box ?: throw Problem("LM Chat is locked.")

    /** Null if there is no passphrase. */
    private fun currentBox(): SecretBox? = if (vaultState.value == Vault.OFF) null else key()

    /** For work in several steps, which must not go on once the app is locked. */
    internal fun mustBeOpen() {
        if (vaultState.value != Vault.OFF) key()
    }

    /** Without a passphrase, the phone protects API keys. */
    private fun hideKey(key: String, box: SecretBox?): String = when {
        key.isEmpty() -> ""
        box != null -> box.encrypt(key)
        else -> DeviceKey.protect(key)
    }

    private fun showKey(stored: String): String = try {
        when {
            stored.isEmpty() -> ""
            DeviceKey.isProtected(stored) -> DeviceKey.reveal(stored)
            else -> key().decrypt(stored)
        }
    } catch (_: GeneralSecurityException) {
        throw Problem("The saved API key can't be read anymore. Enter it again in Settings.")
    } catch (_: IOException) {
        throw Problem("The saved API key can't be read right now.")
    }

    private class SavedVault(val salt: ByteArray, val verifier: ByteArray)

    private fun savedVault(db: SQLiteDatabase): SavedVault? =
        db.rows("SELECT salt, verifier FROM vault") { SavedVault(it.getBlob(0), it.getBlob(1)) }.firstOrNull()

    private fun checked(db: SQLiteDatabase, passphrase: String): VaultKeys {
        val saved = savedVault(db) ?: throw Problem("Encryption is not on.")
        val keys = VaultKeys.derive(passphrase, saved.salt)
        if (!keys.matches(saved.verifier)) {
            keys.box().close()
            throw Problem("This is not the right passphrase.")
        }
        return keys
    }

    suspend fun unlock(passphrase: String) = write { db ->
        val keys = checked(db, passphrase)
        box?.close()
        box = keys.box()
        vaultState.value = Vault.OPEN
    }

    /** Forgets the key until the passphrase is entered again. */
    suspend fun lock() = write {
        if (vaultState.value == Vault.OPEN) {
            vaultState.value = Vault.LOCKED
            box?.close()
            box = null
        }
    }

    suspend fun encrypt(passphrase: String) = write { db ->
        Passphrase.problem(passphrase)?.let { throw Problem(it) }
        if (vaultState.value != Vault.OFF) throw Problem("Encryption is on already.")
        replaceKey(db, null, passphrase)
        if (askState.value) asked(db)
        wipeOldValues(db)
    }

    /** The new user doesn't want a passphrase for now. */
    suspend fun skipPassphrase() = write(::asked)

    private fun asked(db: SQLiteDatabase) {
        askState.value = false
        saveSetting(db, Database.ASK, "0")
    }

    suspend fun changePassphrase(old: String, new: String) = write { db ->
        Passphrase.problem(new)?.let { throw Problem(it) }
        val keys = checked(db, old)
        replaceKey(db, keys.box(), new)
        keys.box().close()
        wipeOldValues(db)
    }

    suspend fun stopEncrypting(passphrase: String) = write { db ->
        val keys = checked(db, passphrase)
        reencrypt(db, keys.box(), null, null)
        keys.box().close()
        box?.close()
        box = null
        vaultState.value = Vault.OFF
    }

    private fun replaceKey(db: SQLiteDatabase, old: SecretBox?, passphrase: String) {
        val salt = VaultKeys.newSalt()
        val keys = VaultKeys.derive(passphrase, salt)
        reencrypt(db, old, keys.box(), SavedVault(salt, keys.verifier()))
        box?.close()
        box = keys.box()
        vaultState.value = Vault.OPEN
    }

    /** Moves everything from one key to another, or nothing at all. Null stands for plain text. */
    private fun reencrypt(db: SQLiteDatabase, old: SecretBox?, new: SecretBox?, vault: SavedVault?) {
        fun move(stored: String): String {
            val text = if (old == null || stored.isEmpty()) stored else old.decrypt(stored)
            return if (new == null || text.isEmpty()) text else new.encrypt(text)
        }
        db.inTransaction {
            for ((table, columns) in ENCRYPTED) {
                for (id in db.rows("SELECT id FROM $table") { it.getLong(0) }) {
                    val values = ContentValues()
                    db.rows("SELECT ${columns.joinToString()} FROM $table WHERE id = ?", id, large = true) { row ->
                        columns.forEachIndexed { i, column -> values.put(column, move(row.getString(i))) }
                    }
                    db.update(table, values, "id = ?", arrayOf("$id"))
                }
            }
            for (id in db.rows("SELECT id FROM images") { it.getLong(0) }) {
                val stored = db.rows("SELECT data FROM images WHERE id = ?", id, large = true) { it.getBlob(0) }.single()
                val data = old?.decrypt(stored) ?: stored
                db.update("images", ContentValues().apply { put("data", new?.encrypt(data) ?: data) }, "id = ?", arrayOf("$id"))
            }
            for ((table, column) in KEYS) {
                for ((id, stored) in db.rows("SELECT id, $column FROM $table") { it.getLong(0) to it.getString(1) }) {
                    // One that can't be read is left alone. The user is told when it is used.
                    val key = try {
                        if (old == null || DeviceKey.isProtected(stored)) showKey(stored) else if (stored.isEmpty()) "" else old.decrypt(stored)
                    } catch (_: Problem) {
                        continue
                    }
                    db.update(table, ContentValues().apply { put(column, hideKey(key, new)) }, "id = ?", arrayOf("$id"))
                }
            }
            db.delete("vault", null, null)
            if (vault != null) {
                db.insertOrThrow("vault", null, ContentValues().apply {
                    put("id", 1)
                    put("salt", vault.salt)
                    put("verifier", vault.verifier)
                })
            }
        }
    }

    /** They can still be in unused parts of the file. If this fails, for example because the storage is full, encryption is on all the same. */
    private fun wipeOldValues(db: SQLiteDatabase) = try {
        db.execSQL("VACUUM")
    } catch (e: SQLException) {
        throw Problem("Encryption is on, but old data could not be wiped from the database file: ${e.message}")
    }

    // Servers

    suspend fun providers(): List<Provider> = read { db ->
        db.rows("SELECT id, name, address, api_key FROM providers ORDER BY id") {
            Provider(it.getLong(0), show(it.getString(1)), show(it.getString(2)), it.getString(3).isNotEmpty())
        }
    }

    suspend fun connection(provider: Long): Connection = read { db ->
        db.rows("SELECT address, api_key FROM providers WHERE id = ?", provider) { Connection(show(it.getString(0)), showKey(it.getString(1))) }
            .firstOrNull() ?: throw Problem("This server was removed. Pick another model.")
    }

    /** Without an id it is a new one. A key of null leaves the saved one as it is. */
    suspend fun saveProvider(id: Long?, name: String, address: String, key: String?): Long = write { db ->
        val values = ContentValues().apply {
            put("name", hide(name))
            put("address", hide(address))
            if (key != null || id == null) put("api_key", hideKey(key.orEmpty(), currentBox()))
        }
        save(db, "providers", id, values)
    }

    suspend fun deleteProvider(id: Long) = write { it.delete("providers", "id = ?", arrayOf("$id")) }

    // Assistants

    suspend fun assistants(): List<Assistant> = read { db ->
        db.rows("SELECT id, name, prompt FROM assistants ORDER BY id") { Assistant(it.getLong(0), show(it.getString(1)), show(it.getString(2))) }
    }

    suspend fun saveAssistant(id: Long?, name: String, prompt: String): Long = write { db ->
        save(db, "assistants", id, ContentValues().apply { put("name", hide(name)); put("prompt", hide(prompt)) }).also { edited(db, "assistants", it) }
    }

    suspend fun deleteAssistant(id: Long) = write { it.delete("assistants", "id = ?", arrayOf("$id")) }

    // Chats

    /** The one used last comes first. */
    suspend fun chats(): List<Chat> = read { db ->
        db.rows("SELECT $CHAT FROM chats ORDER BY changed_at DESC, id DESC", large = true, read = ::chat)
    }

    /** Null if it is gone. */
    suspend fun chat(id: Long): Chat? = read { db -> db.rows("SELECT $CHAT FROM chats WHERE id = ?", id, large = true, read = ::chat).firstOrNull() }

    private fun chat(row: Cursor) = Chat(
        id = row.getLong(0),
        title = show(row.getString(1)),
        prompt = show(row.getString(2)),
        providerId = row.longOrNull(3),
        model = row.stringOrNull(4),
        temperature = row.getDouble(5),
        contextSize = row.longOrNull(6)?.toInt(),
    )

    suspend fun saveChat(chat: Chat): Long = write { db ->
        // The server and the context size are not the same on every device, so they don't count as a change of the chat.
        fun essence(chat: Chat) = chat.copy(id = 0, providerId = null, contextSize = null)
        val isEdited = chat.id == 0L || db.rows("SELECT $CHAT FROM chats WHERE id = ?", chat.id, large = true, read = ::chat).any { essence(it) != essence(chat) }
        val values = ContentValues().apply {
            put("title", hide(chat.title))
            put("prompt", hide(chat.prompt))
            put("provider_id", chat.providerId)
            put("model", chat.model)
            put("temperature", chat.temperature)
            put("context_size", chat.contextSize)
            if (chat.id == 0L) put("changed_at", System.currentTimeMillis())
        }
        save(db, "chats", chat.id.takeIf { it != 0L }, values).also { if (isEdited) edited(db, "chats", it) }
    }

    /** The newest change counts when devices sync. */
    private fun edited(db: SQLiteDatabase, table: String, id: Long) =
        db.execSQL("UPDATE $table SET edited_at = MAX(?, edited_at + 1) WHERE id = ?", arrayOf<Any>(System.currentTimeMillis(), id))

    suspend fun deleteChat(id: Long) = write { it.delete("chats", "id = ?", arrayOf("$id")) }

    suspend fun messages(chat: Long): List<Message> = read { db ->
        val images = db.rows("SELECT i.message_id, i.id FROM images i JOIN messages m ON m.id = i.message_id WHERE m.chat_id = ? ORDER BY i.id", chat) {
            it.getLong(0) to it.getLong(1)
        }.groupBy({ it.first }, { it.second })
        db.rows("SELECT id, from_user, text, tokens, speed FROM messages WHERE chat_id = ? ORDER BY created_at, id", chat, large = true) {
            Message(it.getLong(0), it.getInt(1) != 0, show(it.getString(2)), images[it.getLong(0)].orEmpty(), it.longOrNull(3), it.doubleOrNull(4))
        }
    }

    suspend fun addMessage(
        chat: Long,
        fromUser: Boolean,
        text: String,
        images: List<ByteArray> = emptyList(),
        tokens: Long? = null,
        speed: Double? = null,
    ): Long = write { db ->
        db.inTransaction {
            // A message from a device whose clock is fast must not end up below this one.
            val last = db.rows("SELECT MAX(created_at) FROM messages WHERE chat_id = ?", chat) { it.longOrNull(0) }.single() ?: 0
            val now = maxOf(System.currentTimeMillis(), last + 1)
            val found = db.update("chats", ContentValues().apply { put("changed_at", now) }, "id = ?", arrayOf("$chat"))
            if (found == 0) throw Problem("This chat was deleted.")
            val message = db.insertOrThrow("messages", null, ContentValues().apply {
                put("chat_id", chat)
                put("from_user", fromUser)
                put("text", hide(text))
                put("tokens", tokens)
                put("speed", speed)
                put("created_at", now)
            })
            for (image in images) {
                db.insertOrThrow("images", null, ContentValues().apply {
                    put("message_id", message)
                    put("data", hide(image))
                })
            }
            message
        }
    }

    suspend fun deleteMessage(id: Long) = write { it.delete("messages", "id = ?", arrayOf("$id")) }

    /** A picture as it was attached, or null if it is gone or can't be read. */
    suspend fun image(id: Long): ByteArray? = read { db ->
        db.rows("SELECT data FROM images WHERE id = ?", id, large = true) { it.getBlob(0) }.firstOrNull()?.let(::showOrNull)
    }

    // Translations

    /** The newest comes first. */
    suspend fun translations(): List<Translation> = read { db ->
        db.rows("SELECT id, from_language, to_language, source, result FROM translations ORDER BY created_at DESC, id DESC", large = true) {
            Translation(it.getLong(0), it.getString(1), it.getString(2), show(it.getString(3)), show(it.getString(4)))
        }
    }

    suspend fun addTranslation(from: String, to: String, source: String, result: String): Long = write { db ->
        db.insertOrThrow("translations", null, ContentValues().apply {
            put("from_language", from)
            put("to_language", to)
            put("source", hide(source))
            put("result", hide(result))
            put("created_at", System.currentTimeMillis())
        })
    }

    /** Null deletes the whole history. */
    suspend fun deleteTranslation(id: Long?) = write { it.delete("translations", if (id == null) null else "id = ?", id?.let { i -> arrayOf("$i") }) }

    // Secrets: the code for backups and the keys of paired computers

    /** By name. Those that can't be read anymore are left out. */
    suspend fun secrets(): Map<String, String> = read { db ->
        mustBeOpen()
        db.rows("SELECT name, value FROM secrets ORDER BY id") { it.getString(0) to it.getString(1) }.mapNotNull { (name, stored) ->
            try {
                name to showKey(stored)
            } catch (_: Problem) {
                null
            }
        }.toMap()
    }

    suspend fun saveSecret(name: String, value: String) = write { db ->
        db.execSQL(
            "INSERT INTO secrets (name, value) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET value = excluded.value",
            arrayOf(name, hideKey(value, currentBox())),
        )
    }

    suspend fun deleteSecret(name: String) = write { it.delete("secrets", "name = ?", arrayOf(name)) }

    // Settings. These are never encrypted.

    suspend fun setting(name: String): String? = read { setting(it, name) }

    private fun setting(db: SQLiteDatabase, name: String): String? = db.rows("SELECT value FROM settings WHERE name = ?", name) { it.getString(0) }.firstOrNull()

    suspend fun saveSetting(name: String, value: String) = write { saveSetting(it, name, value) }

    private fun saveSetting(db: SQLiteDatabase, name: String, value: String) {
        db.replaceOrThrow("settings", null, ContentValues().apply { put("name", name); put("value", value) })
    }

    private fun save(db: SQLiteDatabase, table: String, id: Long?, values: ContentValues): Long {
        if (id == null) return db.insertOrThrow(table, null, values)
        db.update(table, values, "id = ?", arrayOf("$id"))
        return id
    }

    fun close() = database.close()

    private companion object {
        const val CHAT = "id, title, prompt, provider_id, model, temperature, context_size"

        /** Columns with text that is encrypted. Pictures and API keys are handled on their own. */
        val ENCRYPTED = mapOf(
            "providers" to listOf("name", "address"),
            "assistants" to listOf("name", "prompt"),
            "chats" to listOf("title", "prompt"),
            "messages" to listOf("text"),
            "translations" to listOf("source", "result"),
        )

        /** Columns that the phone protects while there is no passphrase */
        val KEYS = mapOf("providers" to "api_key", "secrets" to "value")
    }
}

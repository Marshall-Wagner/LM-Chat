package com.lmchat.mobile.data

import android.content.ContentValues
import android.database.sqlite.SQLiteDatabase
import com.lmchat.mobile.chat.Pictures
import com.lmchat.mobile.net.Address
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

/**
 * What backups and syncing have in common: everything in the store as a list of records, and how such records are
 * added to what is there already.
 *
 * Everything has an id (uid) that is the same on all devices. Merging the same record twice changes nothing. If two
 * devices changed the same thing, the later change counts, and a deletion counts unless something was added to the
 * chat after it. The desktop app follows the same rules, in exchange.rs.
 */
class Exchange(private val store: Store) {
    enum class From {
        /** The user wants things back, also what was deleted since. */
        BACKUP,
        DEVICE,
    }

    private suspend fun <T> read(work: (SQLiteDatabase) -> T): T = store.read { db ->
        store.mustBeOpen()
        work(db)
    }

    // Reading

    /** Passes on everything for a backup, one record after the other. In between, the app can go on using the store. */
    suspend fun export(device: String, put: (JSONObject) -> Unit): Counts {
        put(record("head", "version" to RECORDS_VERSION, "app" to ANDROID, "device" to device, "created_at" to System.currentTimeMillis()))
        var counts = Counts()
        val servers = read { db ->
            db.rows("SELECT name, address FROM providers ORDER BY id") { row ->
                store.showOrNull(row.getString(1))?.let { record("server", "name" to (store.showOrNull(row.getString(0)) ?: "Server"), "address" to it, "kind" to "openai-compatible") }
            }
        }
        servers.forEach { if (it == null) counts += Counts(unreadable = 1) else put(it) }
        val assistants = assistants()
        assistants.forEach { if (it == null) counts += Counts(unreadable = 1) else put(it) }
        for (id in read { db -> db.rows("SELECT id FROM chats ORDER BY id") { it.getLong(0) } }) counts += sendChat(id, emptySet(), put)
        val translations = translations(emptySet())
        translations.forEach { if (it == null) counts += Counts(unreadable = 1) else put(it) }
        return counts + Counts(servers = servers.count { it != null }, assistants = assistants.count { it != null }, translations = translations.count { it != null })
    }

    /** Null stands for those that can't be decrypted. */
    private suspend fun assistants(): List<JSONObject?> = read { db ->
        db.rows("SELECT uid, name, prompt, edited_at FROM assistants ORDER BY id") { row ->
            val name = store.showOrNull(row.getString(1))
            val prompt = store.showOrNull(row.getString(2))
            if (name == null || prompt == null) null
            else record("persona", "uid" to row.getString(0), "kind" to "chat", "name" to name, "prompt" to prompt, "edited_at" to row.getLong(3))
        }
    }

    /** Null stands for those that can't be decrypted. */
    private suspend fun translations(skip: Set<String>): List<JSONObject?> = read { db ->
        db.rows("SELECT id, uid FROM translations ORDER BY created_at, id") { it.getLong(0) to it.getString(1) }.filter { it.second !in skip }.flatMap { (id, uid) ->
            db.rows("SELECT from_language, to_language, source, result, created_at, edited_at FROM translations WHERE id = ?", id, large = true) { row ->
                val source = store.showOrNull(row.getString(2))
                val result = store.showOrNull(row.getString(3))
                if (source == null || result == null) return@rows null
                record(
                    "translation",
                    "uid" to uid,
                    "from" to row.getString(0),
                    "to" to row.getString(1),
                    "source" to source,
                    "result" to result,
                    "created_at" to row.getLong(4),
                    "edited_at" to row.getLong(5),
                )
            }
        }
    }

    /** Passes on a chat with its messages, except for those in `skip`. */
    private suspend fun sendChat(id: Long, skip: Set<String>, put: (JSONObject) -> Unit): Counts {
        var unreadable = 0
        val chat = read { db ->
            db.rows(
                "SELECT c.uid, c.title, c.prompt, (SELECT address FROM providers WHERE id = c.provider_id), c.model, c.temperature, c.edited_at, $ACTIVE_AT, " +
                    "COALESCE((SELECT MIN(created_at) FROM messages WHERE chat_id = c.id), c.changed_at) FROM chats c WHERE c.id = ?",
                id,
                large = true,
            ) { row ->
                fun show(column: Int) = store.showOrNull(row.getString(column)) ?: "".also { unreadable++ }
                record(
                    "chat",
                    "uid" to row.getString(0),
                    "kind" to "chat",
                    "title" to show(1),
                    "prompt" to show(2),
                    "server" to row.stringOrNull(3)?.let(store::showOrNull),
                    "model" to row.stringOrNull(4),
                    "temperature" to row.getDouble(5),
                    "edited_at" to row.getLong(6),
                    "active_at" to row.getLong(7),
                    "created_at" to row.getLong(8),
                )
            }.firstOrNull()
        } ?: return Counts()
        put(chat)

        val ids = read { db -> db.rows("SELECT id, uid FROM messages WHERE chat_id = ? ORDER BY created_at, id", id) { it.getLong(0) to it.getString(1) } }
        var sent = 0
        for (part in ids.filter { it.second !in skip }.chunked(50)) {
            val messages = read { db ->
                db.rows(
                    "SELECT id, uid, from_user, text, tokens, speed, created_at FROM messages WHERE id IN (${part.joinToString { "${it.first}" }}) ORDER BY created_at, id",
                    large = true,
                ) { row ->
                    row.getLong(0) to record(
                        "message",
                        "uid" to row.getString(1),
                        "role" to if (row.getInt(2) != 0) "user" else "assistant",
                        "text" to store.showOrNull(row.getString(3)),
                        "tokens" to row.longOrNull(4),
                        "speed" to row.doubleOrNull(5),
                        "created_at" to row.getLong(6),
                    )
                }
            }
            for ((message, record) in messages) {
                val text = record.textOrNull("text")
                if (text == null) {
                    unreadable++
                    continue
                }
                val pictures = read { db -> db.rows("SELECT id FROM images WHERE message_id = ? ORDER BY id", message) { it.getLong(0) } }.mapNotNull { store.image(it) }
                put(if (pictures.isEmpty()) record else record.put("text", PicturesInText.join(text, pictures)))
                sent++
            }
        }
        return Counts(chats = 1, messages = sent, unreadable = unreadable)
    }

    /** What this phone has, so that the computer only sends what is missing. */
    suspend fun manifest(): JSONObject = read { db ->
        fun times(query: String) = JSONArray(db.rows(query) { JSONArray(listOf(it.getString(0), it.getLong(1))) })
        val messages = db.rows("SELECT chat_id, uid FROM messages") { it.getLong(0) to it.getString(1) }.groupBy({ it.first }, { it.second })
        val chats = db.rows("SELECT id, uid, edited_at FROM chats") {
            JSONObject().put("uid", it.getString(1)).put("edited_at", it.getLong(2)).put("messages", JSONArray(messages[it.getLong(0)].orEmpty()))
        }
        record(
            "manifest",
            "chats" to JSONArray(chats),
            "translations" to JSONArray(db.rows("SELECT uid FROM translations") { it.getString(0) }),
            "personas" to times("SELECT uid, edited_at FROM assistants"),
            "deleted" to times("SELECT uid, at FROM deleted"),
        )
    }

    /** Passes on what the other device doesn't have, given its manifest. */
    suspend fun sendMissing(theirs: JSONObject, put: (JSONObject) -> Unit) = understood {
        val gone = theirs.getJSONArray("deleted").times().keys
        val knownAssistants = theirs.getJSONArray("personas").times()
        for (assistant in assistants().filterNotNull()) {
            if (assistant.getLong("edited_at") > (knownAssistants[assistant.getString("uid")] ?: -1)) put(assistant)
        }

        val list = theirs.getJSONArray("chats")
        val knownChats = (0 until list.length()).map(list::getJSONObject).associateBy { it.getString("uid") }
        for ((id, uid, editedAt) in read { db -> db.rows("SELECT id, uid, edited_at FROM chats ORDER BY id") { Triple(it.getLong(0), it.getString(1), it.getLong(2)) } }) {
            val known = knownChats[uid]
            val has = gone + known?.getJSONArray("messages")?.texts().orEmpty()
            val isNews = known != null && editedAt > known.getLong("edited_at") ||
                read { db -> db.rows("SELECT uid FROM messages WHERE chat_id = ?", id) { it.getString(0) } }.any { it !in has }
            if (isNews) sendChat(id, has, put)
        }
        translations(theirs.getJSONArray("translations").texts().toSet()).filterNotNull().forEach(put)
    }

    // Writing

    /** Deletes what was deleted on the other device, unless it was used again after that. */
    suspend fun applyDeletions(theirs: JSONObject): Counts = understood {
        val deleted = theirs.getJSONArray("deleted").times().filterKeys(::isUid)
        var count = 0
        read { db ->
            db.inTransaction {
                for ((uid, at) in deleted) {
                    if ((deletedAt(db, uid) ?: -1) >= at) continue
                    val found = DELETABLE.firstNotNullOfOrNull { (table, active) ->
                        db.rows("SELECT c.id, $active FROM $table c WHERE c.uid = ?", uid) { Triple(table, it.getLong(0), it.getLong(1)) }.firstOrNull()
                    }
                    if (found != null) {
                        val (table, id, activeAt) = found
                        if (activeAt > at) continue
                        db.delete(table, "id = ?", arrayOf("$id"))
                        count++
                    } else {
                        // A reply is deleted when the user asks for another one.
                        db.delete("messages", "uid = ?", arrayOf(uid))
                    }
                    db.execSQL("INSERT OR REPLACE INTO deleted (uid, at) VALUES (?, ?)", arrayOf<Any>(uid, at))
                }
            }
        }
        store.merged()
        Counts(deleted = count)
    }

    private fun deletedAt(db: SQLiteDatabase, uid: String): Long? = db.rows("SELECT at FROM deleted WHERE uid = ?", uid) { it.getLong(0) }.firstOrNull()

    private class NewMessage(val uid: String, val fromUser: Boolean, val text: String, val pictures: List<ByteArray>, val tokens: Long?, val speed: Double?, val createdAt: Long) {
        val size get() = text.length + pictures.sumOf { it.size }
    }

    /** Adds all records up to the end or to "done". */
    suspend fun merge(from: From, next: () -> JSONObject?): Counts = understood {
        var counts = Counts()
        var chat: JSONObject? = null
        val messages = mutableListOf<NewMessage>()
        var size = 0
        var isFromPhone = false

        suspend fun save() {
            counts += mergeChat(chat ?: return, messages, from)
            messages.clear()
            size = 0
        }
        try {
            while (true) {
                val record = next()
                val type = record?.getString("t") ?: "done"
                if (type == "message") {
                    // Without a chat, something is wrong with the data. It can't be shown anywhere.
                    if (chat == null) continue
                    val message = newMessage(record!!) ?: continue
                    messages += message
                    size += message.size
                    if (size > PART) save()
                    continue
                }
                if (type == TOO_LARGE) {
                    counts += Counts(unreadable = 1)
                    continue
                }
                save()
                chat = null
                when (type) {
                    "done" -> break
                    "failed" -> throw Problem(record!!.getString("message"))
                    "head" -> isFromPhone = record!!.getString("app") == ANDROID
                    "chat" -> chat = record!!.takeIf { isUid(it.getString("uid")) && it.getString("kind") == "chat" }
                    "persona" -> counts += mergeAssistant(record!!, from)
                    "translation" -> counts += mergeTranslation(record!!, from)
                    "server" -> if (from == From.BACKUP && canUseServer(record!!, isFromPhone)) counts += mergeServer(record)
                }
            }
        } finally {
            store.merged()
        }
        counts
    }

    private fun newMessage(record: JSONObject): NewMessage? {
        val role = record.getString("role")
        if (!isUid(record.getString("uid")) || role != "user" && role != "assistant") return null
        val (text, pictures) = PicturesInText.split(record.getString("text"))
        return NewMessage(
            record.getString("uid"),
            role == "user",
            text,
            pictures.map(Pictures::smaller),
            record.numberOrNull("tokens"),
            if (record.isNull("speed")) null else record.getDouble("speed"),
            record.getLong("created_at"),
        )
    }

    private suspend fun mergeChat(chat: JSONObject, messages: List<NewMessage>, from: From): Counts = read { db ->
        val uid = chat.getString("uid")
        val editedAt = chat.getLong("edited_at")
        val createdAt = chat.getLong("created_at")
        val server = chat.textOrNull("server")
        val provider = server?.let {
            val all = db.rows("SELECT id, address FROM providers ORDER BY id") { row -> row.getLong(0) to store.showOrNull(row.getString(1)).orEmpty() }
            // The very same address first. Two computers at home can have servers that look alike.
            val exact = all.find { (_, address) -> Address.place(address, emptyList()) == Address.place(server, emptyList()) }
            (exact ?: all.find { (_, address) -> Address.isSameServer(address, server) })?.first
        }
        val settings = ContentValues().apply {
            put("title", store.hide(chat.getString("title")))
            put("prompt", store.hide(chat.optString("prompt")))
            put("temperature", chat.getDouble("temperature").coerceIn(0.0, 2.0))
            chat.textOrNull("model")?.let { put("model", it) }
            provider?.let { put("provider_id", it) }
            put("edited_at", editedAt)
        }
        db.inTransaction {
            var counts = Counts()
            val known = db.rows("SELECT id, edited_at FROM chats WHERE uid = ?", uid) { it.getLong(0) to it.getLong(1) }.firstOrNull()
            val id = if (known != null) {
                if (editedAt > known.second) db.update("chats", settings, "id = ?", arrayOf("${known.first}"))
                known.first
            } else {
                val deletedAt = deletedAt(db, uid)
                if (from == From.DEVICE && deletedAt != null && deletedAt >= chat.getLong("active_at")) return@inTransaction counts
                settings.put("uid", uid)
                settings.put("changed_at", createdAt)
                // So that it isn't deleted again by a device that heard of the deletion.
                if (from == From.BACKUP && deletedAt != null) settings.put("edited_at", maxOf(System.currentTimeMillis(), editedAt))
                db.delete("deleted", "uid = ?", arrayOf(uid))
                counts += Counts(chats = 1)
                db.insertOrThrow("chats", null, settings)
            }
            for (message in messages) {
                if (deletedAt(db, message.uid) != null || db.rows("SELECT 1 FROM messages WHERE uid = ?", message.uid) { }.isNotEmpty()) continue
                val row = db.insertOrThrow("messages", null, ContentValues().apply {
                    put("uid", message.uid)
                    put("chat_id", id)
                    put("from_user", message.fromUser)
                    put("text", store.hide(message.text))
                    put("tokens", message.tokens)
                    put("speed", message.speed)
                    put("created_at", message.createdAt)
                })
                for (picture in message.pictures) {
                    db.insertOrThrow("images", null, ContentValues().apply {
                        put("message_id", row)
                        put("data", store.hide(picture))
                    })
                }
                counts += Counts(messages = 1)
            }
            // Chats are sorted by their last message.
            db.execSQL("UPDATE chats SET changed_at = MAX(changed_at, COALESCE((SELECT MAX(created_at) FROM messages WHERE chat_id = chats.id), 0)) WHERE id = ?", arrayOf<Any>(id))
            counts
        }
    }

    private suspend fun mergeAssistant(persona: JSONObject, from: From): Counts = read { db ->
        val uid = persona.getString("uid")
        if (!isUid(uid) || persona.getString("kind") != "chat") return@read Counts()
        val editedAt = persona.getLong("edited_at")
        val values = ContentValues().apply {
            put("name", store.hide(persona.getString("name")))
            put("prompt", store.hide(persona.getString("prompt")))
            put("edited_at", editedAt)
        }
        db.inTransaction {
            val known = db.rows("SELECT id, edited_at FROM assistants WHERE uid = ?", uid) { it.getLong(0) to it.getLong(1) }.firstOrNull()
            if (known != null) {
                if (editedAt > known.second) db.update("assistants", values, "id = ?", arrayOf("${known.first}"))
                return@inTransaction Counts()
            }
            val deletedAt = deletedAt(db, uid)
            if (from == From.DEVICE && deletedAt != null && deletedAt >= editedAt) return@inTransaction Counts()
            if (from == From.BACKUP && deletedAt != null) values.put("edited_at", maxOf(System.currentTimeMillis(), editedAt))
            values.put("uid", uid)
            db.insertOrThrow("assistants", null, values)
            db.delete("deleted", "uid = ?", arrayOf(uid))
            Counts(assistants = 1)
        }
    }

    private suspend fun mergeTranslation(translation: JSONObject, from: From): Counts = read { db ->
        val uid = translation.getString("uid")
        val createdAt = translation.getLong("created_at")
        val editedAt = translation.optLong("edited_at")
        if (!isUid(uid) || db.rows("SELECT 1 FROM translations WHERE uid = ?", uid) { }.isNotEmpty()) return@read Counts()
        val deletedAt = deletedAt(db, uid)
        if (from == From.DEVICE && deletedAt != null && deletedAt >= maxOf(createdAt, editedAt)) return@read Counts()
        db.inTransaction {
            db.insertOrThrow("translations", null, ContentValues().apply {
                put("uid", uid)
                put("from_language", translation.getString("from"))
                put("to_language", translation.getString("to"))
                put("source", store.hide(translation.getString("source")))
                put("result", store.hide(translation.getString("result")))
                put("created_at", createdAt)
                put("edited_at", if (from == From.BACKUP && deletedAt != null) maxOf(System.currentTimeMillis(), editedAt) else editedAt)
            })
            db.delete("deleted", "uid = ?", arrayOf(uid))
        }
        Counts(translations = 1)
    }

    /** Only adds servers that are not there yet. */
    private suspend fun mergeServer(server: JSONObject): Counts = read { db ->
        val address = server.getString("address")
        if (db.rows("SELECT address FROM providers") { store.showOrNull(it.getString(0)).orEmpty() }.any { Address.isSameServer(it, address) }) return@read Counts()
        db.insertOrThrow("providers", null, ContentValues().apply {
            put("name", store.hide(server.getString("name")))
            put("address", store.hide(address))
            put("api_key", "")
        })
        Counts(servers = 1)
    }

    private inline fun <T> understood(work: () -> T): T = try {
        work()
    } catch (_: JSONException) {
        throw Problem(UNREADABLE)
    }

    companion object {
        private const val ANDROID = "Android"

        /** Messages of a chat are saved in parts of about this size, to not need too much memory. */
        private const val PART = 8 * 1024 * 1024

        /** The last change of a chat or the last message in it */
        private const val ACTIVE_AT = "MAX(c.changed_at, c.edited_at, COALESCE((SELECT MAX(created_at) FROM messages WHERE chat_id = c.id), 0))"

        /** What can be deleted on another device, and when it was last used here */
        private val DELETABLE = mapOf("chats" to ACTIVE_AT, "translations" to "MAX(c.created_at, c.edited_at)", "assistants" to "c.edited_at")

        /** On a computer, localhost is the computer. That address is of no use here. */
        private fun canUseServer(server: JSONObject, isFromPhone: Boolean) =
            Address.problem(server.getString("address")) == null && (isFromPhone || !Address.isThisPhone(server.getString("address")))

        /** What of a backup this phone can use. `next` comes after its first record, the head. */
        fun count(head: JSONObject, next: () -> JSONObject?): Counts {
            var counts = Counts()
            var isChat = false
            while (true) {
                val record = next() ?: return counts
                when (record.getString("t")) {
                    "chat" -> {
                        isChat = record.getString("kind") == "chat"
                        if (isChat) counts += Counts(chats = 1)
                    }
                    "message" -> if (isChat && record.getString("role") in listOf("user", "assistant")) counts += Counts(messages = 1)
                    "persona" -> if (record.getString("kind") == "chat") counts += Counts(assistants = 1)
                    "translation" -> counts += Counts(translations = 1)
                    "server" -> if (canUseServer(record, head.getString("app") == ANDROID)) counts += Counts(servers = 1)
                    TOO_LARGE -> counts += Counts(unreadable = 1)
                }
            }
        }
    }
}

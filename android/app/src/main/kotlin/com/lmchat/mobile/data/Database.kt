package com.lmchat.mobile.data

import android.content.Context
import android.database.Cursor
import android.database.CursorWindow
import android.database.sqlite.SQLiteCursor
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper

/** The SQLite file. What goes into it is encrypted or not by `Store`. */
class Database(context: Context, name: String?) : SQLiteOpenHelper(
    context,
    name,
    VERSION,
    // With a write-ahead log, old plain text could stay in a second file after encryption is turned on.
    SQLiteDatabase.OpenParams.Builder()
        .setJournalMode("TRUNCATE")
        // Android would delete a damaged file. Parts of it may still be readable, so leave it alone.
        .setErrorHandler { }
        .build(),
) {
    override fun onConfigure(db: SQLiteDatabase) {
        db.setForeignKeyConstraintsEnabled(true)
        // Overwrite what is deleted.
        db.rawQuery("PRAGMA secure_delete = ON", null).use { it.moveToFirst() }
    }

    override fun onCreate(db: SQLiteDatabase) {
        for (table in TABLES) db.execSQL(table)
        addIds(db)
        db.execSQL("INSERT INTO settings (name, value) VALUES ('$ASK', '1')")
    }

    /** Android does this in a transaction. */
    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) {
        if (oldVersion < 2) addIds(db)
    }

    companion object {
        private const val VERSION = 2

        /** Setting: "1" in a new database, until the user has decided whether to use a passphrase */
        const val ASK = "ask_encryption"

        /** The time in SQL, like `System.currentTimeMillis` */
        private const val NOW = "CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)"

        /**
         * Version 2: chats, messages and so on have an id (uid) that is the same on all devices, and for
         * each one that is deleted the database remembers when. That is what backups and syncing go by.
         */
        private fun addIds(db: SQLiteDatabase) {
            for (table in listOf("chats", "translations", "assistants")) db.execSQL("ALTER TABLE $table ADD COLUMN edited_at INTEGER NOT NULL DEFAULT 0")
            for (table in listOf("chats", "messages", "translations", "assistants")) {
                db.execSQL("ALTER TABLE $table ADD COLUMN uid TEXT")
                db.execSQL("UPDATE $table SET uid = lower(hex(randomblob(16)))")
                db.execSQL("CREATE UNIQUE INDEX ${table}_uid ON $table(uid)")
                db.execSQL(
                    """CREATE TRIGGER ${table}_new AFTER INSERT ON $table WHEN new.uid IS NULL BEGIN
                        UPDATE $table SET uid = lower(hex(randomblob(16))) WHERE id = new.id;
                    END""",
                )
            }
            // Messages are sorted by time from now on, since they can come from another device. Their ids decided
            // before, and the clock can have been wrong at times.
            db.execSQL(
                """UPDATE messages SET created_at =
                    (SELECT MAX(m.created_at) FROM messages m WHERE m.chat_id = messages.chat_id AND m.id <= messages.id)""",
            )
            // The code for backups, and the keys of paired computers
            db.execSQL("CREATE TABLE secrets (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE, value TEXT NOT NULL)")
            db.execSQL("CREATE TABLE deleted (uid TEXT PRIMARY KEY, at INTEGER NOT NULL)")
            // Later than anything this phone knows about it, even if a clock is wrong
            val last = mapOf(
                "chats" to "MAX(old.changed_at, old.edited_at, COALESCE((SELECT MAX(created_at) FROM messages WHERE chat_id = old.id), 0))",
                "translations" to "MAX(old.created_at, old.edited_at)",
                "assistants" to "old.edited_at",
            )
            for ((table, time) in last) {
                db.execSQL(
                    """CREATE TRIGGER ${table}_gone BEFORE DELETE ON $table BEGIN
                        INSERT OR REPLACE INTO deleted (uid, at) VALUES (old.uid, MAX($NOW, $time + 1));
                    END""",
                )
            }
            // Messages that go with their chat don't count on their own.
            db.execSQL(
                """CREATE TRIGGER messages_gone BEFORE DELETE ON messages WHEN EXISTS (SELECT 1 FROM chats WHERE id = old.chat_id) BEGIN
                    INSERT OR REPLACE INTO deleted (uid, at) VALUES (old.uid, MAX($NOW, old.created_at + 1));
                END""",
            )
        }

        private val TABLES = listOf(
            """CREATE TABLE providers (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                address TEXT NOT NULL,
                api_key TEXT NOT NULL)""",
            """CREATE TABLE assistants (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                prompt TEXT NOT NULL)""",
            """CREATE TABLE chats (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                prompt TEXT NOT NULL,
                provider_id INTEGER,
                model TEXT,
                temperature REAL NOT NULL,
                context_size INTEGER,
                changed_at INTEGER NOT NULL)""",
            """CREATE TABLE messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                chat_id INTEGER NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
                from_user INTEGER NOT NULL,
                text TEXT NOT NULL,
                tokens INTEGER,
                speed REAL,
                created_at INTEGER NOT NULL)""",
            "CREATE INDEX messages_of_chat ON messages(chat_id)",
            """CREATE TABLE images (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                data BLOB NOT NULL)""",
            "CREATE INDEX images_of_message ON images(message_id)",
            """CREATE TABLE translations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                from_language TEXT NOT NULL,
                to_language TEXT NOT NULL,
                source TEXT NOT NULL,
                result TEXT NOT NULL,
                created_at INTEGER NOT NULL)""",
            "CREATE TABLE settings (name TEXT PRIMARY KEY, value TEXT NOT NULL)",
            // One row while encryption is on, none while it is off
            """CREATE TABLE vault (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                salt BLOB NOT NULL,
                verifier BLOB NOT NULL)""",
        )
    }
}

/** Android usually can't read rows over 2 MB, and a long message takes up twice its size when encrypted. */
private const val LARGEST_ROW = 32L * 1024 * 1024

fun <T> SQLiteDatabase.rows(sql: String, vararg args: Any, large: Boolean = false, read: (Cursor) -> T): List<T> =
    rawQuery(sql, args.map(Any::toString).toTypedArray()).use { cursor ->
        if (large) (cursor as SQLiteCursor).window = CursorWindow("large", LARGEST_ROW)
        buildList { while (cursor.moveToNext()) add(read(cursor)) }
    }

fun <T> SQLiteDatabase.inTransaction(work: () -> T): T {
    beginTransaction()
    try {
        return work().also { setTransactionSuccessful() }
    } finally {
        endTransaction()
    }
}

fun Cursor.longOrNull(column: Int): Long? = if (isNull(column)) null else getLong(column)
fun Cursor.doubleOrNull(column: Int): Double? = if (isNull(column)) null else getDouble(column)
fun Cursor.stringOrNull(column: Int): String? = if (isNull(column)) null else getString(column)

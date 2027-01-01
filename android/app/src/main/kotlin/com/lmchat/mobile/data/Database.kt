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
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) = Unit

    companion object {
        private const val VERSION = 1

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

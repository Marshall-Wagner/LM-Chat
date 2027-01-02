package com.lmchat.mobile.sync

import com.lmchat.mobile.crypto.Hex
import com.lmchat.mobile.data.Counts
import com.lmchat.mobile.data.Exchange
import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.data.RECORDS_VERSION
import com.lmchat.mobile.data.RecordReader
import com.lmchat.mobile.data.RecordWriter
import com.lmchat.mobile.data.Store
import com.lmchat.mobile.data.UNREADABLE
import com.lmchat.mobile.data.record
import com.lmchat.mobile.data.textOrNull
import com.lmchat.mobile.data.texts
import com.lmchat.mobile.sync.SyncChannel.Refused
import com.lmchat.mobile.sync.SyncChannel.Refused.Reason
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

/** A paired computer, and where it was when it was last reached. */
data class Computer(
    val id: String,
    val name: String,
    val key: String,
    val hosts: List<String>,
    val port: Int,
    val last: Long?,
    /** See [Servers] */
    val servers: Map<String, Heard> = emptyMap(),
)

/** What a sync changed on both sides */
class Synced(val here: Counts, val there: Counts)

/** The computer is turned off, in another network, or LM Chat is not open there. */
class Unreachable(message: String) : Problem(message)

/**
 * Syncs chats, translations, assistants and servers with the desktop app over the home network. The other side is in sync.rs,
 * where pairing and the encryption are described.
 */
class Sync(private val store: Store, private val device: String) {
    private val exchange = Exchange(store)
    private val mutex = Mutex()

    private val workingState = MutableStateFlow<String?>(null)
    /** The id of the computer that is being synced with */
    val working: StateFlow<String?> = workingState

    private val problemState = MutableStateFlow<Map<String, String>>(emptyMap())
    /** What went wrong the last time, by the id of the computer */
    val problems: StateFlow<Map<String, String>> = problemState

    suspend fun computers(): List<Computer> = store.secrets().filterKeys { it.startsWith(COMPUTER) }.mapNotNull { (name, saved) ->
        try {
            val json = JSONObject(saved)
            Computer(
                name.removePrefix(COMPUTER),
                json.getString("name"),
                json.getString("key"),
                json.getJSONArray("hosts").texts(),
                json.getInt("port"),
                json.optLong("last").takeIf { it > 0 },
                json.optJSONObject("servers")?.let { servers ->
                    servers.keys().asSequence().associateWith { place -> servers.getJSONObject(place).let { Heard(it.textOrNull("name"), it.textOrNull("key")) } }
                }.orEmpty(),
            )
        } catch (_: JSONException) {
            null
        }
    }

    private suspend fun save(computer: Computer) = store.saveSecret(
        COMPUTER + computer.id,
        JSONObject()
            .put("name", computer.name)
            .put("key", computer.key)
            .put("hosts", JSONArray(computer.hosts))
            .put("port", computer.port)
            .put("last", computer.last ?: 0)
            .put("servers", JSONObject(computer.servers.mapValues { (_, heard) -> JSONObject().put("name", heard.name).put("key", heard.key) }))
            .toString(),
    )

    suspend fun forget(computer: Computer) {
        store.deleteSecret(COMPUTER + computer.id)
        problemState.update { it - computer.id }
    }

    /** Whether to sync without being asked while the app is open */
    suspend fun isAutomatic() = store.setting(AUTO) != "0"
    suspend fun setAutomatic(on: Boolean) = store.saveSetting(AUTO, if (on) "1" else "0")

    /** Gets a key of its own from the computer that shows this code. */
    suspend fun pair(code: PairingCode): Computer = mutex.withLock {
        withContext(Dispatchers.IO) {
            val (channel, host) = try {
                connect(code.hosts.map { it to code.port }, code.id, code.key)
            } catch (e: Refused) {
                throw Problem(if (e.reason == Reason.LOCKED) LOCKED else "This code is not valid anymore. Show a new one on the computer.")
            } ?: throw Unreachable("The computer can't be reached. This phone has to be in the same network, and a firewall on the computer must let LM Chat through.")
            try {
                channel.use {
                    val writer = RecordWriter(channel.output())
                    val reader = RecordReader(channel.input())
                    writer.put(hello(pairs = true))
                    writer.flush()
                    val paired = reader.expect("paired")
                    val name = paired.getString("device")
                    val (ip, port) = host
                    val computer = Computer(paired.getString("id"), name, paired.getString("key"), listOf(ip) + (code.hosts - ip), port, null)
                    if (computer.id.length != 32 || Hex.decode(computer.id).size != 16 || Hex.decode(computer.key).size != 32) throw Problem(UNREADABLE)
                    // First here and then there. A phone without the key could not do anything with it.
                    save(computer)
                    try {
                        writer.put(record("done"))
                        writer.flush()
                        reader.expect("done")
                    } catch (e: Exception) {
                        forget(computer)
                        throw e
                    }
                    computer
                }
            } catch (_: IOException) {
                throw Problem("The connection was interrupted. Try again with a new code.")
            } catch (_: JSONException) {
                throw Problem(UNREADABLE)
            } catch (_: IllegalArgumentException) {
                throw Problem(UNREADABLE)
            }
        }
    }

    /** Brings this phone and the computer to the same state. */
    suspend fun sync(computer: Computer): Synced = mutex.withLock {
        workingState.value = computer.id
        try {
            withContext(Dispatchers.IO) { exchangeAll(computer) }.also { problemState.update { it - computer.id } }
        } catch (e: Problem) {
            problemState.update { it + (computer.id to e.message.orEmpty()) }
            throw e
        } finally {
            workingState.value = null
        }
    }

    private suspend fun exchangeAll(computer: Computer): Synced {
        val (channel, host) = try {
            // It may have another address now, for example because the router was restarted.
            val found = Finder.find(computer.id, computer.hosts)
            connect((listOfNotNull(found) + computer.hosts.map { it to computer.port }).distinct(), computer.id, Hex.decode(computer.key))
        } catch (e: Refused) {
            throw Problem(
                when (e.reason!!) {
                    Reason.LOCKED -> LOCKED
                    Reason.NOT_PAIRED -> "${computer.name} doesn't know this phone anymore. Remove it here and pair it again."
                    Reason.NOT_TRUSTED -> "What answered is not ${computer.name}. If this goes on, remove it here and pair it again."
                },
            )
        } ?: throw Unreachable("${computer.name} can't be reached. LM Chat has to be open there with syncing turned on, and both have to be in the same network.")
        val (ip, port) = host
        val hosts = (listOf(ip) + (computer.hosts - ip)).take(5)
        val servers = Servers(store, hosts, computer.servers)
        val result = try {
            channel.use {
                val writer = RecordWriter(channel.output())
                val reader = RecordReader(channel.input())
                servers.start()
                writer.put(hello(pairs = false))
                writer.put(exchange.manifest())
                writer.flush()
                val theirs = reader.expect("manifest")
                var here = exchange.applyDeletions(theirs)
                // Servers come first, so that the chats can use them.
                var first = reader.next()
                while (first?.getString("t") == "server") {
                    here += servers.take(first)
                    first = reader.next()
                }
                here += exchange.merge(Exchange.From.DEVICE) {
                    (first ?: reader.next()).also { record ->
                        first = null
                        if (record?.getString("t") == "chat") record.textOrNull("server")?.let { record.put("server", servers.fromHere(it)) }
                    }
                }
                servers.records(withKeys = theirs.optBoolean("keys")).forEach(writer::put)
                exchange.sendMissing(theirs, writer::put)
                writer.put(record("done"))
                writer.flush()
                Synced(here, Counts.from(reader.expect("report").getJSONObject("counts")))
            }
        } catch (_: IOException) {
            throw Problem("The connection to ${computer.name} was interrupted. The next sync goes on from there.")
        } catch (_: JSONException) {
            throw Problem(UNREADABLE)
        }
        // Not if the user has removed it in the meantime
        if (COMPUTER + computer.id in store.secrets()) {
            save(computer.copy(hosts = hosts, port = port, last = System.currentTimeMillis(), servers = servers.known))
        }
        return result
    }

    private fun hello(pairs: Boolean) = record("hello", "version" to RECORDS_VERSION, "device" to device, "pairs" to pairs)

    private fun RecordReader.expect(type: String): JSONObject {
        val record = next() ?: throw Problem(UNREADABLE)
        if (record.getString("t") == "failed") throw Problem(record.getString("message"))
        if (record.getString("t") != type) throw Problem(UNREADABLE)
        return record
    }

    private companion object {
        /** Secrets of paired computers are called this and their id. */
        const val COMPUTER = "computer:"
        const val AUTO = "sync_auto"
        const val LOCKED = "LM Chat on the computer is locked. Unlock it there and try again."

        /** Tries one address after the other. Null if nothing answers. */
        fun connect(places: List<Pair<String, Int>>, id: String, key: ByteArray): Pair<SyncChannel, Pair<String, Int>>? {
            var refused: Refused? = null
            for (place in places) {
                try {
                    return SyncChannel.open(place.first, place.second, id, key) to place
                } catch (e: Refused) {
                    // Another computer can have this address now.
                    refused = e
                } catch (_: IOException) {
                    continue
                }
            }
            throw refused ?: return null
        }
    }
}

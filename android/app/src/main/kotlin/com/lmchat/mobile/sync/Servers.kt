package com.lmchat.mobile.sync

import com.lmchat.mobile.crypto.Hex
import com.lmchat.mobile.data.Counts
import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.data.Provider
import com.lmchat.mobile.data.Store
import com.lmchat.mobile.data.record
import com.lmchat.mobile.data.textOrNull
import com.lmchat.mobile.net.Address
import java.security.MessageDigest
import org.json.JSONObject

/**
 * What a computer said about a server the last time, to notice what was changed there. Null stands for nothing so far.
 * `key` is not the key itself, only what is needed to compare it.
 */
data class Heard(val name: String? = null, val key: String? = null)

/**
 * The servers during one sync with a computer.
 *
 * They have no ids. Two are the same if their addresses lead to the same place. One that is missing on the other device
 * is added there. After that, its name and API key follow when they change, but deleting it only counts on one device.
 * The computer decides whether API keys are synced. The desktop app follows the same rules, in servers.rs.
 *
 * @param hosts where the computer is now, and after that where it was before
 * @param known every server that was here or came from the computer, by the place where it is. One that is in this list
 * but not here anymore was deleted here.
 */
class Servers(private val store: Store, private val hosts: List<String>, known: Map<String, Heard>) {
    private val heard = known.toMutableMap()
    val known: Map<String, Heard> get() = heard

    private fun placeOf(address: String) = Address.place(address, hosts)

    /** In a sync, localhost always is the computer. Here, it needs its address in the network. */
    fun fromHere(address: String): String = if (Address.isThisPhone(address)) Address.withHost(address, hosts.first()) else address

    /** The other way round. The computer may not know the address that leads to it from here. */
    private fun forThere(address: String): String = if (Address.host(address) in hosts) Address.withHost(address, "localhost") else address

    /** Without those on the phone itself, which are of no use on the computer. */
    private suspend fun mine(): List<Provider> = store.providers().filter { Address.problem(it.address) == null && !Address.isThisPhone(it.address) }

    /** Takes note of what is here before anything new comes. */
    suspend fun start() {
        for (place in mine().map { placeOf(it.address) }) if (place !in heard) heard[place] = Heard()
    }

    /** Adds or changes a server of the computer. */
    suspend fun take(server: JSONObject): Counts {
        val address = server.getString("address").trim()
        if (Address.problem(address) != null) return Counts()
        val name = server.getString("name")
        val key = server.textOrNull("key")?.takeIf { it.isNotEmpty() }
        val print = key?.let(::fingerprint)
        val place = placeOf(fromHere(address))
        val last = heard[place]
        heard[place] = Heard(name, print ?: last?.key)

        val known = mine().find { placeOf(it.address) == place }
        if (known == null) {
            if (last != null) return Counts() // It was deleted here.
            store.saveProvider(null, name, fromHere(address), key)
            return Counts(servers = 1)
        }
        val newName = name.takeIf { last?.name != null && last.name != name && known.name != name }
        val newKey = key?.takeIf { if (last?.key == null) !known.hasKey else last.key != print && savedKey(known) != key }
        // The computer can have got another address, for example because the router was restarted.
        val newAddress = Address.withHost(known.address, hosts.first()).takeIf { Address.isThisPhone(address) && it != known.address }
        if (newName == null && newKey == null && newAddress == null) return Counts()
        store.saveProvider(known.id, newName ?: known.name, newAddress ?: known.address, newKey)
        return if (newName == null && newKey == null) Counts() else Counts(servers = 1)
    }

    /** All servers, for the computer. It finds out on its own what is new. */
    suspend fun records(withKeys: Boolean): List<JSONObject> = mine()
        .distinctBy { placeOf(it.address) }
        .filter { withKeys || !Address.hasPassword(it.address) }
        .map { server ->
            val key = if (withKeys && server.hasKey) savedKey(server) else null
            record("server", "name" to server.name, "address" to forThere(server.address), "kind" to "openai-compatible").apply { if (key != null) put("key", key) }
        }

    /** Null if it can't be read. The user is told when it is used. */
    private suspend fun savedKey(server: Provider): String? = try {
        store.connection(server.id).key
    } catch (_: Problem) {
        null
    }

    private fun fingerprint(key: String) = Hex.encode(MessageDigest.getInstance("SHA-256").digest(key.toByteArray()).copyOf(16))
}

package com.lmchat.mobile.chat

import com.lmchat.mobile.data.Problem
import com.lmchat.mobile.data.Store
import com.lmchat.mobile.net.ModelInfo
import com.lmchat.mobile.net.Server
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update

data class ModelList(val models: List<ModelInfo> = emptyList(), val loading: Boolean = false, val problem: String? = null)

/** The models that servers offer, as of the last time they were asked. */
class Models(private val store: Store, private val server: Server) {
    private val state = MutableStateFlow<Map<Long, ModelList>>(emptyMap())
    /** By the id of the server */
    val all: StateFlow<Map<Long, ModelList>> = state

    /** LM Studio only knows a model's context size once it is loaded, so this is called again after replies. */
    suspend fun load(provider: Long) {
        change(provider) { it.copy(loading = true) }
        val result = try {
            ModelList(server.models(store.connection(provider)))
        } catch (e: Problem) {
            ModelList(problem = e.message)
        }
        // If it can't be reached right now, what is known about its models is still right.
        change(provider) { if (result.problem == null) result else it.copy(loading = false, problem = result.problem) }
    }

    fun find(provider: Long?, model: String?): ModelInfo? = state.value[provider]?.models?.find { it.id == model }

    fun forget(provider: Long) = state.update { it - provider }

    private fun change(provider: Long, to: (ModelList) -> ModelList) = state.update { it + (provider to to(it[provider] ?: ModelList())) }
}

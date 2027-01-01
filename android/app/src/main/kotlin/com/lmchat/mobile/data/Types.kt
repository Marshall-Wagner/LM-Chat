package com.lmchat.mobile.data

/** A server with language models. The API key is only read when it is needed. */
data class Provider(val id: Long, val name: String, val address: String, val hasKey: Boolean)

/** What is needed to send something to a server. */
class Connection(val address: String, val key: String)

/** Instructions with a name, made by the user. */
data class Assistant(val id: Long, val name: String, val prompt: String)

data class Chat(
    /** 0 until the first message is sent. */
    val id: Long = 0,
    val title: String = "",
    val prompt: String = "",
    val providerId: Long? = null,
    val model: String? = null,
    val temperature: Double = DEFAULT_TEMPERATURE,
    /** Set by the user if the size that LM Chat found is wrong. */
    val contextSize: Int? = null,
)

const val DEFAULT_TEMPERATURE = 0.7

data class Message(
    val id: Long,
    val fromUser: Boolean,
    val text: String,
    /** Ids for `Store.image` */
    val images: List<Long> = emptyList(),
    val tokens: Long? = null,
    val speed: Double? = null,
)

data class Translation(
    val id: Long,
    /** Empty if the model had to find out. */
    val from: String,
    val to: String,
    val source: String,
    val result: String,
)

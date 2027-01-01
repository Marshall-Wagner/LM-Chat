package com.lmchat.mobile.net

/** A service with a known address, to pick from when adding a server. */
class Service(
    val name: String,
    val address: String,
    /** Where to get an API key. Empty if none is needed. */
    val keys: String = "",
    val note: String = "",
)

private const val AT_HOME = "Enter the address of your computer in your network, for example "

val SERVICES = listOf(
    Service("LM Studio", "http://", note = "${AT_HOME}http://192.168.1.20:1234. In LM Studio, turn on \"Serve on Local Network\" in the settings of its server."),
    Service("Ollama", "http://", note = "${AT_HOME}http://192.168.1.20:11434. Ollama has to be set up to accept connections from the network."),
    Service("OpenAI (ChatGPT)", "https://api.openai.com/v1", "platform.openai.com/api-keys", "This is billed separately. A ChatGPT subscription does not include it."),
    Service("Z.ai (GLM)", "https://api.z.ai/api/paas/v4", "z.ai/manage-apikey/apikey-list"),
    Service("DeepSeek", "https://api.deepseek.com/v1", "platform.deepseek.com/api_keys"),
    Service("Google Gemini", "https://generativelanguage.googleapis.com/v1beta/openai", "aistudio.google.com/apikey"),
    Service("Anthropic (Claude)", "https://api.anthropic.com/v1", "platform.claude.com/keys/api-keys", "This is billed separately. A Claude subscription does not include it."),
    Service("Moonshot (Kimi)", "https://api.moonshot.ai/v1", "platform.kimi.ai/console/api-keys"),
    Service("Mistral", "https://api.mistral.ai/v1", "console.mistral.ai/api-keys"),
    Service("xAI (Grok)", "https://api.x.ai/v1", "console.x.ai"),
    Service("Groq", "https://api.groq.com/openai/v1", "console.groq.com/keys"),
    Service("OpenRouter", "https://openrouter.ai/api/v1", "openrouter.ai/keys", "One key for models from many companies."),
    Service("Another server", "https://", note = "It has to work like the OpenAI API, which most do."),
)

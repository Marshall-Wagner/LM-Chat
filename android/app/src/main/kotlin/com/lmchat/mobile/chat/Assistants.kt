package com.lmchat.mobile.chat

/** Assistants that are always there, as in the desktop app. Its translator has a screen of its own here. */
val BUILT_IN_ASSISTANTS = listOf(
    "General" to "",
    "Coder" to "You are an expert software engineer. Answer concisely with working code in fenced blocks. " +
        "Prefer modern syntax, mention edge cases briefly, and avoid long prose unless asked.",
    "Summarizer" to "You summarize text. Keep all key facts, use short bullet points, and match the language of the source text. " +
        "Aim for roughly 20% of the original length unless told otherwise.",
    "Email Writer" to "You draft clear, polite emails. Include a subject line when helpful. Match the tone requested (formal/friendly). Keep them concise.",
)

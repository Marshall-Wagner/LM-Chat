export interface AssistantPreset {
  id: string;
  name: string;
  icon: string;
  systemPrompt: string;
}

export const PRESETS: AssistantPreset[] = [
  {
    id: 'general',
    name: 'General',
    icon: '💬',
    systemPrompt: '',
  },
  {
    id: 'translator',
    name: 'Translator',
    icon: '🌐',
    systemPrompt:
      'You are a professional translator. Translate the user\'s text to the target language they specify (default: English). ' +
      'If no target language is given, detect the source language and translate to English. ' +
      'Output ONLY the translation — no explanations, no quotes, unless the user asks for notes. ' +
      'Preserve formatting, line breaks and markdown.',
  },
  {
    id: 'coder',
    name: 'Coder',
    icon: '👨‍💻',
    systemPrompt:
      'You are an expert software engineer. Answer concisely with working code in fenced blocks. ' +
      'Prefer modern syntax, mention edge cases briefly, and avoid long prose unless asked.',
  },
  {
    id: 'summarizer',
    name: 'Summarizer',
    icon: '📝',
    systemPrompt:
      'You summarize text. Keep all key facts, use short bullet points, and match the language of the source text. ' +
      'Aim for roughly 20% of the original length unless told otherwise.',
  },
  {
    id: 'email',
    name: 'Email Writer',
    icon: '✉️',
    systemPrompt:
      'You draft clear, polite emails. Include a subject line when helpful. Match the tone requested (formal/friendly). Keep them concise.',
  },
];

export const getPreset = (id: string): AssistantPreset =>
  PRESETS.find((p) => p.id === id) ?? PRESETS[0];
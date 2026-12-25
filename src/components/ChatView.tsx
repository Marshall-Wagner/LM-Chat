import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ConversationRow,
  ModelInfo,
  PlainMessage,
  ProviderRow,
  chatSend,
  detectContextSize,
  fetchModels,
  getSetting,
  listMessages,
  onChatChunk,
  onFallback,
  patchConversation,
  providerApiKey,
  setContextOverride,
  setSetting,
  trimMessages,
} from '../lib/api';
import { PRESETS } from '../lib/presets';
import {
  DEFAULT_CONTEXT,
  DEFAULT_PRESET,
  DEFAULT_SYSTEM_PROMPT,
  DEFAULT_TEMPERATURE,
  isDefaultTemperature,
} from '../lib/defaults';

interface Props {
  conversation: ConversationRow;
  providers: ProviderRow[];
  onToast: (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;
}

const RESERVE_FOR_REPLY = 1024;

export default function ChatView({ conversation, providers, onToast }: Props) {
  const [messages, setMessages] = useState<PlainMessage[]>([]);
  const [streaming, setStreaming] = useState('');
  const [input, setInput] = useState('');
  const [sending, setSending] = useState(false);

  const [models, setModels] = useState<ModelInfo[]>([]);
  const [model, setModel] = useState<string>(conversation.model ?? '');
  const [providerId, setProviderId] = useState<number>(
    conversation.provider_id ?? providers[0]?.id ?? -1
  );
  const [temperature, setTemperature] = useState(conversation.temperature ?? DEFAULT_TEMPERATURE);
  const [systemPrompt, setSystemPrompt] = useState(DEFAULT_SYSTEM_PROMPT);
  const [presetId, setPresetId] = useState(DEFAULT_PRESET);

  // attachments: base64 data URLs (v1: appended to the message text as markdown)
  const [attachments, setAttachments] = useState<string[]>([]);

  const [ctxSize, setCtxSize] = useState(DEFAULT_CONTEXT);
  const scrollRef = useRef<HTMLDivElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);

  // lock: freeze provider/model/temperature/presets against accidental edits.
  // Persisted as a chat setting (key `lock:<id>`); model & temperature changes
  // also persist per chat (chat_settings table).
  const [locked, setLocked] = useState(false);
  useEffect(() => {
    getSetting(`lock:${conversation.id}`)
      .then((v) => setLocked(v === '1'))
      .catch(() => setLocked(false));
  }, [conversation.id]);

  const toggleLock = () => {
    const next = !locked;
    setLocked(next);
    setSetting(`lock:${conversation.id}`, next ? '1' : '0').catch(() => undefined);
    onToast('info', next ? '🔒 Chat controls locked.' : '🔓 Chat controls unlocked.');
  };

  const resetDefaults = () => {
    setTemperature(DEFAULT_TEMPERATURE);
    setSystemPrompt(DEFAULT_SYSTEM_PROMPT);
    setPresetId(DEFAULT_PRESET);
    setCtxSize(DEFAULT_CONTEXT);
    setCtxOverridden(false);
    setContextOverride(model, 0).catch(() => undefined);
    onToast('ok', 'Reset to defaults.');
  };

  const changeTemperature = (t: number) => {
    if (locked) return;
    setTemperature(t);
    patchConversation(conversation.id, { temperature: t }).catch(() => undefined);
  };

  const changeProvider = (id: number) => {
    if (locked) return;
    setProviderId(id);
    patchConversation(conversation.id, { providerId: id }).catch(() => undefined);
  };

  const changeModel = (m: string) => {
    if (locked) return;
    setModel(m);
    patchConversation(conversation.id, { model: m }).catch(() => undefined);
  };

  // ---- load history + models ----
  useEffect(() => {
    listMessages(conversation.id)
      .then(setMessages)
      .catch((e) => onToast('err', String(e)));
    setSystemPrompt('');
    setPresetId('general');
    setAttachments([]);
    setStreaming('');
  }, [conversation.id]);

  useEffect(() => {
    if (providerId < 0) return;
    const p = providers.find((x) => x.id === providerId);
    if (!p) return;
    let cancelled = false;
    (async () => {
      // Try up to twice — LM Studio can take a moment to respond, and the
      // previous silent catch left the chat stuck on "no models loaded".
      let lastErr: unknown = null;
      // Use the provider's saved (possibly encrypted) API key — needed when
      // the LM Studio server requires an auth token (LAN setups).
      let key = '';
      try {
        key = await providerApiKey(p.id);
      } catch {
        key = '';
      }
      for (let attempt = 0; attempt < 2; attempt++) {
        try {
          const ms = await fetchModels(p.base_url, key);
          if (!cancelled) {
            setModels(ms);
            if (ms.length > 0 && !ms.some((m) => m.id === model)) {
              setModel(conversation.model ?? ms[0].id);
            }
          }
          lastErr = null;
          break;
        } catch (e) {
          lastErr = e;
          setModels([]);
          await new Promise((r) => setTimeout(r, 800));
        }
      }
      if (lastErr && !cancelled) {
        onToast(
          'err',
          `Could not load models from ${p.name}: ${String(lastErr instanceof Error ? lastErr.message : lastErr)}`
        );
      }
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [providerId, conversation.id]);

  // ---- context size detection (manual override wins) ----
  const [ctxOverridden, setCtxOverridden] = useState(false);
  useEffect(() => {
    if (!model) return;
    const meta = models.find((m) => m.id === model)?.context_length ?? null;
    getSetting(`ctx_override:${model}`)
      .then((v) => {
        const n = v ? parseInt(v, 10) : 0;
        if (n > 0) {
          setCtxOverridden(true);
          setCtxSize(n);
          return null;
        }
        return detectContextSize(model, meta).then(setCtxSize);
      })
      .catch(() => setCtxSize(8192));
  }, [model, models]);

  const editCtxSize = async () => {
    const cur = window.prompt(
      'Context window size in tokens (0 = auto-detect):',
      String(ctxSize)
    );
    if (cur === null) return;
    const n = parseInt(cur.replace(/[^\d]/g, ''), 10);
    if (Number.isNaN(n) || n < 0) {
      onToast('err', 'Enter a number of tokens (e.g. 32768).');
      return;
    }
    try {
      await setContextOverride(model, n);
      setCtxSize(n > 0 ? n : 8192);
      setCtxOverridden(n > 0);
      onToast('ok', n > 0 ? `Context override set to ${n.toLocaleString()} tokens for ${model}.` : 'Context override cleared — auto-detect active.');
    } catch (e) {
      onToast('err', String(e));
    }
  };

  // ---- auto scroll ----
  useEffect(() => {
    const el = scrollRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [messages, streaming]);

  // ---- event listeners for streaming + fallback ----
  useEffect(() => {
    let un1: () => void, un2: () => void;
    Promise.all([
      onChatChunk((e) => {
        if (e.conversation_id === conversation.id) {
          setStreaming((s) => s + e.delta);
        }
      }),
      onFallback((e) => {
        if (e.conversation_id === conversation.id) {
          onToast('warn', `⚠️ Fell back after error from ${e.from}: ${truncate(e.error, 120)}`);
        }
      }),
    ]).then(([a, b]) => {
      un1 = a;
      un2 = b;
    });
    return () => {
      un1?.();
      un2?.();
    };
  }, [conversation.id]);

  // ---- context meter ----
  const historyTexts = useMemo(() => messages.map((m) => m.content), [messages]);
  const usedTokens = useMemo(
    () => Math.ceil(historyTexts.join('').length / 4) + (systemPrompt ? Math.ceil(systemPrompt.length / 4) : 0),
    [historyTexts, systemPrompt]
  );
  const pct = ctxSize > 0 ? Math.min(100, Math.round((usedTokens / ctxSize) * 100)) : 0;
  const meterClass = pct >= 95 ? 'over' : pct >= 80 ? 'warn' : '';

  // ---- send ----
  const send = useCallback(async () => {
    const text = input.trim();
    if ((!text && attachments.length === 0) || sending) return;
    if (providerId < 0) {
      onToast('warn', 'Add a provider in Settings first.');
      return;
    }
    if (!model) {
      onToast('warn', 'Pick a model first.');
      return;
    }

    let content = text;
    if (attachments.length > 0) {
      const imgs = attachments.map((a, i) => `![image ${i + 1}](${a})`).join('\n');
      content = content ? `${content}\n\n${imgs}` : imgs;
    }

    setInput('');
    setAttachments([]);
    setSending(true);
    setStreaming('');

    // optimistic user bubble
    const tempUser: PlainMessage = {
      id: -Date.now(),
      conversation_id: conversation.id,
      role: 'user',
      content,
      created_at: Date.now() / 1000,
    };
    setMessages((m) => [...m, tempUser]);

    // trim history to context budget (keep system prompt + recent turns)
    const budget = Math.max(512, ctxSize - RESERVE_FOR_REPLY);
    let history: [string, string][] = messages.map((m) => [m.role, m.content]);
    try {
      const keep = await trimMessages(history.map((h) => h[1]), budget, RESERVE_FOR_REPLY);
      if (keep.length < history.length) {
        onToast('info', `Context trimmed: kept ${keep.length}/${history.length} older messages.`);
        history = keep.map((i) => history[i]);
      }
    } catch {
      /* trimming is best-effort */
    }

    history.push(['user', content]);

    try {
      await chatSend({
        providerId,
        model,
        conversationId: conversation.id,
        systemPrompt,
        temperature,
        messages: history.slice(0, -1), // backend re-adds the user message itself
      });
      const fresh = await listMessages(conversation.id);
      setMessages(fresh);
    } catch (e) {
      onToast('err', truncate(String(e), 300));
      const fresh = await listMessages(conversation.id).catch(() => messages);
      setMessages(fresh);
    } finally {
      setSending(false);
      setStreaming('');
    }
  }, [input, attachments, sending, providerId, model, conversation.id, systemPrompt, temperature, messages, ctxSize]);

  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      send();
    }
  };

  const pickFiles = async (files: FileList | null) => {
    if (!files) return;
    for (const f of Array.from(files).slice(0, 4)) {
      const b64 = await readAsDataUrl(f);
      setAttachments((a) => [...a, b64]);
    }
  };

  const applyPreset = (id: string) => {
    setPresetId(id);
    const p = PRESETS.find((x) => x.id === id);
    if (p) setSystemPrompt(p.systemPrompt);
  };

  return (
    <>
      <div className="chat-header">
        <select
          value={providerId}
          onChange={(e) => changeProvider(Number(e.target.value))}
          disabled={locked}
          title={locked ? 'Chat controls are locked — click 🔒 to unlock' : 'Provider'}
        >
          {providers.length === 0 && <option value={-1}>No providers — open Settings</option>}
          {providers.map((p) => (
            <option key={p.id} value={p.id}>{p.name}</option>
          ))}
        </select>

        <select
          value={model}
          onChange={(e) => changeModel(e.target.value)}
          disabled={locked || models.length === 0}
          title={locked ? 'Chat controls are locked — click 🔒 to unlock' : 'Model'}
        >
          {models.length === 0 && <option value="">— no models loaded —</option>}
          {models.map((m) => (
            <option key={m.id} value={m.id}>{m.id}</option>
          ))}
        </select>

        <div className="preset-chips">
          {PRESETS.map((p) => (
            <span
              key={p.id}
              className={`chip ${presetId === p.id ? 'active' : ''} ${locked ? 'disabled' : ''}`}
              onClick={() => !locked && applyPreset(p.id)}
              title={locked ? 'Chat controls are locked — click 🔒 to unlock' : (p.systemPrompt || 'Default assistant')}
              style={locked ? { opacity: 0.5, cursor: 'not-allowed' } : undefined}
            >
              {p.icon} {p.name}
            </span>
          ))}
        </div>

        <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 12, color: 'var(--muted)' }}>
          temp
          <input
            type="range" min={0} max={2} step={0.1} value={temperature}
            onChange={(e) => changeTemperature(Number(e.target.value))}
            disabled={locked}
            style={{ width: 80 }}
          />
          {temperature.toFixed(1)}
          {isDefaultTemperature(temperature) ? '' : ' *'}
        </label>

        <div style={{ display: 'flex', gap: 4, alignItems: 'center' }} title={locked ? 'Unlock chat controls (provider, model, presets, temperature)' : 'Lock chat controls (provider, model, presets, temperature)'}>
          <button
            className="small"
            onClick={toggleLock}
            style={locked ? { borderColor: 'var(--accent)', color: 'var(--accent)' } : undefined}
          >
            {locked ? '🔒' : '🔓'}
          </button>
          <button
            className="small"
            onClick={resetDefaults}
            title="Reset temperature, system prompt and context size to defaults"
          >
            ↺
          </button>
        </div>

        <div
          className="context-meter"
          onClick={() => model && editCtxSize()}
          title={`Estimated ${usedTokens} / ${ctxSize} tokens${ctxOverridden ? ' (manual override)' : ''} — click to set the context window manually`}
          style={{ cursor: 'pointer' }}
        >
          <span>{pct}%</span>
          <div className="meter-bar"><div className={`meter-fill ${meterClass}`} style={{ width: `${pct}%` }} /></div>
          <span className="mono">{fmt(ctxSize)}{ctxOverridden ? '⬤' : ''}</span>
        </div>
      </div>

      {/* system prompt editor (collapsible) */}
      <details style={{ borderBottom: '1px solid var(--border)', background: 'var(--panel)' }}>
        <summary style={{ padding: '6px 16px', cursor: 'pointer', fontSize: 12, color: 'var(--muted)' }}>
          System prompt {systemPrompt ? '(set)' : '(none)'} — preset: {PRESETS.find((p) => p.id === presetId)?.name}
        </summary>
        <div style={{ padding: '0 16px 10px' }}>
          <textarea
            value={systemPrompt}
            onChange={(e) => setSystemPrompt(e.target.value)}
            placeholder="Custom instructions for this chat…"
            rows={3}
            style={{ width: '100%' }}
          />
        </div>
      </details>

      <div className="messages" ref={scrollRef}>
        {messages.length === 0 && !streaming && (
          <div className="empty-state">
            <div style={{ fontSize: 32 }}>🤖</div>
            <div>Start the conversation — messages are encrypted at rest.</div>
          </div>
        )}
        {messages.map((m) => (
          <div key={m.id} className={`msg ${m.role}`}>
            <div className="role-label">{m.role === 'user' ? 'You' : 'Assistant'}</div>
            {renderContent(m.content)}
          </div>
        ))}
        {streaming && (
          <div className="assistant msg stream-cursor">
            <div className="role-label">Assistant</div>
            {renderContent(streaming)}
          </div>
        )}
      </div>

      {attachments.length > 0 && (
        <div className="thumb-list">
          {attachments.map((a, i) => (
            <div className="thumb" key={i}>
              <img src={a} alt={`attachment ${i + 1}`} />
              <button className="x" onClick={() => setAttachments((arr) => arr.filter((_, j) => j !== i))}>✕</button>
            </div>
          ))}
        </div>
      )}

      <div className="composer">
        <input ref={fileRef} type="file" accept="image/*" multiple hidden onChange={(e) => pickFiles(e.target.files)} />
        <button title="Attach image" onClick={() => fileRef.current?.click()}>📎</button>
        <textarea
          value={input}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={onKey}
          placeholder="Message… (Enter to send, Shift+Enter for newline)"
          rows={1}
        />
        <button className="primary" onClick={send} disabled={sending || (!input.trim() && attachments.length === 0)}>
          {sending ? '…' : 'Send'}
        </button>
      </div>
    </>
  );
}

// ---- helpers ----

function truncate(s: string, n: number) {
  return s.length > n ? s.slice(0, n) + '…' : s;
}

function fmt(n: number) {
  return n >= 1000 ? `${Math.round(n / 1000)}k` : String(n);
}

function readAsDataUrl(f: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result));
    r.onerror = reject;
    r.readAsDataURL(f);
  });
}

/** Renders message content, turning markdown image data-URLs into <img> tags. */
function renderContent(content: string) {
  const parts = content.split(/(!\[image \d+\]\(data:image\/[^)]+\))/g);
  return parts.map((part, i) => {
    const m = part.match(/^!\[image \d+\]\((data:image\/[^)]+)\)$/);
    if (m) {
      return <img key={i} src={m[1]} alt="attached" style={{ maxWidth: 280, borderRadius: 8, margin: '4px 0', display: 'block' }} />;
    }
    return <span key={i}>{part}</span>;
  });
}
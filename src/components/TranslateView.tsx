import { useEffect, useRef, useState } from 'react';
import {
  ProviderRow,
  TRANSLATION,
  TranslationRow,
  deleteTranslation,
  getSetting,
  listTranslations,
  onChatChunk,
  onFallback,
  onThinking,
  onTranslationPart,
  setSetting,
  setTranslatorPrompt,
  stopReply,
  translate,
  translatorPrompt,
} from '../lib/api';
import { draftOf, keepDraft } from '../lib/drafts';
import { DOCUMENT_NAMES, DOCUMENT_TYPES, isDocument, plainText, readDocument } from '../lib/files';
import { contextOf, useModels } from '../lib/models';
import { about } from '../lib/money';
import { LANGUAGES, TRANSLATOR_PROMPT } from '../lib/translator';
import Status from './Status';

interface Props {
  /** The view stays loaded while the user looks at something else, to keep its text. */
  hidden: boolean;
  /** Put the cursor into the box for the text. */
  typeNow: boolean;
  onTyping: () => void;
  /** Goes up when translations were imported */
  imports: number;
  providers: ProviderRow[];
  onToast: (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;
}

interface Settings {
  providerId: number;
  model: string;
  /** Empty means detect it. */
  from: string;
  to: string;
  history: boolean;
}

export default function TranslateView({ hidden, typeNow, onTyping, imports, providers, onToast }: Props) {
  const [settings, setSettings] = useState<Settings>({ providerId: -1, model: '', from: '', to: 'English', history: false });
  const [prompt, setPrompt] = useState(TRANSLATOR_PROMPT);
  const [history, setHistory] = useState<TranslationRow[]>([]);
  const [input, setInput] = useState(() => draftOf(TRANSLATION).text);
  useEffect(() => keepDraft(TRANSLATION, input), [input]);
  const [output, setOutput] = useState('');
  /** Of a long text, the translation of the parts before the one that is being written */
  const [done, setDone] = useState('');
  /** Speed and cost of the last translation. */
  const [stats, setStats] = useState('');
  const [run, setRun] = useState<{ since: number; thinking: boolean; part: string } | null>(null);
  const [reading, setReading] = useState('');
  const fileRef = useRef<HTMLInputElement>(null);
  const fromFile = useRef('');
  const inputRef = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    if (!typeNow) return;
    inputRef.current?.focus();
    // What is translated already can be typed or pasted over.
    if (output && !run) inputRef.current?.select();
    onTyping();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [typeNow, onTyping]);

  const provider = providers.find((p) => p.id === settings.providerId) ?? providers[0];
  const models = useModels(hidden ? undefined : provider, onToast);
  const modelInfo = models.find((m) => m.id === settings.model) ?? models[0];
  const model = modelInfo?.id ?? '';
  const { from, to } = settings;

  const save = (patch: Partial<Settings>) => {
    const next = { ...settings, ...patch };
    setSettings(next);
    setSetting('translate', JSON.stringify(next)).catch((e) => onToast('err', String(e)));
  };

  useEffect(() => {
    const failed = (e: unknown) => onToast('err', String(e));
    getSetting('translate').then((s) => s && setSettings((d) => ({ ...d, ...JSON.parse(s) }))).catch(failed);
    translatorPrompt().then((p) => p !== null && setPrompt(p)).catch(failed);

    const mine = (e: { conversation_id: number }) => e.conversation_id === TRANSLATION;
    const listeners = [
      onChatChunk((e) => mine(e) && setOutput((text) => text + e.delta)),
      onThinking((e) => mine(e) && setRun((r) => r && { ...r, thinking: true })),
      onFallback((e) => mine(e) && setOutput('')), // drop the partial text from the provider that failed
      onTranslationPart(({ part, parts, done }) => {
        setDone(done);
        setOutput('');
        setRun((r) => r && { ...r, thinking: false, part: ` part ${part} of ${parts}` });
      }),
    ];
    return () => listeners.forEach((l) => l.then((unlisten) => unlisten()));
  }, [onToast]);

  useEffect(() => {
    listTranslations().then(setHistory).catch((e) => onToast('err', String(e)));
  }, [imports, onToast]);

  // Two different languages: picking the other one's language swaps them.
  const setFrom = (lang: string) => save({ from: lang, to: lang === to ? from || other(lang) : to });
  const setTo = (lang: string) => save({ to: lang, from: lang === from ? to : from });
  const swap = () => {
    save({ from: to, to: from });
    if (output) {
      setInput(output);
      setOutput(input);
    }
    setStats('');
  };

  const start = async () => {
    const text = input.trim();
    if (!text || run || reading) return;
    if (!provider) return onToast('warn', 'Add a provider in Settings first.');
    if (!model) return onToast('warn', 'Pick a model first.');
    setOutput('');
    setStats('');
    setRun({ since: Date.now(), thinking: false, part: '' });
    try {
      const { size: contextSize } = await contextOf(model, modelInfo);
      const result = await translate({ providerId: provider.id, model, prompt, from, to, text, contextSize });
      setOutput(result.text);
      const speed = result.tokens_per_sec === null ? '' : `${result.tokens_per_sec.toFixed(1)} tokens/s`;
      setStats([speed, about(result.cost)].filter(Boolean).join(', '));
      const row = result.saved;
      if (row) setHistory((rows) => [row, ...rows]);
      if (result.problem) onToast('err', `Only the beginning was translated. ${result.problem}`);
    } catch (e) {
      setOutput('');
      onToast('err', String(e));
    } finally {
      setDone('');
      setRun(null);
    }
  };

  /** Puts the text of a file into the box. */
  const openFile = async (file: File | undefined) => {
    if (!file || run || reading) return;
    if (!isDocument(file)) return onToast('warn', `Only ${DOCUMENT_NAMES} can be opened.`);
    try {
      const content = await readDocument(file, false, setReading);
      const text = plainText(content);
      if (content.isScan) onToast('warn', `${file.name} has hardly any text, so it is probably a scan. The translator can only read text.`);
      if (!text) return;
      // Nothing is lost if the text came from a file, or was translated and is in the history.
      const isTyped = input.trim() && input !== fromFile.current && !output;
      if (isTyped && !confirm(`Replace what you typed with the text from ${file.name}?`)) return;
      fromFile.current = text;
      setInput(text);
      setOutput('');
      setStats('');
    } catch (e) {
      onToast('err', e instanceof Error ? e.message : String(e));
    } finally {
      setReading('');
    }
  };

  const open = (row: TranslationRow) => {
    if (run) return;
    // Imported ones can lack a language.
    save({ from: row.source_lang, to: row.target_lang || (to === row.source_lang ? other(to) : to) });
    setInput(row.source);
    setOutput(row.result);
    setStats('');
  };

  const remove = async (id: number | null) => {
    if (id === null && !confirm('Delete the whole translation history?')) return;
    try {
      await deleteTranslation(id);
      setHistory((rows) => (id === null ? [] : rows.filter((r) => r.id !== id)));
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const changePrompt = (text: string | null) => {
    setPrompt(text ?? TRANSLATOR_PROMPT);
    setTranslatorPrompt(text).catch((e) => onToast('err', String(e)));
  };

  const copy = () =>
    navigator.clipboard.writeText(output).then(
      () => onToast('ok', 'Translation copied.'),
      (e) => onToast('err', String(e))
    );

  const shown = done + withoutThinking(output);
  return (
    <main className="main translate" hidden={hidden}>
      <div className="chat-header">
        <select title="Provider" value={provider?.id ?? -1} disabled={!!run} onChange={(e) => save({ providerId: Number(e.target.value) })}>
          {providers.length === 0 && <option value={-1}>No providers yet</option>}
          {providers.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
        <select title="Model" value={model} disabled={!!run || models.length === 0} onChange={(e) => save({ model: e.target.value })}>
          {models.length === 0 && <option value="">No models loaded</option>}
          {models.map((m) => <option key={m.id} value={m.id}>{m.id}</option>)}
        </select>
        <button
          className={settings.history ? 'active' : ''}
          style={{ marginLeft: 'auto' }}
          aria-expanded={settings.history}
          onClick={() => save({ history: !settings.history })}
        >
          History
        </button>
      </div>

      <details style={{ borderBottom: '1px solid var(--border)', background: 'var(--panel)' }}>
        <summary style={{ padding: '6px 16px', cursor: 'pointer', fontSize: 12, color: 'var(--muted)' }}>
          System prompt {prompt === TRANSLATOR_PROMPT ? '(translator)' : '(changed)'}
        </summary>
        <div style={{ padding: '0 16px 10px' }}>
          <textarea value={prompt} onChange={(e) => changePrompt(e.target.value)} rows={5} style={{ width: '100%' }} />
          <div style={{ display: 'flex', alignItems: 'center', gap: 10, fontSize: 12, color: 'var(--muted)' }}>
            <button className="small" disabled={prompt === TRANSLATOR_PROMPT} onClick={() => changePrompt(null)}>Reset</button>
            The two languages are added automatically.
          </div>
        </div>
      </details>

      <div className="translate-body">
        <div className="translate-work">
          <div className="translate-languages">
            <select title="Translate from" value={from} disabled={!!run} onChange={(e) => setFrom(e.target.value)}>
              <option value="">Detect language</option>
              {languages(from).map((l) => <option key={l}>{l}</option>)}
            </select>
            <button onClick={swap} disabled={!!run || !from} title={from ? 'Swap the languages' : 'Pick a language to translate from first'}>
              Swap
            </button>
            <select title="Translate to" value={to} disabled={!!run} onChange={(e) => setTo(e.target.value)}>
              {languages(to).map((l) => <option key={l}>{l}</option>)}
            </select>
          </div>
          <div className="translate-texts">
            <textarea
              ref={inputRef}
              dir="auto"
              value={input}
              readOnly={!!reading}
              onChange={(e) => setInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && e.ctrlKey) start();
              }}
              onPaste={(e) => {
                if (e.clipboardData.files.length === 0 || e.clipboardData.getData('text/plain')) return;
                e.preventDefault();
                openFile(e.clipboardData.files[0]);
              }}
              placeholder="Text to translate (Ctrl+Enter to start)"
            />
            <textarea dir="auto" value={shown} readOnly placeholder="Translation" aria-label="Translation" />
          </div>
          <div className="translate-buttons">
            {run ? (
              <button className="primary" onClick={() => stopReply(TRANSLATION).catch((e) => onToast('err', String(e)))}>Stop</button>
            ) : (
              <button className="primary" onClick={start} disabled={!input.trim() || !!reading}>Translate</button>
            )}
            <input ref={fileRef} type="file" accept={DOCUMENT_TYPES} hidden onChange={(e) => {
              openFile(e.target.files?.[0]);
              e.target.value = ''; // so the same file can be picked again
            }} />
            <button disabled={!!run || !!reading} title={`Takes the text from ${DOCUMENT_NAMES}`} onClick={() => fileRef.current?.click()}>Open file</button>
            <button disabled={!!run || (!input && !output)} onClick={() => { setInput(''); setOutput(''); setStats(''); }}>Clear</button>
            <span className="translate-status" role="status">
              {run ? (
                <Status label={shown || run.part ? `Translating${run.part}` : run.thinking || output ? 'Thinking' : 'Waiting for the server'} since={run.since} />
              ) : (
                reading || stats
              )}
            </span>
            <button disabled={!!run || !output} onClick={copy}>Copy translation</button>
          </div>
        </div>

        {settings.history && (
          <aside className="history" aria-label="Translation history">
            <div className="sidebar-header">
              <span>History</span>
              <button className="small danger" disabled={history.length === 0} onClick={() => remove(null)}>Delete all</button>
            </div>
            <div className="history-list">
              {history.length === 0 && <div className="history-empty">Your translations will be listed here.</div>}
              {history.map((row) => (
                <div key={row.id} className="history-item" onClick={() => open(row)} title="Click to open">
                  <div className="history-about">
                    <span>{[direction(row), when(row.created_at)].filter(Boolean).join(', ')}</span>
                    <button className="small danger" title="Delete" onClick={(e) => { e.stopPropagation(); remove(row.id); }}>✕</button>
                  </div>
                  <div className="history-text" dir="auto">{row.source}</div>
                  <div className="history-text result" dir="auto">{row.result}</div>
                </div>
              ))}
            </div>
          </aside>
        )}
      </div>
    </main>
  );
}

/** Some models write their reasoning into the reply before the actual text. */
function withoutThinking(text: string) {
  if (!text.trimStart().startsWith('<think>')) return text;
  const end = text.indexOf('</think>');
  return end < 0 ? '' : text.slice(end + '</think>'.length).trimStart();
}

const other = (lang: string) => (lang === 'English' ? 'Spanish' : 'English');

/** The languages to pick from. Imported translations can use others. */
const languages = (picked: string) => (!picked || LANGUAGES.includes(picked) ? LANGUAGES : [picked, ...LANGUAGES]);

function direction({ source_lang: from, target_lang: to }: TranslationRow) {
  if (from && to) return `${from} to ${to}`;
  return to ? `To ${to}` : from && `From ${from}`;
}

const when = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

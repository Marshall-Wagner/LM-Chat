import { Fragment, ReactNode, useEffect, useMemo, useRef, useState } from 'react';
import {
  Approval,
  ApprovalMode,
  ConversationRow,
  Mode,
  ModelPrice,
  PersonaRow,
  PlainMessage,
  ProviderRow,
  Stage,
  ToolInfo,
  agentSend,
  chatSend,
  chooseFolder,
  getSetting,
  modelPrice,
  openLink,
  patchConversation,
  saveImage,
  setApproval,
  setContextOverride,
  setPlanModel,
  setSetting,
  setStage,
  stopReply,
  trimMessages,
} from '../lib/api';
import { draftOf, keepDraft } from '../lib/drafts';
import { Doc, chosenPages, writeDocuments } from '../lib/documents';
import { DOCUMENT_NAMES, DOCUMENT_TYPES, MAX_PICTURES, drawPages, isDocument, isPdf, readDocument } from '../lib/files';
import { Command, commandsFor, isBuiltIn, parseCommand, typedName } from '../lib/commands';
import { contextOf, useModels } from '../lib/models';
import { about, dollars } from '../lib/money';
import { Persona, toPersona } from '../lib/presets';
import { Run } from '../lib/runs';
import ApprovalCard from './ApprovalCard';
import Attachments from './Attachments';
import CommandMenu from './CommandMenu';
import MessageText from './MessageText';
import PersonaEditor from './PersonaEditor';
import Status from './Status';
import {
  DEFAULT_CONTEXT,
  DEFAULT_TEMPERATURE,
  estimateTokens,
  isDefaultTemperature,
} from '../lib/defaults';

/** The parts of a conversation that can be changed here. */
type Settings = Partial<
  Pick<
    ConversationRow,
    'provider_id' | 'model' | 'temperature' | 'system_prompt' | 'persona' | 'folder' | 'approval' | 'stage' | 'plan_provider_id' | 'plan_model'
  >
>;

interface Props {
  mode: Mode;
  conversation: ConversationRow;
  messages: PlainMessage[];
  /** Set while a reply is being written here. */
  run?: Run;
  /** Put the cursor into the message box. */
  typeNow: boolean;
  onTyping: () => void;
  onLoad: (id: number) => void;
  onStart: (id: number, request: string, before: number, send: () => Promise<void>) => Promise<void>;
  onAnswer: (id: number, approval: Approval, choice: 'once' | 'all' | 'no') => void;
  providers: ProviderRow[];
  /** Built-in ones first, then the user's own. */
  personas: Persona[];
  /** The user's own slash commands. */
  commands: PersonaRow[];
  tools: ToolInfo[];
  refreshPersonas: () => Promise<void>;
  onChange: (patch: Settings) => void;
  /** Opens the settings to look at or change what a model costs. */
  onPrices: (providerId: number, model: string) => void;
  onToast: (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;
}

/** Tokens kept free for the reply: an eighth of the window. */
const roomForReply = (size: number) => Math.min(8192, Math.max(1024, Math.floor(size / 8)));

/** Tokens for the chat and the reply. An agent also needs room for what it reads. */
const roomForChat = (size: number, mode: Mode, systemPrompt: string) => Math.max(0, (mode === 'agent' ? Math.floor(size / 2) : size) - estimateTokens(systemPrompt));

const STAGES: { id: Stage; label: string; hint: string }[] = [
  { id: 'plan', label: 'Plan', hint: 'Only looks at your files and writes a plan. Nothing is changed.' },
  { id: 'act', label: 'Act', hint: 'Does things: changes files and runs commands.' },
];

export default function ChatView({
  mode, conversation, messages: saved, run, typeNow, onTyping, onLoad, onStart, onAnswer, providers, personas, commands: ownCommands, tools, refreshPersonas,
  onChange, onPrices, onToast,
}: Props) {
  const sending = !!run;
  // While a reply is being written its question may or may not be in the database yet.
  const messages: PlainMessage[] = useMemo(
    () =>
      run
        ? [
            ...saved.slice(0, run.before),
            { id: -1, conversation_id: conversation.id, role: 'user', content: run.request, created_at: 0 },
          ]
        : saved,
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [saved, run?.request, run?.before, conversation.id]
  );
  const [input, setInput] = useState(() => draftOf(conversation.id).text);

  const [temperature, setTemperature] = useState(conversation.temperature ?? DEFAULT_TEMPERATURE);
  const systemPrompt = conversation.system_prompt;
  // A deleted assistant leaves its id behind; the chat keeps its prompt.
  const persona = personas.find((p) => p.id === conversation.persona) ?? personas[0];
  const allowedTools = persona.tools ?? tools.filter((t) => !t.needs_folder).map((t) => t.name);
  const editsImages = mode === 'agent' && tools.some((t) => !t.needs_folder && allowedTools.includes(t.name));
  const usesFolder = mode === 'agent' && tools.some((t) => t.needs_folder && allowedTools.includes(t.name));
  const [editor, setEditor] = useState<{ kind: PersonaRow['kind']; row: PersonaRow | null } | null>(null);

  // Agents that work with files plan and act, each with a model of its own.
  const stage: Stage = usesFolder ? conversation.stage : 'act';
  const provided = (id: number | null) => providers.find((p) => p.id === id); // it may have been deleted
  const act = { provider: provided(conversation.provider_id) ?? providers[0], model: conversation.model ?? '' };
  const planProvider = provided(conversation.plan_provider_id);
  // Until the user picks a model for planning, both use the same one.
  const plan = planProvider ? { provider: planProvider, model: conversation.plan_model ?? '' } : act;
  const twoProviders = usesFolder && plan.provider !== act.provider;
  // LM Studio loads a model for the first message. Only then is the size of its window known.
  const actModels = useModels(act.provider, onToast, sending && act.provider?.kind === 'lm-studio');
  const planModels = useModels(twoProviders ? plan.provider : undefined, onToast, sending && plan.provider?.kind === 'lm-studio');
  const choice = (s: Stage) => {
    const { provider, model: wanted } = s === 'plan' ? plan : act;
    const offered = s === 'plan' && twoProviders ? planModels : actModels;
    // The saved model may not be offered any more.
    const info = offered.find((m) => m.id === wanted) ?? offered[0];
    return { provider, offered, info, model: info?.id ?? wanted };
  };
  const { provider, offered: models, info: modelInfo, model } = choice(stage);
  const providerId = provider?.id ?? -1;

  // Data URLs, appended to the message text as markdown images.
  const [attachments, setAttachments] = useState(() => draftOf(conversation.id).images);
  const [documents, setDocuments] = useState(() => draftOf(conversation.id).documents);
  const [reading, setReading] = useState('');
  useEffect(() => keepDraft(conversation.id, input, attachments, documents), [conversation.id, input, attachments, documents]);
  const hasAttachments = attachments.length + documents.length > 0;

  const [ctxSize, setCtxSize] = useState(DEFAULT_CONTEXT);
  const scrollRef = useRef<HTMLDivElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    if (!typeNow) return;
    inputRef.current?.focus();
    onTyping();
  }, [typeNow, onTyping]);

  // Guards provider, model, temperature and presets against accidental edits.
  // Saved per chat in settings as `lock:<id>`.
  const [locked, setLocked] = useState(false);
  useEffect(() => {
    getSetting(`lock:${conversation.id}`)
      .then((v) => setLocked(v === '1'))
      .catch(() => setLocked(false));
  }, [conversation.id]);

  const save = (settings: Settings) => {
    onChange(settings);
    patchConversation(conversation.id, {
      providerId: settings.provider_id,
      model: settings.model,
      temperature: settings.temperature,
      systemPrompt: settings.system_prompt,
      persona: settings.persona,
    }).catch((e) => onToast('err', String(e)));
  };

  const applyPersona = (p: Persona) => save({ persona: p.id, system_prompt: p.systemPrompt });

  const toggleLock = () => {
    const next = !locked;
    setLocked(next);
    setSetting(`lock:${conversation.id}`, next ? '1' : '0').catch(() => undefined);
    onToast('info', next ? 'Chat controls locked.' : 'Chat controls unlocked.');
  };

  const resetDefaults = () => {
    setTemperature(DEFAULT_TEMPERATURE);
    save({ temperature: DEFAULT_TEMPERATURE });
    applyPersona(personas[0]);
    setContextOverride(model, 0).then(() => setCtxRev((r) => r + 1)).catch(() => undefined);
    onToast('ok', 'Reset to defaults.');
  };

  const changeTemperature = (t: number) => {
    if (locked) return;
    setTemperature(t);
    save({ temperature: t });
  };

  const savePlan = (plan_provider_id: number, plan_model: string) => {
    onChange({ plan_provider_id, plan_model });
    setPlanModel(conversation.id, plan_provider_id, plan_model).catch((e) => onToast('err', String(e)));
  };

  const changeProvider = (id: number) => {
    if (locked) return;
    if (stage === 'plan') savePlan(id, model);
    else save({ provider_id: id });
  };

  const changeModel = (m: string) => {
    if (locked) return;
    if (stage === 'plan') savePlan(providerId, m);
    else save({ model: m });
  };

  const changeStage = async (next: Stage) => {
    await setStage(conversation.id, next);
    onChange({ stage: next });
  };

  const pickFolder = () =>
    chooseFolder(conversation.id)
      .then((folder) => folder && onChange({ folder }))
      .catch((e) => onToast('err', String(e)));

  const changeApproval = (approval: ApprovalMode) =>
    setApproval(conversation.id, approval)
      .then(() => onChange({ approval }))
      .catch((e) => onToast('err', String(e)));

  // undefined until it is looked up, null if it is not known
  const [price, setPrice] = useState<ModelPrice | null | undefined>();
  useEffect(() => {
    setPrice(undefined);
    if (providerId < 0 || !model) return;
    let cancelled = false;
    modelPrice(providerId, model).then((p) => !cancelled && setPrice(p)).catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [providerId, model]);

  useEffect(() => onLoad(conversation.id), [conversation.id, onLoad]);

  // A manual context size wins over detection
  const [ctxOverridden, setCtxOverridden] = useState(false);
  const [ctxRev, setCtxRev] = useState(0); // bump to detect again
  useEffect(() => {
    if (!model) return;
    let cancelled = false;
    contextOf(model, modelInfo)
      .then(({ size, own }) => {
        if (cancelled) return;
        setCtxOverridden(own);
        setCtxSize(size);
      })
      .catch(() => !cancelled && setCtxSize(DEFAULT_CONTEXT));
    return () => {
      cancelled = true;
    };
  }, [model, modelInfo, ctxRev]);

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
      setCtxRev((r) => r + 1);
      onToast('ok', n > 0 ? `${model} now has ${n.toLocaleString()} tokens of context.` : 'The context size is detected again.');
    } catch (e) {
      onToast('err', String(e));
    }
  };

  useEffect(() => {
    const el = scrollRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [messages, run]);

  // Grow the message box with its text, up to the max-height in the stylesheet.
  useEffect(() => {
    const el = inputRef.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${el.scrollHeight + 2}px`;
  }, [input]);

  const historyTokens = useMemo(() => messages.reduce((sum, m) => sum + estimateTokens(countable(m.content)), 0), [messages]);
  const usedTokens = historyTokens + estimateTokens(systemPrompt);
  const spent = saved.reduce((sum, m) => sum + (m.cost ?? 0), 0);
  const pct = ctxSize > 0 ? Math.min(100, Math.round((usedTokens / ctxSize) * 100)) : 0;
  const meterClass = pct >= 95 ? 'over' : pct >= 80 ? 'warn' : '';
  // A third is kept for questions about them. Otherwise they would be left out of the chat right after the first one.
  const roomForDocuments = Math.floor(((roomForChat(ctxSize, mode, systemPrompt) - roomForReply(ctxSize)) * 2) / 3);

  /**
   * Sends a message and starts the reply. With `typed`, that is what the chat shows and
   * keeps, while the model gets `text`. Returns false if something is missing.
   */
  const send = (
    text: string,
    { typed, to = stage, look = false, images = [], docs = [] }: { typed?: string; to?: Stage; look?: boolean; images?: string[]; docs?: Doc[] } = {}
  ) => {
    if (sending) return false;
    const { provider, model, info } = choice(to);
    if (!provider) {
      onToast('warn', 'Add a provider in Settings first.');
      return false;
    }
    if (!model) {
      onToast('warn', 'Pick a model first.');
      return false;
    }

    const seeImages = info?.vision !== false;
    if (images.length > 0 && !seeImages) {
      onToast('warn', `${model} can't see images. ${editsImages ? 'It can still edit them, but only from your description.' : 'Pick a vision model to ask about this one.'}`);
    }
    if (editsImages && images.length > 1) {
      onToast('warn', 'This agent edits one image at a time. It works on the last one you attached.');
    }

    // Models answer better when the question comes after a long text.
    const before = writeDocuments(docs, roomForDocuments).map((d) => d?.text);
    const withAttachments = (words: string) => [...before, words, images.map((a, i) => `![image ${i + 1}](${a})`).join('\n')].filter(Boolean).join('\n\n');
    const shown = withAttachments(typed ?? text);
    onStart(conversation.id, shown, messages.length, async () => {
      try {
        if (to !== stage) await changeStage(to);
      } catch (e) {
        onToast('err', String(e));
      }
      const { size } = await contextOf(model, info).catch(() => ({ size: DEFAULT_CONTEXT }));
      const room = roomForChat(size, mode, systemPrompt);
      let history: [string, string][] = messages.map((m) => [m.role, m.content]);
      const keep = await trimMessages([...history.map((h) => h[1]), withAttachments(text)].map(countable), room, roomForReply(size));
      if (keep.length <= history.length) {
        const total = history.length;
        history = history.slice(keep[0]);
        // Many models want the first message to be from the user.
        while (history[0]?.[0] === 'assistant') history.shift();
        onToast('info', `The chat is longer than ${model} can read. The oldest messages were left out (${total - history.length} of ${total}).`);
      }
      history.push(['user', withAttachments(text)]);

      const request = {
        providerId: provider.id,
        model,
        conversationId: conversation.id,
        systemPrompt,
        temperature,
        messages: history, // last entry is the new user message; the backend saves it
        seeImages,
        contextSize: size,
      };
      await (mode === 'agent'
        ? agentSend({ ...request, tools: allowedTools, stage: look ? 'look' : to, typed: typed === undefined ? undefined : shown })
        : chatSend(request));
    });
    return true;
  };

  // Slash commands
  const commands = mode === 'agent' ? commandsFor(ownCommands, usesFolder) : [];
  const [picked, setPicked] = useState(0);
  const [menuClosed, setMenuClosed] = useState(false);
  const started = mode === 'agent' && !menuClosed ? typedName(input) : undefined;
  const matching = started === undefined ? [] : commands.filter((c) => c.name.startsWith(started)).sort((a, b) => Number(b.name === started) - Number(a.name === started));

  const type = (text: string) => {
    setInput(text);
    setPicked(0);
    if (!text.startsWith('/')) setMenuClosed(false);
  };

  const complete = (command: Command) => {
    type(`/${command.name} `);
    inputRef.current?.focus();
  };

  /** Sends what is in the message box. */
  const submit = () => {
    const text = input.trim();
    if ((!text && !hasAttachments) || reading) return;
    const wrong = documents.find((d) => !chosenPages(d));
    if (wrong) {
      onToast('warn', `Type which ${wrong.unit}s of ${wrong.name} to send, such as 1-${Math.min(5, wrong.pages.length)}.`);
      return;
    }
    const called = mode === 'agent' ? parseCommand(input) : null;
    let ok: boolean;
    if (called) {
      const command = commands.find((c) => c.name === called.name);
      if (!command) {
        onToast('warn', isBuiltIn(called.name) ? `/${called.name} needs an agent that works with files, such as Coder.` : `There is no command /${called.name}. Type / to see all of them.`);
        return;
      }
      if (!command.row && !conversation.folder) {
        onToast('warn', 'Choose a folder first.');
        return;
      }
      ok = send(command.prompt(called.rest), { typed: text, to: command.stage, look: command.look, images: attachments, docs: documents });
    } else {
      ok = send(text, { images: attachments, docs: documents });
    }
    if (!ok) return;
    type('');
    setAttachments([]);
    setDocuments([]);
  };

  const onKey = (e: React.KeyboardEvent) => {
    if (started !== undefined && e.key === 'Escape') {
      setMenuClosed(true);
      return;
    }
    if (matching.length > 0) {
      const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (step) {
        e.preventDefault();
        setPicked((picked + step + matching.length) % matching.length);
        return;
      }
      // The first Enter picks, so there is a chance to say more. The second one sends.
      if (e.key === 'Tab' || (e.key === 'Enter' && !e.shiftKey && matching[picked].name !== started)) {
        e.preventDefault();
        complete(matching[picked]);
        return;
      }
    }
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      submit();
    }
  };

  /** Quote the selected part of a reply, or all of it, in the message box. */
  const quote = (content: string, button: HTMLElement) => {
    const box = button.closest('.msg')?.querySelector('.msg-text');
    const sel = window.getSelection();
    const selected = box?.contains(sel?.anchorNode ?? null) && box.contains(sel?.focusNode ?? null) ? sel?.toString().trim() : '';
    const quoted = (selected || content.replace(IMAGES, '').trim())
      .split('\n')
      .map((line) => (line.trim() ? `> ${line}` : '>'))
      .join('\n');
    setInput((cur) => `${cur.trim() ? `${cur.trimEnd()}\n\n` : ''}${quoted}\n\n`);
    requestAnimationFrame(() => {
      const el = inputRef.current;
      if (!el) return;
      el.focus();
      el.setSelectionRange(el.value.length, el.value.length);
      el.scrollTop = el.scrollHeight;
    });
  };

  /** Links open in the browser, and only from here. */
  const followLink = (target: EventTarget) => {
    const address = (target as HTMLElement).closest<HTMLElement>('a[data-address]')?.dataset.address;
    if (address) openLink(address).catch((e) => onToast('err', String(e)));
  };

  const copyImage = async (url: string) => {
    try {
      // Linux only allows this right after the click, so there is no waiting for the picture.
      const type = url.slice('data:'.length, url.indexOf(';'));
      await navigator.clipboard.write([new ClipboardItem({ [type]: fetch(url).then((r) => r.blob()) })]);
      onToast('ok', 'Image copied.');
    } catch (e) {
      onToast('err', `Could not copy the image: ${String(e)}`);
    }
  };

  const pickFiles = async (files: FileList | null) => {
    if (!files) return;
    const all = Array.from(files);
    const images = all.filter((f) => f.type.startsWith('image/'));
    const docs = all.filter(isDocument);
    if (images.length + docs.length === 0 && all.length > 0) onToast('warn', `Only images and ${DOCUMENT_NAMES} can be attached.`);
    for (const f of images.slice(0, 4)) {
      const b64 = await readAsDataUrl(f);
      setAttachments((a) => [...a, b64]);
    }
    for (const f of docs.slice(0, 4)) await attachDocument(f);
  };

  const attachDocument = async (file: File) => {
    // Agents that edit images only look at one.
    const canSee = !editsImages && modelInfo?.vision !== false;
    try {
      const { unit, pages, titles, pictures, isScan } = await readDocument(file, canSee, setReading);
      const scan = `${file.name} has hardly any text, so it is probably a scan.`;
      if (pictures.length > 0) {
        setAttachments((a) => [...a, ...pictures]);
        const which = pictures.length < pages.length ? `The first ${pictures.length} of its ${pages.length} pages were` : pages.length > 1 ? 'Its pages were' : 'Its page was';
        onToast('info', `${scan} ${which} attached as pictures.`);
      } else if (isScan) {
        onToast('warn', `${scan} ${editsImages ? 'This agent can only read text in PDFs. A chat with a model that can see images can read scans.' : 'Pick a model that can see images and attach it again.'}`);
      }
      if (pages.some(Boolean)) setDocuments((d) => [...d, { name: file.name, unit, pages, titles, chosen: pages.length > 1 ? `1-${pages.length}` : '1', file: isPdf(file) ? file : undefined }]);
    } catch (e) {
      onToast('err', e instanceof Error ? e.message : String(e));
    } finally {
      setReading('');
    }
  };

  const attachAsPictures = async (doc: Doc) => {
    const numbers = chosenPages(doc);
    if (!doc.file || !numbers) return;
    if (numbers.length > MAX_PICTURES) {
      onToast('warn', `Up to ${MAX_PICTURES} pages can be sent as pictures. Type which ones, such as 1-${MAX_PICTURES}.`);
      return;
    }
    try {
      const pictures = await drawPages(doc.file, numbers, setReading);
      setAttachments((a) => [...a, ...pictures]);
      setDocuments((docs) => docs.filter((d) => d.file !== doc.file));
      if (modelInfo?.vision === false) onToast('warn', `${model} can't see images. Pick a model that can before you send this.`);
    } catch (e) {
      onToast('err', e instanceof Error ? e.message : String(e));
    } finally {
      setReading('');
    }
  };

  return (
    <>
      <div className="chat-header">
        {usesFolder && (
          <div className="stage-switch" role="group" aria-label="Mode">
            {STAGES.map(({ id, label, hint }) => (
              <button
                key={id}
                className={stage === id ? 'active' : ''}
                aria-pressed={stage === id}
                disabled={sending}
                onClick={() => changeStage(id).catch((e) => onToast('err', String(e)))}
                title={`${hint} Uses ${choice(id).model || 'no model yet'}${choice(id).provider ? ` from ${choice(id).provider.name}` : ''}. Plan and Act each remember the provider and model you pick.`}
              >
                {label}
                <span>{choice(id).model || 'no model'}</span>
              </button>
            ))}
          </div>
        )}

        <select
          value={providerId}
          onChange={(e) => changeProvider(Number(e.target.value))}
          disabled={locked}
          title={locked ? 'Locked. Click Unlock to change.' : usesFolder ? `Provider for ${stage === 'plan' ? 'planning' : 'acting'}` : 'Provider'}
        >
          {providers.length === 0 && <option value={-1}>No providers yet</option>}
          {providers.map((p) => (
            <option key={p.id} value={p.id}>{p.name}</option>
          ))}
        </select>

        <select
          value={model}
          onChange={(e) => changeModel(e.target.value)}
          disabled={locked || models.length === 0}
          title={locked ? 'Locked. Click Unlock to change.' : usesFolder ? `Model for ${stage === 'plan' ? 'planning' : 'acting'}` : 'Model'}
        >
          {models.length === 0 && <option value="">No models loaded</option>}
          {models.map((m) => (
            <option key={m.id} value={m.id}>{m.id}</option>
          ))}
        </select>

        <div className="preset-chips">
          {personas.map((p) => (
            <span
              key={p.id}
              className={`chip ${persona.id === p.id ? 'active' : ''} ${locked ? 'disabled' : ''}`}
              onClick={() => !locked && applyPersona(p)}
              title={locked ? 'Locked. Click Unlock to change.' : (p.systemPrompt || 'No system prompt')}
              style={locked ? { opacity: 0.5, cursor: 'not-allowed' } : undefined}
            >
              {p.name}
            </span>
          ))}
          {persona.row && (
            <button className="small" disabled={locked} onClick={() => setEditor({ kind: mode, row: persona.row ?? null })}>Edit</button>
          )}
          <button className="small" disabled={locked} onClick={() => setEditor({ kind: mode, row: null })}>
            {mode === 'agent' ? '+ New agent' : '+ New assistant'}
          </button>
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
            {locked ? 'Unlock' : 'Lock'}
          </button>
          <button
            className="small"
            onClick={resetDefaults}
            disabled={locked}
            title="Reset temperature, system prompt and context size to defaults"
          >
            Reset
          </button>
        </div>

        <div
          className="context-meter"
          onClick={() => model && editCtxSize()}
          title={`About ${usedTokens} of ${ctxSize} tokens used${ctxOverridden ? ' (size set manually)' : ''}. Click to set the context size.`}
          style={{ cursor: 'pointer' }}
        >
          <span>{pct}%</span>
          <div className="meter-bar"><div className={`meter-fill ${meterClass}`} style={{ width: `${pct}%` }} /></div>
          <span className="mono">{fmt(ctxSize)}{ctxOverridden ? '*' : ''}</span>
        </div>

        {(spent > 0 || price === null || (price && price.source !== 'local')) && (
          <button className="small cost" title={costHint(spent, price, usedTokens, model)} onClick={() => onPrices(providerId, model)}>
            {spent > 0 ? about(spent) : price ? '$0.00' : 'Set price'}
          </button>
        )}
      </div>

      <details style={{ borderBottom: '1px solid var(--border)', background: 'var(--panel)' }}>
        <summary style={{ padding: '6px 16px', cursor: 'pointer', fontSize: 12, color: 'var(--muted)' }}>
          System prompt {systemPrompt ? '(set)' : '(none)'}, {persona.name}
        </summary>
        <div style={{ padding: '0 16px 10px' }}>
          <textarea
            value={systemPrompt}
            onChange={(e) => save({ system_prompt: e.target.value })}
            placeholder="Custom instructions for this chat…"
            rows={3}
            style={{ width: '100%' }}
          />
        </div>
      </details>

      {usesFolder && (
        <div className="folder-bar">
          <span title={conversation.folder ?? undefined}>
            {conversation.folder ? `Works in ${conversation.folder}` : 'This agent needs a folder to work with files or run commands.'}
          </span>
          <button className={`small ${conversation.folder ? '' : 'primary'}`} disabled={sending || locked} onClick={pickFolder}>
            {conversation.folder ? 'Change' : 'Choose folder'}
          </button>
          {conversation.folder && (
            <select
              aria-label="Approval"
              value={conversation.approval === 'ask' ? 'ask' : 'auto'}
              disabled={sending || locked}
              onChange={(e) => changeApproval(e.target.value as ApprovalMode)}
              title={
                conversation.approval === 'ask'
                  ? 'You approve every step, including reading files.'
                  : 'Runs without asking: reading, creating new files, and simple commands that only look at things in this folder. Everything else, anything outside this folder, and anything that uses PATH still asks. Git has its own setting.'
              }
            >
              <option value="ask">Ask about everything</option>
              <option value="auto">Auto-approve safe steps</option>
            </select>
          )}
          {conversation.folder && (
            <label
              title={
                conversation.approval === 'ask'
                  ? 'This works together with "Auto-approve safe steps". Right now you approve every step.'
                  : 'Runs without asking: git commands that only look, such as status, log, diff and show. Everything that changes something, such as add, commit, reset or push, always asks.'
              }
            >
              <input
                type="checkbox"
                checked={conversation.approval === 'auto_git'}
                disabled={sending || locked || conversation.approval === 'ask'}
                onChange={(e) => changeApproval(e.target.checked ? 'auto_git' : 'auto')}
              />
              Auto-approve safe git commands
            </label>
          )}
        </div>
      )}

      <div
        className="messages"
        ref={scrollRef}
        // Selecting the text of a link ends with a click as well, and a double-click is two.
        onClick={(e) => e.detail < 2 && window.getSelection()?.isCollapsed !== false && followLink(e.target)}
        onKeyDown={(e) => e.key === 'Enter' && !e.repeat && followLink(e.target)}
      >
        {messages.length === 0 && (
          <div className="empty-state">
            <div>{mode === 'agent' ? usesFolder ? stage === 'plan' ? 'Say what you want done. You get a plan first, and nothing is changed.' : 'Say what you want done, or type / to see the commands.' : 'Paste a screenshot (Ctrl+V) or click Attach, then say what to change.' : 'Start the conversation.'}</div>
          </div>
        )}
        {messages.map((m, i) => (
          <div key={m.id} className={`msg ${m.role}`}>
            <div className="role-label">{m.role === 'user' ? 'You' : m.stage === 'plan' ? 'Plan' : 'Assistant'}</div>
            <div className="msg-text"><MessageText content={m.content} style={m.role === 'assistant' ? 'reply' : 'typed'} agent={mode === 'agent'} /></div>
            {m.role === 'assistant' && (
              <div className="msg-footer">
                {m.stage === 'plan' && usesFolder && !sending && i === messages.length - 1 && (
                  <button
                    className="small primary"
                    title={`Switches to Act and starts, with ${choice('act').model || 'the model you pick there'}`}
                    onClick={() => send('Carry out this plan.', { to: 'act' })}
                  >
                    Carry out this plan
                  </button>
                )}
                <button
                  className="small"
                  title="Quote this reply, or only the part you have selected"
                  onMouseDown={(e) => e.preventDefault()} // keep the selection
                  onClick={(e) => quote(m.content, e.currentTarget)}
                >
                  Quote
                </button>
                {(m.content.match(IMAGES) ?? []).slice(-1).map((image) => {
                  const url = image.slice(image.indexOf('(') + 1, -1);
                  return (
                    <Fragment key="image">
                      <button
                        className="small"
                        onClick={() => saveImage(url).then((path) => onToast('ok', `Saved to ${path}`)).catch((e) => onToast('err', String(e)))}
                      >
                        Save image
                      </button>
                      <button className="small" onClick={() => copyImage(url)}>Copy image</button>
                    </Fragment>
                  );
                })}
                <span className="reply-stats">{replyStats(m)}</span>
              </div>
            )}
          </div>
        ))}
        {run?.text && (
          <div className="assistant msg stream-cursor">
            <div className="role-label">Assistant</div>
            <div className="msg-text"><MessageText content={run.text} style="reply" /></div>
          </div>
        )}
        {run?.approval ? (
          <>
            {run.steps.length > 0 && <Steps steps={run.steps} />}
            <ApprovalCard
              approval={run.approval}
              folder={conversation.folder ?? ''}
              onAnswer={(choice) => run.approval && onAnswer(conversation.id, run.approval, choice)}
            />
          </>
        ) : (
          run?.working && <Pending run={run} />
        )}
      </div>

      <Attachments
        images={attachments}
        documents={documents}
        reading={reading}
        room={roomForDocuments}
        model={model}
        onImages={setAttachments}
        onDocuments={setDocuments}
        onPictures={attachAsPictures}
      />

      <div className="composer">
        {started !== undefined && (
          <CommandMenu
            commands={matching}
            selected={picked}
            note={usesFolder ? '' : 'The built-in commands need an agent that works with files, such as Coder.'}
            onPick={complete}
            onEdit={(row) => setEditor({ kind: 'command', row })}
          />
        )}
        <input ref={fileRef} type="file" accept={`image/*,${DOCUMENT_TYPES}`} multiple hidden onChange={(e) => {
          pickFiles(e.target.files);
          e.target.value = ''; // so the same file can be picked again
        }} />
        <button title={`Attach images, or ${DOCUMENT_NAMES}`} disabled={!!reading} onClick={() => fileRef.current?.click()}>Attach</button>
        <textarea
          ref={inputRef}
          value={input}
          onChange={(e) => type(e.target.value)}
          onKeyDown={onKey}
          onPaste={(e) => {
            // Word and Excel add a picture of the copied text; paste the text then.
            if (e.clipboardData.files.length === 0 || e.clipboardData.getData('text/plain')) return;
            e.preventDefault();
            pickFiles(e.clipboardData.files);
          }}
          placeholder={mode === 'agent' ? 'Message… (Enter to send, Shift+Enter for newline, / for commands)' : 'Message… (Enter to send, Shift+Enter for newline)'}
          rows={1}
        />
        {sending ? (
          <button className="primary" onClick={() => stopReply(conversation.id).catch((e) => onToast('err', String(e)))}>
            Stop
          </button>
        ) : (
          <button className="primary" onClick={submit} disabled={(!input.trim() && !hasAttachments) || !!reading}>Send</button>
        )}
      </div>

      {editor && (
        <PersonaEditor
          kind={editor.kind}
          persona={editor.row}
          tools={tools}
          isTaken={(name) => (isBuiltIn(name) && name !== editor.row?.name) || ownCommands.some((c) => c.name === name && c.id !== editor.row?.id)}
          onSaved={async (row) => {
            setEditor(null);
            await refreshPersonas();
            if (row.kind === 'command') type(`/${row.name} `);
            else applyPersona(toPersona(row));
          }}
          onDeleted={async () => {
            setEditor(null);
            if (editor.kind !== 'command') applyPersona(personas[0]);
            await refreshPersonas();
          }}
          onClose={() => setEditor(null)}
          onToast={onToast}
        />
      )}
    </>
  );
}

/** Shown while the server is busy but not writing the reply. */
function Pending({ run }: { run: Run }) {
  const label = run.doing || (run.thinking ? 'Thinking' : run.steps.length > 0 ? 'Working' : 'Waiting for the server');
  return (
    <Steps steps={run.steps}>
      <Status label={label} since={run.since} />
    </Steps>
  );
}

/** What an agent has done so far. */
function Steps({ steps, children }: { steps: string[]; children?: ReactNode }) {
  return (
    <div className="msg assistant pending" role="status">
      {steps.map((step, i) => <div key={i}><MessageText content={step} style="plain" /></div>)}
      {children}
    </div>
  );
}

function replyStats(m: PlainMessage) {
  const speed = m.tokens_per_sec != null ? `${m.tokens_per_sec.toFixed(1)} tokens/s` : '';
  // Without a count from the server the speed is an estimate.
  const parts = m.tokens == null ? [speed && `about ${speed}`] : [speed, `${m.tokens.toLocaleString()} tokens`];
  return [...parts, about(m.cost)].filter(Boolean).join(', ');
}

/** Explains the cost shown at the top. */
function costHint(spent: number, price: ModelPrice | null | undefined, tokens: number, model: string) {
  if (!price) return `LM Chat doesn't know what ${model || 'this model'} costs. Click to get the price list or type the price in.`;
  return [
    `Estimated cost of this chat: ${dollars(spent)}.`,
    `${model}: ${dollars(price.input)} in and ${dollars(price.output)} out per 1 million tokens.`,
    `Your next message sends about ${tokens.toLocaleString()} tokens, or ${dollars((tokens * price.input) / 1e6)}, plus the reply.`,
  ].join(' ');
}

/** Attached images, stored in the message text as markdown. */
const IMAGES = /!\[image \d+\]\(data:image\/[^)]+\)/g;

/** Message text for estimating tokens: an image costs about 1000, not its file size. */
const countable = (content: string) => content.replace(IMAGES, ' '.repeat(4000));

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

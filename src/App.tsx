import { ReactNode, useCallback, useEffect, useState } from 'react';
import ChatView from './components/ChatView';
import SettingsView from './components/SettingsView';
import TranslateView from './components/TranslateView';
import FirstStart from './components/FirstStart';
import LockScreen from './components/LockScreen';
import { ToastStack, useToasts } from './components/Toasts';
import { PriceFor } from './components/CostsCard';
import { CherryDialog } from './components/CherryImport';
import ErrorBoundary from './components/ErrorBoundary';
import {
  CherryFound,
  ConversationRow,
  Mode,
  PersonaRow,
  ProviderRow,
  Stage,
  ToolInfo,
  VaultStatus,
  addConversation,
  cherryLook,
  deleteConversation,
  getSetting,
  listConversations,
  listMessages,
  listPersonas,
  listProviders,
  listTools,
  onBackup,
  onSynced,
  onTray,
  patchConversation,
  setPlanModel,
  setSetting,
  setStage,
  takeUnsent,
  vaultSkip,
  vaultStatus,
} from './lib/api';
import { keepDraft, unpackDrafts } from './lib/drafts';
import { listCounts } from './lib/counts';
import { DEFAULT_LOCK_AFTER, LOCK_AFTER, lockApp, takePlace, useIdleLock } from './lib/lock';
import { AGENTS, ASSISTANTS, toPersona } from './lib/presets';
import { clearQueue, useQueues } from './lib/queue';
import { useRuns } from './lib/runs';
import { chatOf, useQueueSender } from './lib/send';

type View = Mode | 'translate' | 'settings';

const icon = (path: ReactNode) => (
  <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    {path}
  </svg>
);

const SECTIONS: { id: View; label: string; icon: ReactNode }[] = [
  { id: 'chat', label: 'Chat', icon: icon(<path d="M4 5h16v11H9l-5 4z" />) },
  { id: 'translate', label: 'Translate', icon: icon(<><path d="M3 6h10M8 4v2M11 6c-1 4-4 7-7 8M5.5 9c1 2.5 3.5 4.5 6 5" /><path d="m12 20 4-9 4 9M13.4 17h5.2" /></>) },
  { id: 'agent', label: 'Agents', icon: icon(<><path d="M5 19 15 9" /><path d="M17 3v4M15 5h4M7 5v3M5.5 6.5h3M19 12v3M17.5 13.5h3" /></>) },
  { id: 'settings', label: 'Settings', icon: icon(<><path d="M4 7h9M17 7h3M4 17h3M11 17h9" /><circle cx="15" cy="7" r="2" /><circle cx="9" cy="17" r="2" /></>) },
];

const LOCK_ICON = icon(<><rect x="5" y="11" width="14" height="9" rx="2" /><path d="M8 11V8a4 4 0 0 1 8 0v3" /></>);

const TEXT = {
  chat: {
    heading: 'Chats',
    title: 'New chat',
    none: 'No chats yet. Click + New to start one.',
    hint: 'Click + New to start a chat, or open Settings to add a provider.',
  },
  agent: {
    heading: 'Agents',
    title: 'New task',
    none: 'No tasks yet. Click + New to start one.',
    hint: 'Click + New to give an agent a task.',
  },
};

/** Where the user was before the app was locked, which loads the window again. */
interface Place {
  view: View;
  open: Record<Mode, number | null>;
}
const before: Place = takePlace() ?? { view: 'chat', open: { chat: null, agent: null } };

export default function App() {
  const [providers, setProviders] = useState<ProviderRow[]>([]);
  const [conversations, setConversations] = useState<ConversationRow[]>([]);
  const [personas, setPersonas] = useState<PersonaRow[]>([]);
  const [tools, setTools] = useState<ToolInfo[]>([]);
  const [open, setOpen] = useState(before.open);
  const [view, setView] = useState(before.view);
  const [translatorUsed, setTranslatorUsed] = useState(before.view === 'translate');
  const [priceFor, setPriceFor] = useState<PriceFor | null>(null);
  const [renaming, setRenaming] = useState<{ id: number; title: string } | null>(null);
  /** What Cherry Studio has, while the user is asked whether to import it. */
  const [cherry, setCherry] = useState<CherryFound | null>(null);
  /** What was picked in the system tray menu. It waits here until LM Chat is open. */
  const [picked, setPicked] = useState<'chat' | 'translate' | null>(null);
  /** The box to put the cursor in after that */
  const [typeIn, setTypeIn] = useState<'chat' | 'translate' | null>(null);
  const onTypeIn = useCallback(() => setTypeIn(null), []);
  /** Goes up after an import, so that lists are read again. */
  const [imports, setImports] = useState(0);
  // null until we know whether a passphrase is needed
  const [vault, setVault] = useState<VaultStatus | null>(null);
  const locked = vault && !vault.unlocked;
  const asking = !!vault?.ask;
  const [lockAfter, setLockAfter] = useState(DEFAULT_LOCK_AFTER);

  const { toasts, push, dismiss } = useToasts();
  const onToast = useCallback(
    (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => push(kind, text),
    [push]
  );
  const { runs, isBusy, messages, load: loadMessages, refresh: refreshMessages, start, stop, answer } = useRuns(onToast);
  const queues = useQueues();

  const load = useCallback(
    async <T,>(list: () => Promise<T>, set: (rows: T) => void) => {
      try {
        set(await list());
      } catch (e) {
        onToast('err', String(e));
      }
    },
    [onToast]
  );
  const refreshProviders = useCallback(() => load(listProviders, setProviders), [load]);
  const refreshConversations = useCallback(() => load(listConversations, setConversations), [load]);
  const refreshPersonas = useCallback(() => load(listPersonas, setPersonas), [load]);

  const refreshVault = useCallback(async () => {
    await load(vaultStatus, setVault);
    await refreshProviders(); // it also changes how their keys are protected
  }, [load, refreshProviders]);

  useEffect(() => {
    load(vaultStatus, setVault);
    load(listTools, setTools);
    load(() => getSetting(LOCK_AFTER), (saved) => setLockAfter(Number(saved ?? DEFAULT_LOCK_AFTER)));
  }, [load]);

  const lock = useCallback(
    (force: boolean) =>
      lockApp({ view, open } satisfies Place, force).catch((e) => {
        onToast('err', String(e));
        load(vaultStatus, setVault);
      }),
    [view, open, load, onToast]
  );
  const isWriting = Object.values(runs).some((r) => !r.approval) || Object.entries(queues).some(([id, queue]) => !queue.paused && !runs[Number(id)]);
  useIdleLock(vault?.enabled && vault.unlocked ? lockAfter : 0, isWriting, lock);

  useEffect(() => {
    if (locked !== false) return;
    refreshProviders();
    refreshConversations();
    refreshPersonas();
  }, [locked, refreshProviders, refreshConversations, refreshPersonas]);

  // Offer the import once. If looking fails, the user can still try it in Settings.
  useEffect(() => {
    if (locked !== false) return;
    getSetting('cherry_asked')
      .then(async (asked) => {
        const found = asked ? null : await cherryLook();
        if (found && found.chats + found.translations > 0) setCherry(found);
      })
      .catch(() => undefined);
  }, [locked]);
  const closeCherry = useCallback(() => {
    setCherry(null);
    setSetting('cherry_asked', '1').catch((e) => onToast('err', String(e)));
  }, [onToast]);
  const imported = useCallback(() => {
    setImports((n) => n + 1);
    refreshConversations();
    refreshPersonas();
    refreshProviders();
  }, [refreshConversations, refreshPersonas, refreshProviders]);

  useEffect(() => {
    const listeners = [
      onSynced(({ device, counts }) => {
        const news = listCounts(counts);
        if (!news) return;
        imported();
        onToast('ok', `Synced with ${device}: ${news}.`);
      }),
      onBackup(({ problem }) => problem && onToast('warn', `The automatic backup failed. ${problem}`)),
      onTray(setPicked),
    ];
    return () => listeners.forEach((l) => l.then((unlisten) => unlisten()));
  }, [imported, onToast]);

  // The open chat can have new messages. While a reply is being written it is read again after that.
  const openId = open[view === 'agent' ? 'agent' : 'chat'];
  useEffect(() => {
    if (imports > 0 && openId !== null && !runs[openId]) refreshMessages(openId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [imports]);

  const show = useCallback((id: View) => {
    setView(id);
    setPriceFor(null);
    if (id === 'translate') setTranslatorUsed(true);
  }, []);

  const create = useCallback(
    async (mode: Mode) => {
      const newest = (await listConversations()).find((c) => c.kind === mode);
      const id = await addConversation(TEXT[mode].title, (mode === 'agent' ? AGENTS : ASSISTANTS)[0].systemPrompt, mode);
      // Go on with the model that was used last. Agents can have two.
      if (newest) {
        const { provider_id: providerId, model, plan_provider_id: planProvider, plan_model: planModel } = newest;
        await patchConversation(id, { providerId, model });
        if (planProvider != null && planModel) await setPlanModel(id, planProvider, planModel);
      }
      return id;
    },
    []
  );

  useEffect(() => {
    if (locked !== false || asking || !picked) return;
    setPicked(null);
    if (picked === 'translate') {
      show('translate');
      setTypeIn('translate');
      return;
    }
    (async () => {
      try {
        // Use the newest chat if nothing was asked in it yet.
        const newest = (await listConversations()).find((c) => c.kind === 'chat');
        const isUnused = newest?.title === TEXT.chat.title && (await listMessages(newest.id)).length === 0;
        const id = isUnused ? newest.id : await create('chat');
        await refreshConversations();
        setOpen((o) => ({ ...o, chat: id }));
        show('chat');
        setTypeIn('chat');
      } catch (e) {
        onToast('err', String(e));
      }
    })();
  }, [locked, asking, picked, show, create, refreshConversations, onToast]);

  const change = (id: number, patch: Partial<ConversationRow>) =>
    setConversations((cs) => cs.map((c) => (c.id === id ? { ...c, ...patch } : c)));
  const changeStage = async (id: number, stage: Stage) => {
    await setStage(id, stage);
    change(id, { stage });
  };
  const ownCommands = personas.filter((p) => p.kind === 'command');
  const findChat = (id: number) => {
    const conversation = conversations.find((c) => c.id === id);
    if (!conversation) return undefined;
    const { kind } = conversation;
    const choices = [...(kind === 'agent' ? AGENTS : ASSISTANTS), ...personas.filter((p) => p.kind === kind).map(toPersona)];
    return chatOf(conversation, choices, ownCommands, tools, providers);
  };
  useQueueSender(queues, runs, isBusy, findChat, start, changeStage, onToast);

  if (locked === null) return <ToastStack toasts={toasts} onDismiss={dismiss} />;
  if (locked) {
    return (
      <LockScreen
        onUnlock={async (notice) => {
          await takeUnsent().then(unpackDrafts).catch((e) => onToast('err', String(e)));
          setVault({ enabled: true, unlocked: true, ask: false });
          if (notice) push('warn', notice, 0); // stays until dismissed
        }}
      />
    );
  }

  if (asking) {
    return (
      <FirstStart
        onEncrypted={refreshVault}
        onSkip={() => {
          setVault({ enabled: false, unlocked: true, ask: false });
          vaultSkip().catch((e) => onToast('err', String(e)));
        }}
      />
    );
  }

  const mode: Mode = view === 'agent' ? 'agent' : 'chat';
  const text = TEXT[mode];
  const listed = conversations.filter((c) => c.kind === mode);
  const active = listed.find((c) => c.id === open[mode]) ?? null;
  const chat = active && findChat(active.id);
  const select = (id: number | null) => setOpen((o) => ({ ...o, [mode]: id }));

  const createHere = async () => {
    try {
      const id = await create(mode);
      await refreshConversations();
      select(id);
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const rename = async () => {
    if (!renaming) return;
    const { id } = renaming;
    const title = renaming.title.trim();
    setRenaming(null);
    if (!title || title === conversations.find((c) => c.id === id)?.title) return;
    try {
      await patchConversation(id, { title });
      change(id, { title });
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const remove = async (c: ConversationRow) => {
    if (!confirm(`Delete "${c.title}"? Its messages will be removed.`)) return;
    try {
      await deleteConversation(c.id);
      setConversations((cs) => cs.filter((x) => x.id !== c.id));
      keepDraft(c.id, '');
      clearQueue(c.id);
      if (active?.id === c.id) select(null);
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const lockNow = () => {
    if (Object.keys(runs).length > 0 && !confirm('A reply is still being written. Lock anyway? It stops, and what is there so far is kept.')) return;
    lock(true);
  };

  return (
    <div className="app-shell">
      <nav className="rail">
        {SECTIONS.map((s) => (
          <button key={s.id} className={`${s.id} ${view === s.id ? 'active' : ''}`} aria-current={view === s.id} onClick={() => show(s.id)}>
            {s.icon}
            <span>{s.label}</span>
            {s.id === 'agent' && view !== 'agent' && Object.values(runs).some((r) => r.approval) && (
              <span className="waiting-dot" title="An agent is waiting for your approval" />
            )}
          </button>
        ))}
        {vault?.enabled && (
          <button title="Lock LM Chat until the passphrase is entered again" onClick={lockNow}>
            {LOCK_ICON}
            <span>Lock</span>
          </button>
        )}
      </nav>

      {(view === 'chat' || view === 'agent') && (
        <aside className="sidebar">
          <div className="sidebar-header">
            <span>{text.heading}</span>
            <button className="small primary" onClick={createHere}>+ New</button>
          </div>
          <div className="conv-list">
            {listed.length === 0 && <div style={{ color: 'var(--muted)', padding: 12, fontSize: 13 }}>{text.none}</div>}
            {listed.map((c) => (
              <div key={c.id} className={`conv-item ${active?.id === c.id ? 'active' : ''}`} onClick={() => select(c.id)}>
                {renaming?.id === c.id ? (
                  <input
                    type="text"
                    aria-label="New name"
                    value={renaming.title}
                    autoFocus
                    maxLength={200}
                    onFocus={(e) => e.target.select()}
                    onClick={(e) => e.stopPropagation()}
                    onChange={(e) => setRenaming({ id: c.id, title: e.target.value })}
                    onBlur={rename}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') rename();
                      if (e.key === 'Escape') setRenaming(null);
                    }}
                  />
                ) : (
                  <span className="title" title={`${c.title} (double-click to rename)`} onDoubleClick={() => setRenaming({ id: c.id, title: c.title })}>
                    {c.title}
                  </span>
                )}
                {runs[c.id] && active?.id !== c.id && (
                  <span
                    className={runs[c.id].approval ? 'waiting-dot' : 'pending-dot'}
                    title={runs[c.id].approval ? 'Waiting for your approval' : 'Working'}
                  />
                )}
                {!runs[c.id] && queues[c.id]?.paused && active?.id !== c.id && (
                  <span className="waiting-dot" title="Its queue is paused" />
                )}
                {renaming?.id !== c.id && (
                  <button
                    className="small rename"
                    onClick={(e) => { e.stopPropagation(); setRenaming({ id: c.id, title: c.title }); }}
                    title="Rename"
                    aria-label="Rename"
                  >
                    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinejoin="round" aria-hidden="true">
                      <path d="M4 20l1-4L16 5l3 3L8 19zM14 7l3 3" />
                    </svg>
                  </button>
                )}
                <button
                  className="small danger"
                  style={{ padding: '2px 6px', fontSize: 11 }}
                  onClick={(e) => { e.stopPropagation(); remove(c); }}
                  title="Delete"
                >
                  ✕
                </button>
              </div>
            ))}
          </div>
        </aside>
      )}

      {translatorUsed && (
        <ErrorBoundary name="Translate">
          <TranslateView hidden={view !== 'translate'} typeNow={typeIn === 'translate'} onTyping={onTypeIn} imports={imports} providers={providers} onToast={onToast} />
        </ErrorBoundary>
      )}

      {view !== 'translate' && (
        <main className="main">
          {view === 'settings' ? (
            <ErrorBoundary name="Settings" key="settings">
              <SettingsView
                providers={providers}
                refreshProviders={refreshProviders}
                priceFor={priceFor}
                onImported={imported}
                encrypted={!!vault?.enabled}
                onEncryption={refreshVault}
                lockAfter={lockAfter}
                onLockAfter={setLockAfter}
                onToast={onToast}
              />
            </ErrorBoundary>
          ) : chat ? (
            <ErrorBoundary name={text.heading} key={chat.conversation.id}>
              <ChatView
                chat={chat}
                messages={messages}
                run={runs[chat.conversation.id]}
                queue={queues[chat.conversation.id]}
                typeNow={typeIn === mode}
                onTyping={onTypeIn}
                onLoad={loadMessages}
                onStart={start}
                onStop={stop}
                onAnswer={answer}
                providers={providers}
                ownCommands={ownCommands}
                tools={tools}
                refreshPersonas={refreshPersonas}
                onChange={(patch) => change(chat.conversation.id, patch)}
                onStage={(stage) => changeStage(chat.conversation.id, stage)}
                onPrices={(providerId, model) => {
                  show('settings');
                  setPriceFor({ providerId, model });
                }}
                onToast={onToast}
              />
            </ErrorBoundary>
          ) : (
            <div className="empty-state">{text.hint}</div>
          )}
        </main>
      )}

      {cherry && <CherryDialog found={cherry} first onImported={imported} onClose={closeCherry} onToast={onToast} />}
      <ToastStack toasts={toasts} onDismiss={dismiss} />
    </div>
  );
}

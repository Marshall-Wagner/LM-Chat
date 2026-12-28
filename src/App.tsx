import { ReactNode, useCallback, useEffect, useState } from 'react';
import ChatView from './components/ChatView';
import SettingsView from './components/SettingsView';
import TranslateView from './components/TranslateView';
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
  ToolInfo,
  addConversation,
  cherryLook,
  deleteConversation,
  getSetting,
  listConversations,
  listPersonas,
  listProviders,
  listTools,
  patchConversation,
  setPlanModel,
  setSetting,
  vault_status,
} from './lib/api';
import { AGENTS, ASSISTANTS, toPersona } from './lib/presets';
import { useRuns } from './lib/runs';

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

export default function App() {
  const [providers, setProviders] = useState<ProviderRow[]>([]);
  const [conversations, setConversations] = useState<ConversationRow[]>([]);
  const [personas, setPersonas] = useState<PersonaRow[]>([]);
  const [tools, setTools] = useState<ToolInfo[]>([]);
  const [open, setOpen] = useState<Record<Mode, number | null>>({ chat: null, agent: null });
  const [view, setView] = useState<View>('chat');
  const [translatorUsed, setTranslatorUsed] = useState(false);
  const [priceFor, setPriceFor] = useState<PriceFor | null>(null);
  const [renaming, setRenaming] = useState<{ id: number; title: string } | null>(null);
  /** What Cherry Studio has, while the user is asked whether to import it. */
  const [cherry, setCherry] = useState<CherryFound | null>(null);
  /** Goes up after an import, so that lists are read again. */
  const [imports, setImports] = useState(0);
  // null until we know whether a passphrase is needed
  const [locked, setLocked] = useState<boolean | null>(null);

  const { toasts, push, dismiss } = useToasts();
  const onToast = useCallback(
    (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => push(kind, text),
    [push]
  );
  const { runs, messages, load: loadMessages, start, answer } = useRuns(onToast);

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

  useEffect(() => {
    load(vault_status, (s) => setLocked(s.enabled && !s.unlocked));
    load(listTools, setTools);
  }, [load]);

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
  }, [refreshConversations]);

  if (locked === null) return <ToastStack toasts={toasts} onDismiss={dismiss} />;
  if (locked) {
    return (
      <LockScreen
        onUnlock={(notice) => {
          setLocked(false);
          if (notice) push('warn', notice, 0); // stays until dismissed
        }}
      />
    );
  }

  const mode: Mode = view === 'agent' ? 'agent' : 'chat';
  const text = TEXT[mode];
  const builtIn = mode === 'agent' ? AGENTS : ASSISTANTS;
  const listed = conversations.filter((c) => c.kind === mode);
  const active = listed.find((c) => c.id === open[mode]) ?? null;
  const select = (id: number | null) => setOpen((o) => ({ ...o, [mode]: id }));

  const show = (id: View) => {
    setView(id);
    setPriceFor(null);
    if (id === 'translate') setTranslatorUsed(true);
  };

  const create = async () => {
    try {
      const id = await addConversation(text.title, builtIn[0].systemPrompt, mode);
      // Agents can use two models, so take over those of the newest task.
      const { provider_id: providerId, model, plan_provider_id: planProvider, plan_model: planModel } = listed[0] ?? {};
      if (mode === 'agent' && listed[0]) {
        await patchConversation(id, { providerId, model });
        if (planProvider != null && planModel) await setPlanModel(id, planProvider, planModel);
      }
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
      setConversations((cs) => cs.map((c) => (c.id === id ? { ...c, title } : c)));
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const remove = async (c: ConversationRow) => {
    if (!confirm(`Delete "${c.title}"? Its messages will be removed.`)) return;
    try {
      await deleteConversation(c.id);
      setConversations((cs) => cs.filter((x) => x.id !== c.id));
      if (active?.id === c.id) select(null);
    } catch (e) {
      onToast('err', String(e));
    }
  };

  return (
    <div className="app-shell">
      <nav className="rail">
        {SECTIONS.map((s) => (
          <button key={s.id} className={view === s.id ? 'active' : ''} aria-current={view === s.id} onClick={() => show(s.id)}>
            {s.icon}
            <span>{s.label}</span>
            {s.id === 'agent' && view !== 'agent' && Object.values(runs).some((r) => r.approval) && (
              <span className="waiting-dot" title="An agent is waiting for your approval" />
            )}
          </button>
        ))}
      </nav>

      {(view === 'chat' || view === 'agent') && (
        <aside className="sidebar">
          <div className="sidebar-header">
            <span>{text.heading}</span>
            <button className="small primary" onClick={create}>+ New</button>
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
          <TranslateView hidden={view !== 'translate'} imports={imports} providers={providers} onToast={onToast} />
        </ErrorBoundary>
      )}

      {view !== 'translate' && (
        <main className="main">
          {view === 'settings' ? (
            <ErrorBoundary name="Settings" key="settings">
              <SettingsView providers={providers} refreshProviders={refreshProviders} priceFor={priceFor} onImported={imported} onToast={onToast} />
            </ErrorBoundary>
          ) : active ? (
            <ErrorBoundary name={text.heading} key={active.id}>
              <ChatView
                mode={mode}
                conversation={active}
                messages={messages}
                run={runs[active.id]}
                onLoad={loadMessages}
                onStart={start}
                onAnswer={answer}
                providers={providers}
                personas={[...builtIn, ...personas.filter((p) => p.kind === mode).map(toPersona)]}
                commands={personas.filter((p) => p.kind === 'command')}
                tools={tools}
                refreshPersonas={refreshPersonas}
                onChange={(patch) => setConversations((cs) => cs.map((c) => (c.id === active.id ? { ...c, ...patch } : c)))}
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

import { useCallback, useEffect, useState } from 'react';
import ChatView from './components/ChatView';
import SettingsView from './components/SettingsView';
import LockScreen from './components/LockScreen';
import { ToastStack, useToasts } from './components/Toasts';
import ErrorBoundary from './components/ErrorBoundary';
import { ConversationRow, ProviderRow, addConversation, deleteConversation, listConversations, listProviders, vault_status } from './lib/api';

type View = 'chat' | 'settings';

export default function App() {
  const [providers, setProviders] = useState<ProviderRow[]>([]);
  const [conversations, setConversations] = useState<ConversationRow[]>([]);
  const [activeId, setActiveId] = useState<number | null>(null);
  const [view, setView] = useState<View>('chat');
  const [vaultEnabled, setVaultEnabled] = useState(false);
  const [unlocked, setUnlocked] = useState(true);

  const { toasts, push, dismiss } = useToasts();
  const onToast = useCallback(
    (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => push(kind, text),
    [push]
  );

  const refreshProviders = useCallback(async () => {
    try {
      setProviders(await listProviders());
    } catch (e) {
      onToast('err', String(e));
    }
  }, []);

  const refreshConversations = useCallback(async () => {
    try {
      setConversations(await listConversations());
    } catch (e) {
      onToast('err', String(e));
    }
  }, []);

  useEffect(() => {
    vault_status().then((s) => {
      setVaultEnabled(s.enabled);
      setUnlocked(!s.enabled || s.unlocked);
    });
    refreshProviders();
    refreshConversations();
  }, [refreshProviders, refreshConversations]);

  const newChat = async () => {
    try {
      const id = await addConversation('New chat', '');
      await refreshConversations();
      setActiveId(id);
      setView('chat');
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const removeChat = async (c: ConversationRow) => {
    if (!confirm(`Delete "${c.title}"? Its encrypted messages will be removed.`)) return;
    try {
      await deleteConversation(c.id);
      setConversations((cs) => cs.filter((x) => x.id !== c.id));
      if (activeId === c.id) setActiveId(null);
    } catch (e) {
      onToast('err', String(e));
    }
  };

  const active = conversations.find((c) => c.id === activeId) ?? null;

  if (vaultEnabled && !unlocked) {
    return <LockScreen onUnlock={() => setUnlocked(true)} />;
  }

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="sidebar-header">
          <span>🤖 LM Chat</span>
          <button className="small primary" onClick={newChat} title="New chat">+ New</button>
        </div>

        <div className="conv-list">
          {conversations.length === 0 && (
            <div style={{ color: 'var(--muted)', padding: 12, fontSize: 13 }}>
              No chats yet. Click “+ New” to start one.
            </div>
          )}
          {conversations.map((c) => (
            <div
              key={c.id}
              className={`conv-item ${activeId === c.id && view === 'chat' ? 'active' : ''}`}
              onClick={() => { setActiveId(c.id); setView('chat'); }}
            >
              <span className="title">{c.title}</span>
              <button
                className="small danger"
                style={{ padding: '2px 6px', fontSize: 11 }}
                onClick={(e) => { e.stopPropagation(); removeChat(c); }}
                title="Delete chat"
              >
                ✕
              </button>
            </div>
          ))}
        </div>

        <div className="sidebar-footer">
          <button
            style={{ flex: 1, ...(view === 'settings' ? { borderColor: 'var(--accent)' } : {}) }}
            onClick={() => setView(view === 'settings' ? 'chat' : 'settings')}
          >
            ⚙️ Settings
          </button>
        </div>
      </aside>

      <main className="main">
        {view === 'settings' || !active ? (
          view === 'settings' ? (
            <ErrorBoundary name="Settings">
              <SettingsView onToast={onToast} />
            </ErrorBoundary>
          ) : (
            <div className="empty-state">
              <div style={{ fontSize: 40 }}>🔐</div>
              <div><strong>LM Chat</strong> — private, encrypted AI chats with LM Studio &amp; friends.</div>
              <div style={{ fontSize: 13 }}>Click “+ New” to start a chat, or open Settings to add a provider.</div>
            </div>
          )
        ) : (
          <ErrorBoundary name="Chat" key={active.id}>
            <ChatView conversation={active} providers={providers} onToast={onToast} />
          </ErrorBoundary>
        )}
      </main>

      <ToastStack toasts={toasts} onDismiss={dismiss} />
    </div>
  );
}
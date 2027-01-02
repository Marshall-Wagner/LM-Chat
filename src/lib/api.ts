import { invoke } from '@tauri-apps/api/core';
import { listen, UnlistenFn } from '@tauri-apps/api/event';

// Types

export interface ProviderRow {
  id: number;
  name: string;
  base_url: string;
  kind: string;
  /** How the saved API key is protected */
  key: 'none' | 'plain' | 'system' | 'passphrase';
  /** Others could read along on the way to this server. */
  exposed: boolean;
}

export type Mode = 'chat' | 'agent';

export interface ConversationRow {
  id: number;
  title: string;
  system_prompt: string;
  provider_id: number | null;
  model: string | null;
  temperature: number;
  created_at: number;
  kind: Mode;
  /** Id of the assistant or agent in use; null means the first built-in one. */
  persona: string | null;
  /** Folder the agent may work in. */
  folder: string | null;
  approval: ApprovalMode;
  stage: Stage;
  /** Used for planning instead of the ones above; null until the user picks one. */
  plan_provider_id: number | null;
  plan_model: string | null;
}

/** Whether an agent only looks and writes a plan, or does things. */
export type Stage = 'plan' | 'act';

/**
 * Which steps of an agent need approval: all of them, or only those not known to be safe.
 * Git commands count as not safe, except with `auto_git` those that only look.
 */
export type ApprovalMode = 'ask' | 'auto' | 'auto_git';

/** An assistant, agent or slash command made by the user. */
export interface PersonaRow {
  id: number;
  kind: Mode | 'command';
  name: string;
  system_prompt: string;
  tools: string[];
}

export interface ToolInfo {
  name: string;
  label: string;
  /** Works with files or commands, not images. */
  needs_folder: boolean;
}

/** Something an agent may only do if the user agrees. */
export interface Approval {
  id: number;
  /** `switch` lets the fallback model take over. */
  kind: 'command' | 'change' | 'read' | 'switch';
  title: string;
  removed: string;
  /** The command, or the new lines. */
  added: string;
  /** What to know before deciding. */
  notes: string[];
}

export interface PlainMessage {
  id: number;
  conversation_id: number;
  role: string;
  content: string;
  created_at: number;
  /** Replies only: length and speed, if known. */
  tokens?: number | null;
  tokens_per_sec?: number | null;
  /** Estimate in US dollars, if the price was known. */
  cost?: number | null;
  /** Set if it is an agent's plan. */
  stage?: 'plan' | null;
}

export interface ModelInfo {
  id: string;
  context_length?: number | null;
  /** null if the server does not say */
  vision?: boolean | null;
}

export interface ChatChunkEvent {
  conversation_id: number;
  delta: string;
}

export interface FallbackEvent {
  conversation_id: number;
  from: string;
  error: string;
}

// Providers

export const listProviders = () => invoke<ProviderRow[]>('list_providers');

export const addProvider = (name: string, baseUrl: string, apiKey: string, kind: string) =>
  invoke<number>('add_provider', { name, baseUrl, apiKey, kind });

export const updateProvider = (id: number, name: string, baseUrl: string, apiKey: string, kind: string) =>
  invoke<void>('update_provider', { id, name, baseUrl, apiKey, kind });

export const deleteProvider = (id: number) => invoke<void>('delete_provider', { id });

export const providerApiKey = (id: number) => invoke<string>('provider_api_key', { id });

/** Whether others could read along on the way to an address. */
export const isExposed = (baseUrl: string) => invoke<boolean>('is_exposed', { baseUrl });

export const testConnection = (baseUrl: string, apiKey: string) =>
  invoke<number>('test_connection', { baseUrl, apiKey });

export const fetchModels = (baseUrl: string, apiKey: string) =>
  invoke<ModelInfo[]>('fetch_models', { baseUrl, apiKey });

// Prices

/** US dollars per million tokens. */
export interface Price {
  input: number;
  output: number;
  /** For input the server still had from the request before. */
  cached?: number | null;
}

/** With where the price is from: typed in by the user, a server at home (free), or the public list. */
export type ModelPrice = Price & { source: 'own' | 'local' | 'list' };

export interface PriceListInfo {
  /** 0 if it was never downloaded. */
  fetched_at: number;
  models: number;
}

export const priceListInfo = () => invoke<PriceListInfo>('price_list_info');

/** Downloads the current list from models.dev. */
export const refreshPriceList = () => invoke<PriceListInfo>('refresh_price_list');

/** null if the price is not known. */
export const modelPrice = (providerId: number, model: string) =>
  invoke<ModelPrice | null>('model_price', { providerId, model });

/** null goes back to the price from the list. */
export const setModelPrice = (providerId: number, model: string, price: Price | null) =>
  invoke<void>('set_model_price', { providerId, model, price });

/** Estimated spending this month, and in total. */
export const spending = () => invoke<[number, number]>('spending');

// Conversations

export const listConversations = () => invoke<ConversationRow[]>('list_conversations');

export const addConversation = (title: string, systemPrompt: string, kind: Mode) =>
  invoke<number>('add_conversation', { title, systemPrompt, kind });

/** Changes only the fields that are given. */
export const patchConversation = (
  id: number,
  patch: {
    title?: string | null;
    systemPrompt?: string | null;
    providerId?: number | null;
    model?: string | null;
    temperature?: number | null;
    persona?: string | null;
  }
) =>
  invoke<void>('patch_conversation', {
    id,
    title: patch.title ?? null,
    systemPrompt: patch.systemPrompt ?? null,
    providerId: patch.providerId ?? null,
    model: patch.model ?? null,
    temperature: patch.temperature ?? null,
    persona: patch.persona ?? null,
  });

/** Lets the user pick the folder an agent may work in. Resolves to null if they cancel. */
export const chooseFolder = (id: number) => invoke<string | null>('choose_folder', { id });

export const setApproval = (id: number, approval: ApprovalMode) => invoke<void>('set_approval', { id, approval });

export const setStage = (id: number, stage: Stage) => invoke<void>('set_stage', { id, stage });

/** The model an agent plans with. It acts with the usual one. */
export const setPlanModel = (id: number, providerId: number, model: string) =>
  invoke<void>('set_plan_model', { id, providerId, model });

export const deleteConversation = (id: number) => invoke<void>('delete_conversation', { id });

// Assistants and agents

export const listPersonas = () => invoke<PersonaRow[]>('list_personas');

/** Without an id this adds a new one. Resolves to the id. */
export const savePersona = (p: Omit<PersonaRow, 'id'> & { id: number | null }) =>
  invoke<number>('save_persona', { id: p.id, kind: p.kind, name: p.name, systemPrompt: p.system_prompt, tools: p.tools });

export const deletePersona = (id: number) => invoke<void>('delete_persona', { id });

export const listTools = () => invoke<ToolInfo[]>('list_tools');

/** Saves to the Pictures folder. Resolves to the path. */
export const saveImage = (dataUrl: string) => invoke<string>('save_image', { dataUrl });

/** Opens a web address in the user's browser. */
export const openLink = (address: string) => invoke<void>('open_link', { address });

// Messages

export const listMessages = (conversationId: number) =>
  invoke<PlainMessage[]>('list_messages', { conversationId });

// Import from Cherry Studio

export interface CherryFound {
  /** Its database file */
  path: string;
  chats: number;
  translations: number;
  /** Imported earlier */
  before: number;
  /** Chats that can't be read */
  unreadable: number;
}

/** Without a path it looks where Cherry Studio usually keeps its data. null if there is nothing. */
export const cherryLook = (path?: string) => invoke<CherryFound | null>('cherry_look', { path });

/** null if the user cancels. */
export const cherryChoose = () => invoke<string | null>('cherry_choose');

export const cherryImport = (path: string, chats: boolean, translations: boolean) =>
  invoke<{ chats: number; translations: number }>('cherry_import', { path, chats, translations });

export const onImportProgress = (cb: (e: { done: number; total: number }) => void): Promise<UnlistenFn> =>
  listen<{ done: number; total: number }>('import-progress', (e) => cb(e.payload));

// Settings

export const getSetting = (key: string) => invoke<string | null>('get_setting', { key });

export const setSetting = (key: string, value: string) =>
  invoke<void>('set_setting', { key, value });

// The window, on Windows

/** A color such as "#1b2a4e", "windows", or nothing for the color of LM Chat */
export const titleBarSet = (color: string) => invoke<void>('title_bar_set', { color });

// The icon next to the clock, on Windows

export const traySetOn = (on: boolean) => invoke<void>('tray_set_on', { on });
/** When something was picked in its menu that the window has to do */
export const onTray = (cb: (place: 'chat' | 'translate') => void): Promise<UnlistenFn> =>
  listen<'chat' | 'translate'>('tray', (ev) => cb(ev.payload));

export interface ChatRequestPayload {
  providerId: number;
  model: string;
  conversationId: number;
  systemPrompt: string;
  temperature: number;
  messages: [string, string][];
  seeImages: boolean;
  /** Agents only: names of the tools it may use. */
  tools?: string[];
  contextSize?: number;
  /** Agents only: `look` changes nothing, like `plan`, but without making a plan. */
  stage?: Stage | 'look';
  /** What to store as the user's message, if it was a command such as /review. */
  typed?: string;
}

export const chatSend = (req: ChatRequestPayload) => invoke<void>('chat_send', { req });

export const agentSend = (req: ChatRequestPayload) => invoke<void>('agent_send', { req });

/** Stops the reply being written in a chat. What is there already is kept. */
export const stopReply = (conversationId: number) => invoke<void>('stop_reply', { conversationId });

export const stopAllReplies = () => invoke<void>('stop_all_replies');

/** `all` also allows the other steps of this kind in the same reply. */
export const answerApproval = (conversationId: number, id: number, answer: 'once' | 'all' | 'no') =>
  invoke<void>('answer_approval', { conversationId, id, answer });

// Translation

/** Stands in for a conversation id in events and in `stopReply`. */
export const TRANSLATION = 0;

export interface TranslationRow {
  id: number;
  /** Empty if the model had to detect it. */
  source_lang: string;
  target_lang: string;
  source: string;
  result: string;
  created_at: number;
}

export interface Translated {
  text: string;
  tokens_per_sec: number | null;
  cost: number | null;
  /** The new history entry; null if the translation is not complete. */
  saved: TranslationRow | null;
  /** Why only the beginning of a long text is there */
  problem: string | null;
}

export const translate = (req: { providerId: number; model: string; prompt: string; from: string; to: string; text: string; contextSize: number }) =>
  invoke<Translated>('translate', { req });

/** Long texts are translated in parts. `done` is the translation of the ones before. */
export const onTranslationPart = (cb: (e: { part: number; parts: number; done: string }) => void): Promise<UnlistenFn> =>
  listen<{ part: number; parts: number; done: string }>('translation-part', (ev) => cb(ev.payload));

/** Newest first. */
export const listTranslations = () => invoke<TranslationRow[]>('list_translations');

/** null deletes all of them. */
export const deleteTranslation = (id: number | null) => invoke<void>('delete_translation', { id });

/** The user's own translator prompt, or null if they use the built-in one. */
export const translatorPrompt = () => invoke<string | null>('translator_prompt');

export const setTranslatorPrompt = (prompt: string | null) => invoke<void>('set_translator_prompt', { prompt });

// Context size

export const detectContextSize = (model: string, providerMetadata?: number | null) =>
  invoke<number>('detect_context_size', { model, providerMetadata: providerMetadata ?? null });

/** The context size the user typed in for a model. 0 goes back to detecting it. */
export const setContextOverride = (model: string, tokens: number) =>
  invoke<void>('set_context_override', { model, tokens });

export const trimMessages = (messages: string[], budgetTokens: number, reserveForReply: number) =>
  invoke<number[]>('trim_messages', { messages, budgetTokens, reserveForReply });

// Events

export function onChatChunk(cb: (e: ChatChunkEvent) => void): Promise<UnlistenFn> {
  return listen<ChatChunkEvent>('chat-chunk', (ev) => cb(ev.payload));
}

/** Fires once when the model starts reasoning before it answers. */
export function onThinking(cb: (e: { conversation_id: number }) => void): Promise<UnlistenFn> {
  return listen<{ conversation_id: number }>('chat-thinking', (ev) => cb(ev.payload));
}

/** Fires each time an agent finishes using a tool. */
export function onAgentStep(cb: (e: { conversation_id: number; label: string }) => void): Promise<UnlistenFn> {
  return listen<{ conversation_id: number; label: string }>('agent-step', (ev) => cb(ev.payload));
}

/** Fires when an agent starts something that can take a while. */
export function onAgentDoing(cb: (e: { conversation_id: number; label: string }) => void): Promise<UnlistenFn> {
  return listen<{ conversation_id: number; label: string }>('agent-doing', (ev) => cb(ev.payload));
}

interface ApprovalEvent {
  conversation_id: number;
  id: number;
  question: Omit<Approval, 'id'>;
}

/** Fires when an agent needs the user's permission. It waits for `answerApproval`. */
export function onAgentApproval(cb: (e: ApprovalEvent) => void): Promise<UnlistenFn> {
  return listen<ApprovalEvent>('agent-approval', (ev) => cb(ev.payload));
}

export function onFallback(cb: (e: FallbackEvent) => void): Promise<UnlistenFn> {
  return listen<FallbackEvent>('chat-fallback', (ev) => cb(ev.payload));
}

// Vault

export interface VaultStatus {
  enabled: boolean;
  unlocked: boolean;
  /** A new user still has to decide whether to use a passphrase. */
  ask: boolean;
}

export const vaultStatus = () => invoke<VaultStatus>('vault_status');

/** The new user doesn't want a passphrase for now. */
export const vaultSkip = () => invoke<void>('vault_skip');

export const vaultSetup = (passphrase: string) => invoke<void>('vault_setup', { passphrase });

/** Resolves to a notice to show the user, or null. */
export const vaultUnlock = (passphrase: string) => invoke<string | null>('vault_unlock', { passphrase });

/** Without `force` it does nothing and resolves to false while a reply is being written. */
export const vaultLock = (unsent: string, force: boolean) => invoke<boolean>('vault_lock', { unsent, force });

/** What was given to `vaultLock`, once. Empty if there is nothing. */
export const takeUnsent = () => invoke<string>('take_unsent');

export const vaultChange = (oldPassphrase: string, newPassphrase: string) =>
  invoke<void>('vault_change', { oldPassphrase, newPassphrase });

export const vaultDisable = (passphrase: string) => invoke<void>('vault_disable', { passphrase });

// Backups

/** What was new, or what is in a backup */
export interface Counts {
  chats: number;
  messages: number;
  translations: number;
  personas: number;
  servers: number;
  deleted: number;
  /** Could not be decrypted and was left out */
  unreadable: number;
}

export interface BackupStatus {
  /** Whether there is a code */
  ready: boolean;
  auto: boolean;
  folder: string | null;
  last: number | null;
  /** Why the last automatic one failed */
  problem: string | null;
}

export interface BackupSummary {
  created_at: number;
  device: string;
  counts: Counts;
}

export const backupStatus = () => invoke<BackupStatus>('backup_status');
/** Only counts once it is saved. */
export const backupNewCode = () => invoke<string>('backup_new_code');
export const backupSaveCode = (code: string) => invoke<void>('backup_save_code', { code });
export const backupCode = () => invoke<string | null>('backup_code');
/** False if the user cancels. */
export const backupChooseFolder = () => invoke<boolean>('backup_choose_folder');
/** Turning them on makes the first one. */
export const backupSetAuto = (on: boolean) => invoke<boolean>('backup_set_auto', { on });
export const backupNow = () => invoke<boolean>('backup_now');
/** Null if the user cancels. */
export const backupExport = () => invoke<{ path: string; counts: Counts } | null>('backup_export');
export const backupChooseFile = () => invoke<string | null>('backup_choose_file');
/** Null if the code of this computer doesn't fit and the user has to enter another one. */
export const backupLook = (path: string, code?: string) => invoke<BackupSummary | null>('backup_look', { path, code });
export const backupImport = (path: string, code?: string) => invoke<Counts>('backup_import', { path, code });
/** After an automatic backup, or when one failed */
export const onBackup = (cb: (e: { problem?: string }) => void): Promise<UnlistenFn> =>
  listen<{ problem?: string }>('backup', (ev) => cb(ev.payload));

// Syncing with the Android app

export interface SyncStatus {
  on: boolean;
  /** Whether API keys are synced as well */
  keys: boolean;
  phones: { id: string; name: string; last: number | null }[];
}

export interface PairingCode {
  /** To type */
  code: string;
  /** To scan: the dark squares as an SVG path, and how many there are in a row */
  path: string;
  size: number;
  minutes: number;
}

export const syncStatus = () => invoke<SyncStatus>('sync_status');
export const syncSetOn = (on: boolean) => invoke<void>('sync_set_on', { on });
export const syncSetKeys = (on: boolean) => invoke<void>('sync_set_keys', { on });
export const syncPair = () => invoke<PairingCode>('sync_pair');
export const syncStopPairing = () => invoke<void>('sync_stop_pairing');
export const syncForget = (id: string) => invoke<void>('sync_forget', { id });
export const onPaired = (cb: (e: { device: string }) => void): Promise<UnlistenFn> =>
  listen<{ device: string }>('paired', (ev) => cb(ev.payload));
export const onSynced = (cb: (e: { device: string; counts: Counts }) => void): Promise<UnlistenFn> =>
  listen<{ device: string; counts: Counts }>('synced', (ev) => cb(ev.payload));

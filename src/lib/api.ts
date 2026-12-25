import { invoke } from '@tauri-apps/api/core';
import { listen, UnlistenFn } from '@tauri-apps/api/event';

// ---- types ----

export interface ProviderRow {
  id: number;
  name: string;
  base_url: string;
  api_key_enc: string;
  kind: string;
}

export interface ConversationRow {
  id: number;
  title: string;
  system_prompt_enc: string;
  provider_id: number | null;
  model: string | null;
  temperature: number;
  created_at: number;
}

export interface PlainMessage {
  id: number;
  conversation_id: number;
  role: string;
  content: string;
  created_at: number;
}

export interface ModelInfo {
  id: string;
  context_length?: number | null;
}

export interface ChatChunkEvent {
  conversation_id: number;
  delta: string;
  done: boolean;
}

export interface FallbackEvent {
  conversation_id: number;
  from: string;
  error: string;
}

// ---- provider commands ----

export const listProviders = () => invoke<ProviderRow[]>('list_providers');

export const addProvider = (name: string, baseUrl: string, apiKey: string, kind: string) =>
  invoke<number>('add_provider', { name, baseUrl, apiKey, kind });

export const updateProvider = (id: number, name: string, baseUrl: string, apiKey: string, kind: string) =>
  invoke<void>('update_provider', { id, name, baseUrl, apiKey, kind });

export const deleteProvider = (id: number) => invoke<void>('delete_provider', { id });

export const providerApiKey = (id: number) => invoke<string>('provider_api_key', { id });

export const testConnection = (baseUrl: string, apiKey: string) =>
  invoke<number>('test_connection', { baseUrl, apiKey });

export const fetchModels = (baseUrl: string, apiKey: string) =>
  invoke<ModelInfo[]>('fetch_models', { baseUrl, apiKey });

// ---- conversation commands ----

export const listConversations = () => invoke<ConversationRow[]>('list_conversations');

export const addConversation = (title: string, systemPrompt: string) =>
  invoke<number>('add_conversation', { title, systemPrompt });

export const updateConversation = (
  id: number,
  title: string,
  systemPrompt: string,
  providerId?: number | null,
  model?: string | null,
  temperature?: number
) =>
  invoke<void>('update_conversation', {
    id,
    title,
    systemPrompt,
    providerId: providerId ?? null,
    model: model ?? null,
    temperature: temperature ?? 0.7,
  });

/** Patch selected conversation fields without touching the rest. */
export const patchConversation = (
  id: number,
  patch: {
    title?: string | null;
    systemPrompt?: string | null;
    providerId?: number | null;
    model?: string | null;
    temperature?: number | null;
  }
) =>
  invoke<void>('patch_conversation', {
    id,
    title: patch.title ?? null,
    systemPrompt: patch.systemPrompt ?? null,
    providerId: patch.providerId ?? null,
    model: patch.model ?? null,
    temperature: patch.temperature ?? null,
  });

export const deleteConversation = (id: number) => invoke<void>('delete_conversation', { id });

// ---- message commands ----

export const listMessages = (conversationId: number) =>
  invoke<PlainMessage[]>('list_messages', { conversationId });

export const addMessage = (conversationId: number, role: string, content: string) =>
  invoke<number>('add_message', { conversationId, role, content });

// ---- settings commands ----

export const getSetting = (key: string) => invoke<string | null>('get_setting', { key });

export const setSetting = (key: string, value: string) =>
  invoke<void>('set_setting', { key, value });

// ---- chat command ----

export interface ChatRequestPayload {
  providerId: number;
  model: string;
  conversationId: number;
  systemPrompt: string;
  temperature: number;
  messages: [string, string][];
}

export const chatSend = (req: ChatRequestPayload) => invoke<string>('chat_send', { req });

// ---- agent tools ----

export const runImageTool = (name: string, args: Record<string, unknown>, imageB64: string) =>
  invoke<string>('run_image_tool', { name, args, imageB64 });

export const getToolSchemas = () => invoke<unknown[]>('get_tool_schemas');

// ---- context helpers ----

export const detectContextSize = (model: string, providerMetadata?: number | null) =>
  invoke<number>('detect_context_size', { model, providerMetadata: providerMetadata ?? null });

/** Manual per-model context override; pass 0 to clear it. */
export const setContextOverride = (model: string, tokens: number) =>
  invoke<void>('set_context_override', { model, tokens });

export const trimMessages = (messages: string[], budgetTokens: number, reserveForReply: number) =>
  invoke<number[]>('trim_messages', { messages, budgetTokens, reserveForReply });

// ---- event listeners ----

export function onChatChunk(cb: (e: ChatChunkEvent) => void): Promise<UnlistenFn> {
  return listen<ChatChunkEvent>('chat-chunk', (ev) => cb(ev.payload));
}

export function onFallback(cb: (e: FallbackEvent) => void): Promise<UnlistenFn> {
  return listen<FallbackEvent>('chat-fallback', (ev) => cb(ev.payload));
}

// ---- vault commands ----

export interface VaultStatus {
  enabled: boolean;
  unlocked: boolean;
}

export async function vault_status(): Promise<VaultStatus> {
  return invoke('vault_status');
}

export async function vault_setup(passphrase: string): Promise<void> {
  await invoke('vault_setup', { passphrase });
}

export async function vault_unlock(passphrase: string): Promise<void> {
  await invoke('vault_unlock', { passphrase });
}

export async function vault_change(oldPassphrase: string, newPassphrase: string): Promise<void> {
  await invoke('vault_change', { oldPassphrase, newPassphrase });
}

export async function vault_disable(passphrase: string): Promise<void> {
  await invoke('vault_disable', { passphrase });
}
import { useEffect, useRef } from 'react';
import { ConversationRow, ModelInfo, PersonaRow, PlainMessage, ProviderRow, Stage, ToolInfo, agentSend, chatSend, listMessages, trimMessages } from './api';
import { Command, commandsFor, isBuiltIn, parseCommand } from './commands';
import { DEFAULT_CONTEXT, DEFAULT_TEMPERATURE, estimateTokens } from './defaults';
import { chosenPages, writeDocuments } from './documents';
import type { Draft } from './drafts';
import { contextOf, listModels, pickModel } from './models';
import { Persona } from './presets';
import { Queue, clearQueue, nextIn, putBack, setPaused, takeFromQueue } from './queue';

type Toast = (kind: 'info' | 'ok' | 'warn' | 'err', text: string) => void;
type Start = (id: number, request: string, before: number, send: () => Promise<void>) => Promise<boolean>;

/** A conversation and what follows from its settings. */
export type Chat = ReturnType<typeof chatOf>;

/** `personas` are those for this kind of chat, the default one first. */
export function chatOf(conversation: ConversationRow, personas: Persona[], own: PersonaRow[], tools: ToolInfo[], providers: ProviderRow[]) {
  const isAgent = conversation.kind === 'agent';
  // A deleted assistant leaves its id behind; the chat keeps its prompt.
  const persona = personas.find((p) => p.id === conversation.persona) ?? personas[0];
  const allowedTools = persona.tools ?? tools.filter((t) => !t.needs_folder).map((t) => t.name);
  const editsImages = isAgent && tools.some((t) => !t.needs_folder && allowedTools.includes(t.name));
  const usesFolder = isAgent && tools.some((t) => t.needs_folder && allowedTools.includes(t.name));

  // Agents that work with files plan and act, each with a model of its own.
  const stage: Stage = usesFolder ? conversation.stage : 'act';
  const provided = (id: number | null) => providers.find((p) => p.id === id); // it may have been deleted
  const act = { provider: provided(conversation.provider_id) ?? providers[0], model: conversation.model ?? '' };
  const planProvider = provided(conversation.plan_provider_id);
  // Until the user picks a model for planning, both use the same one.
  const plan = planProvider ? { provider: planProvider, model: conversation.plan_model ?? '' } : act;
  const commands: Command[] = isAgent ? commandsFor(own, usesFolder) : [];
  return { conversation, isAgent, personas, persona, allowedTools, editsImages, usesFolder, stage, act, plan, commands };
}

/** Tokens kept free for the reply: an eighth of the window. */
const roomForReply = (size: number) => Math.min(8192, Math.max(1024, Math.floor(size / 8)));

/** Tokens for the chat and the reply. An agent also needs room for what it reads. */
const roomForChat = (size: number, { isAgent, conversation }: Chat) =>
  Math.max(0, (isAgent ? Math.floor(size / 2) : size) - estimateTokens(conversation.system_prompt));

/** A third is kept for questions about them. Otherwise they would be left out of the chat right after the first one. */
export const roomForDocuments = (size: number, chat: Chat) => Math.floor(((roomForChat(size, chat) - roomForReply(size)) * 2) / 3);

/** Attached images, stored in the message text as markdown. */
export const IMAGES = /!\[image \d+\]\(data:image\/[^)]+\)/g;

/** Message text for estimating tokens: an image costs about 1000, not its file size. */
export const countable = (content: string) => content.replace(IMAGES, ' '.repeat(4000));

/** What the model is told, if that is not what the user typed. */
export interface Meaning {
  text: string;
  /** What the chat shows and keeps instead of `text` */
  typed?: string;
  to?: Stage;
  look?: boolean;
}

/** Looks for slash commands and mistakes in a message. Returns what is wrong as a text. */
export function understand({ text, documents }: Draft, { isAgent, commands, conversation }: Chat): Meaning | string {
  const wrong = documents.find((d) => !chosenPages(d));
  if (wrong) return `Type which ${wrong.unit}s of ${wrong.name} to send, such as 1-${Math.min(5, wrong.pages.length)}.`;
  const typed = text.trim();
  const called = isAgent ? parseCommand(text) : null;
  if (!called) return { text: typed };
  const command = commands.find((c) => c.name === called.name);
  if (!command) {
    return isBuiltIn(called.name) ? `/${called.name} needs an agent that works with files, such as Coder.` : `There is no command /${called.name}. Type / to see all of them.`;
  }
  if (!command.row && !conversation.folder) return 'Choose a folder first.';
  return { text: command.prompt(called.rest), typed, to: command.stage, look: command.look };
}

interface Outgoing extends Meaning {
  chat: Chat;
  images: string[];
  documents: Draft['documents'];
  provider: ProviderRow | undefined;
  model: string;
  info: ModelInfo | undefined;
  /** Tokens the model can read */
  size: number;
  /** All messages before this one */
  messages: PlainMessage[];
}

/**
 * Sends a message and starts the reply. Returns null if something is missing, otherwise
 * it resolves when the reply is done, to whether the message is part of the chat now.
 */
export function sendMessage(
  { chat, text, typed, to = chat.stage, look, images, documents, provider, model, info, size, messages }: Outgoing,
  start: Start,
  onStage: (stage: Stage) => Promise<void>,
  onToast: Toast
): Promise<boolean> | null {
  const { conversation, editsImages } = chat;
  if (!provider) {
    onToast('warn', 'Add a provider in Settings first.');
    return null;
  }
  if (!model) {
    onToast('warn', 'Pick a model first.');
    return null;
  }

  const seeImages = info?.vision !== false;
  if (images.length > 0 && !seeImages) {
    onToast('warn', `${model} can't see images. ${editsImages ? 'It can still edit them, but only from your description.' : 'Pick a vision model to ask about this one.'}`);
  }
  if (editsImages && images.length > 1) {
    onToast('warn', 'This agent edits one image at a time. It works on the last one you attached.');
  }

  // Models answer better when the question comes after a long text.
  const before = writeDocuments(documents, roomForDocuments(size, chat)).map((d) => d?.text);
  const withAttachments = (words: string) => [...before, words, images.map((a, i) => `![image ${i + 1}](${a})`).join('\n')].filter(Boolean).join('\n\n');
  const shown = withAttachments(typed ?? text);
  return start(conversation.id, shown, messages.length, async () => {
    try {
      if (to !== chat.stage) await onStage(to);
    } catch (e) {
      onToast('err', String(e));
    }
    const { size } = await contextOf(model, info).catch(() => ({ size: DEFAULT_CONTEXT }));
    let history: [string, string][] = messages.map((m) => [m.role, m.content]);
    const keep = await trimMessages([...history.map((h) => h[1]), withAttachments(text)].map(countable), roomForChat(size, chat), roomForReply(size));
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
      systemPrompt: conversation.system_prompt,
      temperature: conversation.temperature ?? DEFAULT_TEMPERATURE,
      messages: history, // last entry is the new user message; the backend saves it
      seeImages,
      contextSize: size,
    };
    await (chat.isAgent
      ? agentSend({ ...request, tools: chat.allowedTools, stage: look ? 'look' : to, typed: typed === undefined ? undefined : shown })
      : chatSend(request));
  });
}

/**
 * Sends queued messages when their chat has nothing else to do, no matter what the window shows.
 * They go out with the settings that the chat has by then.
 */
export function useQueueSender(
  queues: Readonly<Record<number, Queue>>,
  /** Changes when a reply is done */
  runs: unknown,
  isBusy: (id: number) => boolean,
  /** undefined if the chat was deleted */
  find: (id: number) => Chat | undefined,
  start: Start,
  onStage: (id: number, stage: Stage) => Promise<void>,
  onToast: Toast
) {
  const preparing = useRef(new Set<number>());
  const now = useRef(find);
  useEffect(() => {
    now.current = find;
  });

  const sendNext = async (id: number) => {
    for (let message = nextIn(id); message; message = nextIn(id)) {
      const chat = now.current(id);
      if (!chat) return clearQueue(id);
      const meaning = understand(message, chat);
      if (typeof meaning === 'string') {
        onToast('warn', `The queue is paused. ${meaning}`);
        return setPaused(id, true);
      }
      const { provider, model: wanted } = (meaning.to ?? chat.stage) === 'plan' ? chat.plan : chat.act;
      // If the list can't be loaded, the saved model may work all the same.
      const { model, info } = pickModel(provider ? await listModels(provider).catch(() => []) : [], wanted);
      const { size } = await contextOf(model, info).catch(() => ({ size: DEFAULT_CONTEXT }));
      const messages = await listMessages(id);
      // The user may have stopped it or taken it back in the meantime.
      if (nextIn(id) !== message) continue;
      const { images, documents } = message;
      const sent = sendMessage({ ...meaning, chat, images, documents, provider, model, info, size, messages }, start, (stage) => onStage(id, stage), onToast);
      if (!sent) return setPaused(id, true);
      const next = message;
      takeFromQueue(id, next);
      sent.then((isSaved) => !isSaved && now.current(id) && putBack(id, next));
      return;
    }
  };

  useEffect(() => {
    for (const id of Object.keys(queues).map(Number)) {
      if (!nextIn(id) || isBusy(id) || preparing.current.has(id)) continue;
      preparing.current.add(id);
      sendNext(id)
        .catch((e) => {
          onToast('err', String(e));
          setPaused(id, true);
        })
        .finally(() => preparing.current.delete(id));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [queues, runs]);
}

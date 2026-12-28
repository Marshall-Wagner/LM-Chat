import { PersonaRow, Stage } from './api';

/** Something an agent does when the user types / and its name. */
export interface Command {
  name: string;
  hint: string;
  /** What the agent is told. `rest` is what the user typed after the name. */
  prompt: (rest: string) => string;
  /** Switches to this mode first. */
  stage?: Stage;
  /** Changes nothing, also in act mode. */
  look?: boolean;
  /** Set for the user's own. All others need an agent that works with files. */
  row?: PersonaRow;
}

const BUILT_IN: Command[] = [
  {
    name: 'review',
    hint: 'Look for bugs in your latest changes, or in the files you name. Changes nothing.',
    look: true,
    prompt: (rest) =>
      `Review ${rest || 'the changes that are not committed yet. Use git status and git diff, and read new files too. If there are none, or this is not a git repository, review the main source files'}.\n\n` +
      'Look for real problems: bugs, lost data, security holes, missing error handling and cases that were forgotten. ' +
      'Read the code around a problem and make sure that it is real before you report it. ' +
      'List the most serious ones first, each with the file and line, what goes wrong and when, and how to fix it. ' +
      'Leave out matters of taste. If you find nothing, say so.',
  },
  {
    name: 'explain',
    hint: 'Explain this project, or the file or function you name. Changes nothing.',
    look: true,
    prompt: (rest) =>
      `Explain ${rest || 'what this project does, how it is built up, and where to start reading'}.\n\n` +
      'Read the files first, don\'t guess from their names. Use plain words, name the files and functions you talk about, and keep it short.',
  },
  {
    name: 'fix',
    hint: 'Fix the problem you describe, or the ones found earlier in this chat.',
    prompt: (rest) =>
      `${rest ? `Fix this: ${rest}` : 'Fix the problems named earlier in this chat. If there are none, ask what is wrong.'}\n\n` +
      'Find the cause first, don\'t just hide the symptom. Change no more than needed. ' +
      'Check that it works if there is a way to, and say what the cause was and what you changed.',
  },
  {
    name: 'test',
    hint: 'Run the tests and fix what fails.',
    prompt: (rest) =>
      `Run the tests of this project${rest ? `: ${rest}` : ''}. Find out from its files how that is done.\n\n` +
      'If some fail, find the cause and fix it. Only change a test if the test itself is wrong, and say so. ' +
      'If there are no tests, say that and suggest what to test first.',
  },
  {
    name: 'plan',
    hint: 'Switch to Plan and make a plan for what you describe.',
    stage: 'plan',
    prompt: (rest) => rest || 'Make a plan for what we talked about in this chat.',
  },
  {
    name: 'act',
    hint: 'Switch to Act and carry out the plan.',
    stage: 'act',
    prompt: (rest) => ['Carry out the plan in this chat.', rest].filter(Boolean).join('\n\n'),
  },
];

const toCommand = (row: PersonaRow): Command => ({
  name: row.name,
  hint: row.system_prompt.split('\n')[0],
  prompt: (rest) => [row.system_prompt, rest].filter(Boolean).join('\n\n'),
  row,
});

/** The commands an agent knows. */
export const commandsFor = (own: PersonaRow[], files: boolean) => [...(files ? BUILT_IN : []), ...own.map(toCommand)];

/** The name in a message that is only a / and the start of a name so far. */
export const typedName = (input: string) => input.match(/^\/([\p{L}\p{N}_-]*)$/u)?.[1].toLowerCase();

/** Takes `/review src/app.ts` apart. null if it is not a command. */
export function parseCommand(input: string) {
  const m = input.trimEnd().match(/^\/([\p{L}\p{N}_-]+)(?:\s+([\s\S]+))?$/u);
  return m && { name: m[1].toLowerCase(), rest: m[2] ?? '' };
}

/** Turns what the user typed into a name that works after a /. */
export const commandName = (text: string) => text.trim().toLowerCase().replace(/^\/+/, '').replace(/\s+/g, '-').replace(/[^\p{L}\p{N}_-]/gu, '');

export const isBuiltIn = (name: string) => BUILT_IN.some((c) => c.name === name);

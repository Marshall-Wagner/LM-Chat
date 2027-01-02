import { Fragment, ReactNode, memo, useState } from 'react';
import { splitDocuments } from '../lib/documents';
import { Block, INLINE, Style, endOfAddress, isWebAddress, splitBlocks } from '../lib/markdown';

interface Props {
  content: string;
  style: Style;
  /** The message is part of an agent task. */
  agent?: boolean;
}

/** Shows the text of a message, with what is attached to it and formatting. */
export default memo(function MessageText({ content, style, agent = false }: Props) {
  if (style !== 'typed') return showWithImages(content, style, agent);
  return splitDocuments(content).map((part, i) =>
    typeof part === 'string' ? <Fragment key={i}>{showWithImages(part, style, agent)}</Fragment> : <Document key={i} {...part} />
  );
});

/** A file that was sent. Its text is what the model got. */
function Document({ name, pages, text }: { name: string; pages: string; text: string }) {
  const [isOpen, setOpen] = useState(false);
  return (
    <details className="document" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary title="Show the text that the model got">
        <strong>{name}</strong> {pages}
      </summary>
      {isOpen && <div>{text}</div>}
    </details>
  );
}

function showWithImages(content: string, style: Style, agent: boolean): ReactNode {
  return content.split(/(!\[image \d+\]\(data:image\/[^)]+\))/g).map((part, i) => {
    const m = part.match(/^!\[image \d+\]\((data:image\/[^)]+)\)$/);
    if (m) {
      return <img key={i} src={m[1]} alt="attached" style={{ maxWidth: style === 'reply' ? '100%' : 280, borderRadius: 8, margin: '4px 0', display: 'block' }} />;
    }
    return <Fragment key={i}>{show(part, style, agent)}</Fragment>;
  });
}

/** Quotes and lists inside each other. Past this the text is shown as it is. */
const MAX_DEPTH = 10;

function show(text: string, style: Style, agent: boolean, depth = 0): ReactNode {
  if (depth > MAX_DEPTH) return <span>{text}</span>;
  if (style === 'reply' && agent) {
    // LM Chat adds this list itself. Commands and their output must stay exactly as they are.
    const at = text.startsWith(STEPS) ? 0 : text.lastIndexOf(`\n\n${STEPS}`);
    if (at >= 0) {
      return (
        <>
          {at > 0 && show(text.slice(0, at), style, false, depth)}
          <div className="steps">{show(text.slice(at).trimStart(), 'plain', false, depth)}</div>
        </>
      );
    }
  }
  return splitBlocks(text, style).map((block, i) => <Fragment key={i}>{showBlock(block, style, agent, depth)}</Fragment>);
}

const STEPS = 'Steps:\n- ';

function showBlock(block: Block, style: Style, agent: boolean, depth: number): ReactNode {
  switch (block.kind) {
    case 'text':
      return <span>{style === 'reply' ? showInline(block.text) : block.text}</span>;
    case 'quote':
      // What the user quotes is mostly from a reply.
      return <blockquote>{style === 'plain' ? block.text : show(block.text, 'reply', agent, depth + 1)}</blockquote>;
    case 'code':
      return <pre data-language={block.language || undefined}><code>{block.text}</code></pre>;
    case 'heading': {
      const Heading = `h${block.level}` as 'h1';
      return <Heading>{showInline(block.text)}</Heading>;
    }
    case 'rule':
      return <hr />;
    case 'list': {
      const items = block.items.map(({ text, done }, i) => (
        <li key={i} className={done === undefined ? undefined : 'task'}>
          {done !== undefined && <input type="checkbox" checked={done} disabled />}
          {show(text, 'reply', false, depth + 1)}
        </li>
      ));
      return block.ordered ? <ol start={block.start}>{items}</ol> : <ul>{items}</ul>;
    }
    case 'table': {
      const { head, rows, align } = block;
      // Models sometimes write rows that are longer or shorter than the first one.
      const columns = Array.from({ length: Math.max(head.length, ...rows.map((r) => r.length)) }, (_, c) => c);
      return (
        <div className="table">
          <table>
            <thead>
              <tr>{columns.map((c) => <th key={c} style={{ textAlign: align[c] }}>{showInline(head[c] ?? '')}</th>)}</tr>
            </thead>
            <tbody>
              {rows.map((row, r) => (
                <tr key={r}>{columns.map((c) => <td key={c} style={{ textAlign: align[c] }}>{showInline(row[c] ?? '')}</td>)}</tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    }
  }
}

/** With `links` off, addresses are only text. A link can't have another one inside. */
function showInline(text: string, links = true): ReactNode {
  const shown: ReactNode[] = [];
  let end = 0;
  for (const m of text.matchAll(INLINE)) {
    if (m.index > end) shown.push(text.slice(end, m.index));
    end = m.index + m[0].length;
    shown.push(<Fragment key={m.index}>{showStyled(m[0], m.groups ?? {}, links)}</Fragment>);
  }
  if (end < text.length) shown.push(text.slice(end));
  return shown;
}

function showStyled(all: string, found: Record<string, string | undefined>, links: boolean): ReactNode {
  const { code, escaped, label, address, struck, url } = found;
  const bold = found.bold ?? found.bold2;
  const italic = found.italic ?? found.italic2;
  if (code) return <code>{/^ .*[^ ].* $/.test(code) ? code.slice(1, -1) : code}</code>;
  if (bold) return <strong>{showInline(bold, links)}</strong>;
  if (italic) return <em>{showInline(italic, links)}</em>;
  if (struck) return <s>{showInline(struck, links)}</s>;
  if (address) {
    // The address is always visible, because the name can claim anything.
    const shown = label && label !== address ? <>{showInline(label, false)} ({address})</> : address;
    return links ? showLink(address, shown) : shown;
  }
  if (url) {
    const end = links ? endOfAddress(url) : 0;
    return <>{showLink(url.slice(0, end), url.slice(0, end))}{url.slice(end)}</>;
  }
  return escaped ?? (all.startsWith('<') ? <br /> : all);
}

/** ChatView opens it. It has no href, so that nothing else can, such as the middle mouse button. */
function showLink(address: string, shown: ReactNode) {
  return isWebAddress(address) ? <a role="link" tabIndex={0} data-address={address}>{shown}</a> : shown;
}

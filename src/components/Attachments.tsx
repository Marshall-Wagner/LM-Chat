import { Doc, writeDocuments } from '../lib/documents';

interface Props {
  images: string[];
  documents: Doc[];
  /** What is being read right now, such as "Reading report.pdf, page 3 of 20" */
  reading: string;
  /** Tokens that all documents together can take up */
  room: number;
  model: string;
  onImages: (images: string[]) => void;
  onDocuments: (documents: Doc[]) => void;
  /** Replaces a PDF with pictures of its chosen pages */
  onPictures: (document: Doc) => void;
}

const LABELS = { page: 'Pages', slide: 'Slides', sheet: 'Sheets', part: 'Parts' };

/** What is attached to the message that is being typed. */
export default function Attachments({ images, documents, reading, room, model, onImages, onDocuments, onPictures }: Props) {
  if (images.length + documents.length === 0 && !reading) return null;
  const written = writeDocuments(documents, room);
  return (
    <div className="thumb-list">
      {images.map((image, i) => (
        <div className="thumb" key={i}>
          <img src={image} alt={`attachment ${i + 1}`} />
          <button className="x" title="Remove" onClick={() => onImages(images.filter((_, j) => j !== i))}>✕</button>
        </div>
      ))}
      {documents.map((doc, i) => {
        const result = written[i];
        const count = doc.pages.length;
        return (
          <div className="thumb doc" key={i}>
            <strong title={doc.name}>{doc.name}</strong>
            {count > 1 && (
              <label title={`For example "1-5" or "1, 4, 7-9".${doc.unit === 'part' ? ' A part is about a page long. Word files have no fixed pages.' : doc.unit === 'sheet' ? ` ${doc.titles?.map((t, n) => `${n + 1}: ${t}`).join(', ')}` : ''}`}>
                {LABELS[doc.unit]}
                <input
                  type="text"
                  value={doc.chosen}
                  aria-invalid={!result}
                  onChange={(e) => onDocuments(documents.map((d, j) => (j === i ? { ...d, chosen: e.target.value } : d)))}
                />
                of {count}
              </label>
            )}
            {!result ? (
              <span className="problem">Type numbers from 1 to {count}, such as 1-{Math.min(5, count)}.</span>
            ) : result.isWhole ? (
              <span>About {result.tokens.toLocaleString()} tokens</span>
            ) : (
              <span className="problem">
                Too long for {model || 'this model'}. {result.last === 0 ? 'There is no room left for it.' : count === 1 ? 'The end is left out.' : `It ends in ${doc.unit} ${result.last} of ${count}.`}
              </span>
            )}
            {doc.file && (
              <button
                className="small"
                title="For diagrams, drawings and photos. The model has to be able to see images."
                disabled={!!reading || !result}
                onClick={() => onPictures(doc)}
              >
                Send as pictures
              </button>
            )}
            <button className="x" title="Remove" onClick={() => onDocuments(documents.filter((_, j) => j !== i))}>✕</button>
          </div>
        );
      })}
      {reading && <div className="thumb doc" role="status"><span>{reading}</span></div>}
    </div>
  );
}

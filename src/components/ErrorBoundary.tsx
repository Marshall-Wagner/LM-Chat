import { Component, ErrorInfo, ReactNode } from 'react';

interface Props {
  children: ReactNode;
  /** Optional label shown in the error card, e.g. "Chat" or "Settings". */
  name?: string;
}

interface State {
  error: Error | null;
  info: string;
}

/**
 * Catches render/lifecycle errors in its subtree and shows a readable error
 * card instead of letting React unmount the whole root (black screen).
 */
export default class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null, info: '' };

  static getDerivedStateFromError(error: Error): Partial<State> {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    const infoStr = info.componentStack ?? '';
    // eslint-disable-next-line no-console
    console.error('[ErrorBoundary]', this.props.name ?? 'root', error, infoStr);
    this.setState({ error, info: infoStr });
  }

  reset = () => {
    this.setState({ error: null, info: '' });
  };

  render() {
    const { error, info } = this.state;
    if (!error) return this.props.children;

    return (
      <div className="error-boundary" style={{ padding: 24, overflow: 'auto', height: '100%' }}>
        <div className="error-card" style={{
          background: 'var(--panel)', border: '1px solid var(--border)',
          borderRadius: 10, padding: 20, maxWidth: 640, margin: '40px auto',
        }}>
          <div style={{ fontSize: 28, marginBottom: 8 }}>💥</div>
          <h2 style={{ margin: '0 0 8px', fontSize: 16 }}>
            {this.props.name ? `Something broke in ${this.props.name}` : 'Something broke'}
          </h2>
          <pre className="mono" style={{
            whiteSpace: 'pre-wrap', wordBreak: 'break-word', fontSize: 12,
            color: 'var(--muted)', background: 'rgba(0,0,0,0.25)',
            padding: 10, borderRadius: 6, maxHeight: 260, overflow: 'auto',
          }}>
            {error.message || String(error)}
            {info ? `\n${info.slice(0, 1200)}` : ''}
          </pre>
          <div style={{ display: 'flex', gap: 8, marginTop: 12 }}>
            <button className="primary" onClick={this.reset}>Try again</button>
            <button onClick={() => window.location.reload()}>Reload app</button>
          </div>
        </div>
      </div>
    );
  }
}
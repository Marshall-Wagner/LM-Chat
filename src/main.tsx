import React from 'react';
import ReactDOM from 'react-dom/client';
import App from './App';
import ErrorBoundary from './components/ErrorBoundary';
import './App.css';

// Log errors that would otherwise only show up as a blank window.
window.addEventListener('error', (e) => {
  console.error('[window.onerror]', e.message, e.error?.stack ?? '', e.filename, e.lineno);
});
window.addEventListener('unhandledrejection', (e) => {
  console.error('[unhandledrejection]', e.reason);
});

ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
  <React.StrictMode>
    <ErrorBoundary name="LM Chat">
      <App />
    </ErrorBoundary>
  </React.StrictMode>,
);

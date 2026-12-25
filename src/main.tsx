import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import ErrorBoundary from "./components/ErrorBoundary";
import "./App.css";

// Global error capture: surface otherwise-silent crashes (black screens).
window.addEventListener("error", (e) => {
  // eslint-disable-next-line no-console
  console.error("[window.onerror]", e.message, e.error?.stack ?? "", e.filename, e.lineno);
});
window.addEventListener("unhandledrejection", (e) => {
  // eslint-disable-next-line no-console
  console.error("[unhandledrejection]", e.reason);
});

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <ErrorBoundary name="LM Chat">
      <App />
    </ErrorBoundary>
  </React.StrictMode>,
);
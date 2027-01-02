import React from "react";
import ReactDOM from "react-dom/client";
import "./migrateStorage";
import App from "./App";
import "./styles.css";
import { applyPalette, loadPalette } from "./theme/palette";
import { markUiReady } from "./startupTiming";

applyPalette(loadPalette());

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);

// AC-011 渲染完成 point; a no-op unless the startup timing probe is enabled.
markUiReady();

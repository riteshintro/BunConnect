import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { App } from "./App";
import { Notch } from "./components/notch";
import "./index.css";

// PC: the same page also runs the notch window at the top of the screen.
const notch = getCurrentWindow().label === "notch";
if (notch) document.documentElement.classList.add("notch");
// Not the browser's own menu (Back, Refresh, Print…); text fields keep theirs, for cut and paste.
document.addEventListener("contextmenu", (e) => {
  if (!(e.target as Element).closest?.("input, textarea, [contenteditable]")) e.preventDefault();
});

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>{notch ? <Notch /> : <App />}</React.StrictMode>,
);

import "@fontsource/league-gothic/400.css";
import "@fontsource/atkinson-hyperlegible/400.css";
import "@fontsource/atkinson-hyperlegible/700.css";
import "@fontsource/shantell-sans/500.css";
import "@fontsource/shantell-sans/700.css";
import "@xyflow/react/dist/base.css";
import "./styles.css";
import "./desktop.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { desktop } from "./desktop";

document.documentElement.classList.toggle("desktop", desktop);
createRoot(document.getElementById("root")!).render(<StrictMode><App /></StrictMode>);

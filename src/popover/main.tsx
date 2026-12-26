import React from "react";
import ReactDOM from "react-dom/client";
import "../App.css";
import "./popover.css";
import { ErrorBoundary } from "../components/ErrorBoundary";
import PopoverApp from "./PopoverApp";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <ErrorBoundary>
      <PopoverApp />
    </ErrorBoundary>
  </React.StrictMode>,
);

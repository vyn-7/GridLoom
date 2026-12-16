import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

type AppInfo = {
  name: string;
  version: string;
  staticAnalysisOnly: boolean;
};

type ShellState =
  | { kind: "loading" }
  | { kind: "ready"; info: AppInfo }
  | { kind: "unavailable" };

export default function App() {
  const [shell, setShell] = useState<ShellState>({ kind: "loading" });

  useEffect(() => {
    let cancelled = false;
    invoke<AppInfo>("app_info")
      .then((info) => {
        if (!cancelled) {
          setShell({ kind: "ready", info });
        }
      })
      .catch(() => {
        if (!cancelled) {
          setShell({ kind: "unavailable" });
        }
      });
    return () => {
      cancelled = true;
    };
  }, []);

  return (
    <main className="shell">
      <header className="shell__header">
        <p className="eyebrow">Desktop shell skeleton</p>
        <h1>Legacy Workbook Rescue Kit</h1>
        <p className="lede">
          Static inspection of supported Excel workbooks. No macros are run, no
          formulas are evaluated, and source files are never modified.
        </p>
      </header>

      <section className="panel" aria-labelledby="status-heading">
        <h2 id="status-heading">Toolchain status</h2>
        <dl className="facts">
          <div>
            <dt>Analyzer core</dt>
            <dd>Implemented and tested (Phase 1)</dd>
          </div>
          <div>
            <dt>Product screens</dt>
            <dd>Not built yet</dd>
          </div>
          <div>
            <dt>Network access</dt>
            <dd>None from the analysis core</dd>
          </div>
        </dl>
        <p className="status" role="status">
          {shell.kind === "loading" && "Checking the Tauri command boundary…"}
          {shell.kind === "ready" &&
            `${shell.info.name} ${shell.info.version} — IPC reachable. Static analysis only: ${
              shell.info.staticAnalysisOnly ? "yes" : "no"
            }.`}
          {shell.kind === "unavailable" &&
            "Browser preview: Tauri IPC is unavailable outside the desktop shell."}
        </p>
      </section>

      <p className="note">
        This page exists only to validate the desktop toolchain. It shows no
        sample findings and makes no claims about workbook safety.
      </p>
    </main>
  );
}

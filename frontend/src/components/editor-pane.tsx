import { useAtom, useAtomValue } from "jotai";
import {
  Download,
  Eye,
  EyeOff,
  LockKeyhole,
  PanelLeftClose,
  PanelLeftOpen,
} from "lucide-react";
import { useCallback, useState } from "react";

import { SourceEditor } from "@/components/source-editor";
import { SourceExplorer } from "@/components/source-explorer";
import { useLibrarySources } from "@/hooks/use-library-sources";
import {
  activeSourcePathAtom,
  showFreshAllocationsAtom,
  sourceCodeAtom,
  tokenReuseAnnotationsAtom,
} from "@/store/atoms";

function download(content: string, filename: string) {
  const blob = new Blob([content], { type: "text/plain" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  a.click();
  URL.revokeObjectURL(url);
}

export function EditorPane() {
  useLibrarySources();
  const sourceCode = useAtomValue(sourceCodeAtom);
  const activePath = useAtomValue(activeSourcePathAtom);
  const annotations = useAtomValue(tokenReuseAnnotationsAtom);
  const [showFreshAllocations, setShowFreshAllocations] = useAtom(
    showFreshAllocationsAtom,
  );
  const [explorerOpen, setExplorerOpen] = useState(true);
  const readOnly = activePath !== "main.rr";
  const reuseCount = annotations.filter(
    (annotation) => annotation.kind === "reuse",
  ).length;
  const allocationCount = annotations.filter(
    (annotation) => annotation.kind === "allocate",
  ).length;

  const handleDownload = useCallback(() => {
    download(sourceCode, "main.rr");
  }, [sourceCode]);

  return (
    <div className="flex flex-col h-full min-h-0">
      <div className="pane-header px-3 py-2 text-[10px] font-semibold text-text-secondary uppercase tracking-[0.14em] border-b border-border shrink-0 flex items-center">
        <button
          type="button"
          onClick={() => setExplorerOpen((open) => !open)}
          className="toolbar-icon -ml-1 mr-2 h-6 w-6 inline-flex items-center justify-center rounded-md transition-all"
          title={explorerOpen ? "Hide source explorer" : "Show source explorer"}
        >
          {explorerOpen ? <PanelLeftClose size={12} /> : <PanelLeftOpen size={12} />}
        </button>
        <span className="pane-kicker truncate normal-case tracking-normal">
          {activePath}
        </span>
        {readOnly && (
          <span className="ml-2 inline-flex items-center gap-1 rounded-full border border-border-subtle px-1.5 py-0.5 text-[9px] normal-case tracking-normal text-text-secondary">
            <LockKeyhole size={9} /> read only
          </span>
        )}
        {annotations.length > 0 && (
          <span className="ml-auto flex items-center gap-1.5 normal-case tracking-normal">
            <span
              className={
                reuseCount > 0
                  ? "text-emerald-400"
                  : "text-text-secondary"
              }
              title="Decisions with a donor and sink; these have arrows"
            >
              {reuseCount > 0 ? `${reuseCount} reuse` : "No reuse"}
            </span>
            {allocationCount > 0 && (
              <button
                type="button"
                onClick={() => setShowFreshAllocations((visible) => !visible)}
                className="inline-flex items-center gap-1 rounded px-1 py-0.5 text-amber-400 transition-colors hover:bg-amber-400/10"
                title={`${showFreshAllocations ? "Hide" : "Show"} ${allocationCount} fresh allocations with no donor`}
                aria-pressed={showFreshAllocations}
              >
                {showFreshAllocations ? <EyeOff size={9} /> : <Eye size={9} />}
                {allocationCount} fresh
              </button>
            )}
          </span>
        )}
        {!readOnly && (
          <button
            type="button"
            onClick={handleDownload}
            className={`toolbar-icon h-6 w-6 inline-flex items-center justify-center rounded-md transition-all ${annotations.length === 0 ? "ml-auto" : "ml-2"}`}
            title="Download as .rr"
          >
            <Download size={12} />
          </button>
        )}
      </div>
      <div className="flex flex-1 min-h-0 min-w-0">
        {explorerOpen && (
          <aside className="source-explorer-shell w-40 sm:w-48 shrink-0 min-h-0 overflow-auto border-r border-border-subtle bg-bg-elevated">
            <SourceExplorer />
          </aside>
        )}
        <div className="relative flex-1 min-h-0 min-w-0">
          <SourceEditor />
        </div>
      </div>
    </div>
  );
}

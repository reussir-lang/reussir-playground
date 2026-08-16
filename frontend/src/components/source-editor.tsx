import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import Editor, { type Monaco, type OnMount } from "@monaco-editor/react";
import { useAtom, useAtomValue, useSetAtom } from "jotai";
import type { editor, IPosition, Range } from "monaco-editor";

import {
  reussirLanguage,
  reussirLanguageConfig,
} from "@/lang/reussir-monarch";
import { reussirDarkTheme, reussirLightTheme } from "@/lang/reussir-theme";
import type {
  SourceSpan,
  TokenReuseAnnotation,
} from "@/lib/source-types";
import {
  activeSourcePathAtom,
  librarySourcesAtom,
  sourceCodeAtom,
  sourceRevealAtom,
  showFreshAllocationsAtom,
  themeAtom,
  tokenReuseAnnotationsAtom,
} from "@/store/atoms";

let languageRegistered = false;

function registerReussirLanguage(monaco: Monaco) {
  if (languageRegistered) return;
  languageRegistered = true;

  monaco.languages.register({ id: "reussir" });
  monaco.languages.setMonarchTokensProvider("reussir", reussirLanguage);
  monaco.languages.setLanguageConfiguration("reussir", reussirLanguageConfig);
  monaco.editor.defineTheme("reussir-dark", reussirDarkTheme);
  monaco.editor.defineTheme("reussir-light", reussirLightTheme);
}

function byteColumnToEditorColumn(line: string, column: number) {
  const wantedBytes = Math.max(0, column - 1);
  let bytes = 0;
  let utf16Units = 0;
  for (const character of line) {
    const characterBytes = new TextEncoder().encode(character).length;
    if (bytes + characterBytes > wantedBytes) break;
    bytes += characterBytes;
    utf16Units += character.length;
  }
  return utf16Units + 1;
}

function spanRange(monaco: Monaco, content: string, span: SourceSpan): Range {
  const lines = content.split("\n");
  const startLine = Math.min(Math.max(1, span.start.line), lines.length);
  const endLine = Math.min(Math.max(startLine, span.end.line), lines.length);
  const startColumn = byteColumnToEditorColumn(
    lines[startLine - 1] ?? "",
    span.start.column,
  );
  const endColumn = byteColumnToEditorColumn(
    lines[endLine - 1] ?? "",
    span.end.column,
  );
  return new monaco.Range(
    startLine,
    startColumn,
    endLine,
    Math.max(endLine === startLine ? startColumn : 1, endColumn),
  );
}

function humanize(value: string) {
  const words = value.replace(/[-_]+/g, " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

function location(span: SourceSpan) {
  return `${span.path}:${span.start.line}:${span.start.column}`;
}

function annotationHover(
  annotation: TokenReuseAnnotation,
  role: "source" | "sink",
) {
  const title =
    annotation.kind === "allocate"
      ? "Fresh allocation"
      : role === "source"
        ? "Storage donor"
        : "Storage reuse";
  const counterpart =
    role === "source" ? annotation.sinks[0] : annotation.sources[0];
  const lines = [`**${title}**`, ""];
  if (annotation.kind === "reuse") {
    lines.push(
      `${role === "source" ? "Sink" : "Donor"}: \`${counterpart ? location(counterpart) : "unknown"}\``,
      `Strategy: ${humanize(annotation.strategy ?? "unknown")}${annotation.score === undefined ? "" : ` · score ${annotation.score}`}`,
    );
  } else {
    lines.push(
      `Why: ${humanize(annotation.reason ?? "unknown")}`,
      "No reusable donor was available, so this decision has no source → sink arrow.",
    );
  }
  lines.push(
    annotation.available_tokens === 0
      ? "Candidates: none available"
      : `Candidates: ${annotation.compatible_tokens} compatible of ${annotation.available_tokens} available`,
    `Occurrences: ${annotation.occurrences}`,
  );
  if (annotation.instances.length > 0) {
    lines.push(
      `Compiled specializations: ${annotation.instances.length}`,
    );
  }
  if (counterpart) lines.push("", "Click this annotation to jump to its peer.");
  return { value: lines.join("  \n") };
}

interface ActiveEndpoint {
  annotation: TokenReuseAnnotation;
  role: "source" | "sink";
  span: SourceSpan;
  range: Range;
}

interface ArrowGeometry {
  path: string;
  sourceX: number;
  sourceY: number;
}

function endpointAt(endpoints: ActiveEndpoint[], position: IPosition) {
  return endpoints
    .filter((endpoint) => endpoint.range.containsPosition(position))
    .sort((left, right) => {
      const leftLines = left.range.endLineNumber - left.range.startLineNumber;
      const rightLines = right.range.endLineNumber - right.range.startLineNumber;
      return leftLines - rightLines;
    })[0];
}

export function SourceEditor() {
  const [sourceCode, setSourceCode] = useAtom(sourceCodeAtom);
  const [reveal, setReveal] = useAtom(sourceRevealAtom);
  const activePath = useAtomValue(activeSourcePathAtom);
  const setActivePath = useSetAtom(activeSourcePathAtom);
  const librarySources = useAtomValue(librarySourcesAtom);
  const annotations = useAtomValue(tokenReuseAnnotationsAtom);
  const showFreshAllocations = useAtomValue(showFreshAllocationsAtom);
  const setAnnotations = useSetAtom(tokenReuseAnnotationsAtom);
  const theme = useAtomValue(themeAtom);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const monacoRef = useRef<Monaco | null>(null);
  const endpointsRef = useRef<ActiveEndpoint[]>([]);
  const decorationsRef = useRef<editor.IEditorDecorationsCollection | null>(
    null,
  );
  const [mountedEditor, setMountedEditor] =
    useState<editor.IStandaloneCodeEditor | null>(null);
  const [hoveredAnnotationId, setHoveredAnnotationId] = useState<string | null>(
    null,
  );
  const [focusedAnnotationId, setFocusedAnnotationId] = useState<string | null>(
    null,
  );
  const [arrow, setArrow] = useState<ArrowGeometry | null>(null);

  const readOnly = activePath !== "main.rr";
  const content = useMemo(
    () =>
      readOnly
        ? (librarySources.find((source) => source.path === activePath)?.content ??
          "")
        : sourceCode,
    [activePath, librarySources, readOnly, sourceCode],
  );

  const handleBeforeMount = useCallback((monaco: Monaco) => {
    monacoRef.current = monaco;
    registerReussirLanguage(monaco);
  }, []);

  const handleMount: OnMount = useCallback((instance) => {
    setMountedEditor(instance);
  }, []);

  useEffect(() => {
    const monaco = monacoRef.current;
    if (!mountedEditor || !monaco) return;
    const mainModel = monaco.editor
      .getModels()
      .find((model: editor.ITextModel) => model.uri.path === "/main.rr");
    if (!mainModel) return;
    const change = mainModel.onDidChangeContent(() => {
      setSourceCode(mainModel.getValue());
      setAnnotations([]);
    });
    return () => change.dispose();
  }, [mountedEditor, setAnnotations, setSourceCode]);

  useEffect(() => {
    const monaco = monacoRef.current;
    if (!mountedEditor || !monaco) return;

    decorationsRef.current?.clear();
    const endpoints: ActiveEndpoint[] = [];
    const decorations: editor.IModelDeltaDecoration[] = [];
    for (const annotation of annotations) {
      if (annotation.kind === "allocate" && !showFreshAllocations) continue;
      for (const [role, spans] of [
        ["source", annotation.sources],
        ["sink", annotation.sinks],
      ] as const) {
        for (const span of spans) {
          if (span.path !== activePath) continue;
          const range = spanRange(monaco, content, span);
          endpoints.push({ annotation, role, span, range });
          const fresh = annotation.kind === "allocate";
          const className = fresh
            ? "token-reuse-fresh-range"
            : role === "source"
              ? "token-reuse-source-range"
              : "token-reuse-sink-range";
          decorations.push({
            range,
            options: {
              className: `token-reuse-range ${className}`,
              inlineClassName: `token-reuse-inline ${className}`,
              linesDecorationsClassName: `token-reuse-line ${className}`,
              glyphMarginClassName: `token-reuse-glyph ${className}`,
              hoverMessage: annotationHover(annotation, role),
              stickiness:
                monaco.editor.TrackedRangeStickiness.NeverGrowsWhenTypingAtEdges,
              minimap: {
                color: fresh ? "#e8a449" : role === "source" ? "#4cb7e8" : "#62d6ad",
                position: monaco.editor.MinimapPosition.Inline,
              },
              overviewRuler: {
                color: fresh ? "#e8a449" : role === "source" ? "#4cb7e8" : "#62d6ad",
                position: monaco.editor.OverviewRulerLane.Right,
              },
            },
          });
        }
      }
    }
    endpointsRef.current = endpoints;
    decorationsRef.current =
      mountedEditor.createDecorationsCollection(decorations);
    return () => {
      decorationsRef.current?.clear();
      endpointsRef.current = [];
    };
  }, [
    activePath,
    annotations,
    content,
    mountedEditor,
    showFreshAllocations,
  ]);

  useEffect(() => {
    const firstVisibleReuse = annotations.find(
      (annotation) =>
        annotation.kind === "reuse" &&
        annotation.sources.some((span) => span.path === activePath) &&
        annotation.sinks.some((span) => span.path === activePath),
    );
    setFocusedAnnotationId(firstVisibleReuse?.id ?? null);
  }, [activePath, annotations]);

  useEffect(() => {
    if (!mountedEditor) return;
    const mouseMove = mountedEditor.onMouseMove((event) => {
      const endpoint = event.target.position
        ? endpointAt(endpointsRef.current, event.target.position)
        : undefined;
      setHoveredAnnotationId(endpoint?.annotation.id ?? null);
    });
    const mouseDown = mountedEditor.onMouseDown((event) => {
      if (!event.target.position) return;
      const endpoint = endpointAt(endpointsRef.current, event.target.position);
      if (!endpoint) return;
      setFocusedAnnotationId(endpoint.annotation.id);
      const peers =
        endpoint.role === "source"
          ? endpoint.annotation.sinks
          : endpoint.annotation.sources;
      const peer = peers[0];
      if (!peer) return;
      event.event.preventDefault();
      setActivePath(peer.path);
      setReveal({
        path: peer.path,
        line: peer.start.line,
        column: peer.start.column,
      });
    });
    return () => {
      mouseMove.dispose();
      mouseDown.dispose();
    };
  }, [mountedEditor, setActivePath, setReveal]);

  useEffect(() => {
    const monaco = monacoRef.current;
    if (!mountedEditor || !monaco || !reveal || reveal.path !== activePath) {
      return;
    }
    const frame = requestAnimationFrame(() => {
      const lines = content.split("\n");
      const lineNumber = Math.min(Math.max(1, reveal.line), lines.length);
      const column = byteColumnToEditorColumn(
        lines[lineNumber - 1] ?? "",
        reveal.column,
      );
      mountedEditor.setPosition({ lineNumber, column });
      mountedEditor.revealPositionInCenter({ lineNumber, column });
      setReveal(null);
    });
    return () => cancelAnimationFrame(frame);
  }, [activePath, content, mountedEditor, reveal, setReveal]);

  useEffect(() => {
    const activeAnnotationId = hoveredAnnotationId ?? focusedAnnotationId;
    if (!mountedEditor || !activeAnnotationId) {
      setArrow(null);
      return;
    }
    const annotation = annotations.find(
      (candidate) => candidate.id === activeAnnotationId,
    );
    const source = annotation?.sources.find((span) => span.path === activePath);
    const sink = annotation?.sinks.find((span) => span.path === activePath);
    if (!source || !sink) {
      setArrow(null);
      return;
    }

    const update = () => {
      const monaco = monacoRef.current;
      if (!monaco) return;
      const sourceRange = spanRange(monaco, content, source);
      const sinkRange = spanRange(monaco, content, sink);
      const sourcePosition = mountedEditor.getScrolledVisiblePosition({
        lineNumber: sourceRange.startLineNumber,
        column: sourceRange.startColumn,
      });
      const sinkPosition = mountedEditor.getScrolledVisiblePosition({
        lineNumber: sinkRange.startLineNumber,
        column: sinkRange.startColumn,
      });
      if (!sourcePosition || !sinkPosition) {
        setArrow(null);
        return;
      }
      const sourceX = sourcePosition.left;
      const sourceY = sourcePosition.top + sourcePosition.height / 2;
      const sinkX = sinkPosition.left;
      const sinkY = sinkPosition.top + sinkPosition.height / 2;
      const bendX = Math.max(8, Math.min(sourceX, sinkX) - 34);
      setArrow({
        path: `M ${sourceX} ${sourceY} C ${bendX} ${sourceY}, ${bendX} ${sinkY}, ${sinkX} ${sinkY}`,
        sourceX,
        sourceY,
      });
    };
    update();
    const scroll = mountedEditor.onDidScrollChange(update);
    const layout = mountedEditor.onDidLayoutChange(update);
    return () => {
      scroll.dispose();
      layout.dispose();
    };
  }, [
    activePath,
    annotations,
    content,
    focusedAnnotationId,
    hoveredAnnotationId,
    mountedEditor,
  ]);

  return (
    <div ref={containerRef} className="relative h-full min-h-0 overflow-hidden">
      <Editor
        path={`/${activePath}`}
        language="reussir"
        theme={theme === "dark" ? "reussir-dark" : "reussir-light"}
        value={content}
        beforeMount={handleBeforeMount}
        onMount={handleMount}
        saveViewState
        options={{
          readOnly,
          domReadOnly: readOnly,
          fontSize: 13,
          fontFamily:
            "'IBM Plex Mono', 'Cascadia Code', 'Consolas', 'Monaco', monospace",
          lineHeight: 20,
          glyphMargin: true,
          minimap: { enabled: false },
          scrollBeyondLastLine: false,
          automaticLayout: true,
          padding: { top: 8 },
          renderLineHighlight: readOnly ? "none" : "line",
        }}
      />
      {arrow && (
        <svg
          className="token-reuse-arrow-layer"
          width="100%"
          height="100%"
          aria-hidden="true"
        >
          <defs>
            <marker
              id="token-reuse-arrow-head"
              viewBox="0 0 10 10"
              refX="8"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto-start-reverse"
            >
              <path d="M 0 0 L 10 5 L 0 10 z" />
            </marker>
          </defs>
          <circle cx={arrow.sourceX} cy={arrow.sourceY} r="3" />
          <path d={arrow.path} markerEnd="url(#token-reuse-arrow-head)" />
        </svg>
      )}
    </div>
  );
}

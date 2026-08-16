export interface SourcePosition {
  line: number;
  column: number;
}

export interface SourceSpan {
  path: string;
  start: SourcePosition;
  end: SourcePosition;
}

export interface TokenReuseAnnotation {
  id: string;
  package: string;
  kind: "reuse" | "allocate";
  sources: SourceSpan[];
  sinks: SourceSpan[];
  strategy?: string;
  reason?: string;
  score?: number;
  available_tokens: number;
  compatible_tokens: number;
  instances: string[];
  occurrences: number;
}

export interface LibrarySource {
  package: "core" | "std";
  path: string;
  content: string;
}

export interface SourceReveal {
  path: string;
  line: number;
  column: number;
}

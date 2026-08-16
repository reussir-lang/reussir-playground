import { atom } from "jotai";
import { atomWithStorage } from "jotai/utils";
import { examples } from "@/data/examples";
import type {
  LibrarySource,
  SourceReveal,
  TokenReuseAnnotation,
} from "@/lib/source-types";

// --- Theme ---
export type Theme = "light" | "dark";
export const themeAtom = atomWithStorage<Theme>("theme", "dark");

// --- Editor content ---
export const sourceCodeAtom = atom(examples[0]!.source);
export const activeSourcePathAtom = atom("main.rr");
export const librarySourcesAtom = atom<LibrarySource[]>([]);
export const librarySourcesErrorAtom = atom<string | null>(null);
export const sourceRevealAtom = atom<SourceReveal | null>(null);
export const tokenReuseAnnotationsAtom = atom<TokenReuseAnnotation[]>([]);
export const showFreshAllocationsAtom = atom(false);

// --- Toolbar selections ---
export const selectedExampleIndexAtom = atom(0);

export type Mode = "run" | "llvm-ir" | "asm" | "mlir";
export const modeAtom = atom<Mode>("run");

export type OptLevel = "none" | "default" | "size" | "aggressive";
export const optLevelAtom = atom<OptLevel>("none");

export const reuseAcrossCallAtom = atom(false);

// --- Compile state ---
export const isCompilingAtom = atom(false);

// --- Output state ---
export type OutputState =
  | { kind: "idle"; text: string }
  | { kind: "loading"; text: string }
  | { kind: "success"; text: string }
  | { kind: "error"; text: string };

export const outputAtom = atom<OutputState>({
  kind: "idle",
  text: 'Select an example and click "Run" to compile.',
});

// Tracks which mode produced the current output (for syntax highlighting)
export const outputModeAtom = atom<Mode>("run");

// --- Derived: output panel label ---
const MODE_LABELS: Record<string, string> = {
  run: "Output",
  "llvm-ir": "LLVM IR",
  asm: "WebAssembly",
  mlir: "MLIR",
};

export const outputLabelAtom = atom(
  (get) => MODE_LABELS[get(outputModeAtom)] ?? "Output",
);

// --- Derived: button text ---
export const runButtonTextAtom = atom((get) =>
  get(modeAtom) === "run" ? "\u25B6 Run" : "\u25B6 Compile",
);

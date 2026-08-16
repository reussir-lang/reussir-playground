import { useCallback } from "react";
import { useAtomValue, useSetAtom } from "jotai";
import {
  sourceCodeAtom,
  modeAtom,
  optLevelAtom,
  reuseAcrossCallAtom,
  isCompilingAtom,
  outputAtom,
  outputModeAtom,
  tokenReuseAnnotationsAtom,
} from "@/store/atoms";
import { compileCode, b64ToBytes } from "@/api/compile";
import { runWasm } from "@/runtime/wasi";

export function useCompile() {
  const source = useAtomValue(sourceCodeAtom);
  const mode = useAtomValue(modeAtom);
  const opt = useAtomValue(optLevelAtom);
  const reuseAcrossCall = useAtomValue(reuseAcrossCallAtom);
  const setIsCompiling = useSetAtom(isCompilingAtom);
  const setOutput = useSetAtom(outputAtom);
  const setOutputMode = useSetAtom(outputModeAtom);
  const setAnnotations = useSetAtom(tokenReuseAnnotationsAtom);

  return useCallback(async () => {
    setAnnotations([]);
    setOutputMode(mode);
    setOutput({
      kind: "loading",
      text: mode === "run" ? "Compiling to wasm\u2026" : "Compiling\u2026",
    });
    setIsCompiling(true);

    try {
      const data = await compileCode({ source, mode, opt, reuse_across_call: reuseAcrossCall });

      if (!data.success) {
        setOutput({
          kind: "error",
          text: data.error ?? "Unknown compilation error.",
        });
        return;
      }

      setAnnotations(data.annotations);

      if (data.output !== undefined) {
        setOutput({
          kind: "success",
          text: data.output || "(empty output)",
        });
        return;
      }

      if (data.wasm !== undefined) {
        setOutput({ kind: "loading", text: "Running in browser\u2026" });
        const wasmBytes = b64ToBytes(data.wasm);
        try {
          const result = await runWasm(wasmBytes);
          let text = result.stdout;
          if (result.stderr) {
            if (text) text += "\n";
            text += `--- stderr ---\n${result.stderr}`;
          }
          if (result.exitCode !== 0) {
            if (text) text += "\n";
            text += `\nProcess exited with code ${result.exitCode}.`;
          }
          setOutput({
            kind: result.exitCode !== 0 ? "error" : "success",
            text: text || "(no output)",
          });
        } catch (e) {
          setOutput({
            kind: "error",
            text: `WASI error: ${(e as Error).message}`,
          });
        }
        return;
      }

      setOutput({
        kind: "error",
        text: "Unexpected response from server.",
      });
    } catch (e) {
      setOutput({
        kind: "error",
        text: `Request failed: ${(e as Error).message}`,
      });
    } finally {
      setIsCompiling(false);
    }
  }, [
    source,
    mode,
    opt,
    reuseAcrossCall,
    setAnnotations,
    setIsCompiling,
    setOutput,
    setOutputMode,
  ]);
}

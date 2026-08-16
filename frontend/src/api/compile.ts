import { z } from "zod";
import type { Mode, OptLevel } from "@/store/atoms";
import type { TokenReuseAnnotation } from "@/lib/source-types";

export interface CompileRequest {
  source: string;
  mode: Mode;
  opt: OptLevel;
  reuse_across_call: boolean;
}

const SourcePositionSchema = z.object({
  line: z.number().int().positive(),
  column: z.number().int().positive(),
});

const SourceSpanSchema = z.object({
  path: z.string(),
  start: SourcePositionSchema,
  end: SourcePositionSchema,
});

const TokenReuseAnnotationSchema: z.ZodType<TokenReuseAnnotation> = z.object({
  id: z.string(),
  package: z.string(),
  kind: z.enum(["reuse", "allocate"]),
  sources: z.array(SourceSpanSchema),
  sinks: z.array(SourceSpanSchema),
  strategy: z.string().optional(),
  reason: z.string().optional(),
  score: z.number().int().optional(),
  available_tokens: z.number().int().nonnegative(),
  compatible_tokens: z.number().int().nonnegative(),
  instances: z.array(z.string()),
  occurrences: z.number().int().positive(),
});

export const CompileResponseSchema = z.object({
  success: z.boolean(),
  output: z.string().optional(),
  wasm: z.string().optional(),
  error: z.string().optional(),
  annotations: z.array(TokenReuseAnnotationSchema).default([]),
});

export type CompileResponse = z.infer<typeof CompileResponseSchema>;

export async function compileCode(
  req: CompileRequest,
): Promise<CompileResponse> {
  const resp = await fetch("/api/compile", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(req),
  });

  if (!resp.ok) {
    throw new Error(`server error ${resp.status}: ${resp.statusText}`);
  }

  const data: unknown = await resp.json();
  return CompileResponseSchema.parse(data);
}

export function b64ToBytes(b64: string): Uint8Array {
  const binary = atob(b64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

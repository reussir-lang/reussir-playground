import { z } from "zod";

import type { LibrarySource } from "@/lib/source-types";

const LibrarySourceSchema: z.ZodType<LibrarySource> = z.object({
  package: z.enum(["core", "std"]),
  path: z.string(),
  content: z.string(),
});

const SourcesResponseSchema = z.object({
  files: z.array(LibrarySourceSchema),
});

export async function fetchLibrarySources(): Promise<LibrarySource[]> {
  const response = await fetch("/api/sources");
  if (!response.ok) {
    throw new Error(`server error ${response.status}: ${response.statusText}`);
  }
  return SourcesResponseSchema.parse(await response.json()).files;
}

import { useEffect } from "react";
import { useSetAtom } from "jotai";

import { fetchLibrarySources } from "@/api/sources";
import {
  librarySourcesAtom,
  librarySourcesErrorAtom,
} from "@/store/atoms";

let request: Promise<Awaited<ReturnType<typeof fetchLibrarySources>>> | null =
  null;

export function useLibrarySources() {
  const setSources = useSetAtom(librarySourcesAtom);
  const setError = useSetAtom(librarySourcesErrorAtom);

  useEffect(() => {
    let active = true;
    request ??= fetchLibrarySources();
    void request.then(
      (files) => {
        if (!active) return;
        setSources(files);
        setError(null);
      },
      (error: unknown) => {
        if (!active) return;
        setError(error instanceof Error ? error.message : String(error));
        request = null;
      },
    );
    return () => {
      active = false;
    };
  }, [setError, setSources]);
}

import { useEffect, useMemo, useState } from "react";
import { useAtom, useAtomValue, useSetAtom } from "jotai";
import {
  ChevronDown,
  ChevronRight,
  FileCode2,
  Folder,
  FolderOpen,
  PencilLine,
} from "lucide-react";

import type { LibrarySource } from "@/lib/source-types";
import {
  activeSourcePathAtom,
  librarySourcesAtom,
  librarySourcesErrorAtom,
  sourceRevealAtom,
  tokenReuseAnnotationsAtom,
} from "@/store/atoms";

interface TreeNode {
  name: string;
  key: string;
  source?: LibrarySource;
  children: TreeNode[];
}

function makeTree(files: LibrarySource[], packageName: "core" | "std") {
  const root: TreeNode = {
    name: packageName,
    key: packageName,
    children: [],
  };

  for (const source of files) {
    if (source.package !== packageName) continue;
    const segments = source.path.split("/").slice(2);
    let node = root;
    for (const [index, segment] of segments.entries()) {
      let child = node.children.find((candidate) => candidate.name === segment);
      if (!child) {
        child = {
          name: segment,
          key: `${node.key}/${segment}`,
          children: [],
        };
        node.children.push(child);
      }
      if (index === segments.length - 1) child.source = source;
      node = child;
    }
  }

  const sort = (node: TreeNode) => {
    node.children.sort((left, right) => {
      const leftFile = left.source !== undefined;
      const rightFile = right.source !== undefined;
      if (leftFile !== rightFile) return leftFile ? 1 : -1;
      return left.name.localeCompare(right.name);
    });
    node.children.forEach(sort);
  };
  sort(root);
  return root;
}

function TreeEntry({
  node,
  depth,
  expanded,
  toggle,
  select,
  activePath,
  annotationCounts,
}: {
  node: TreeNode;
  depth: number;
  expanded: Set<string>;
  toggle: (key: string) => void;
  select: (path: string) => void;
  activePath: string;
  annotationCounts: Map<string, number>;
}) {
  const isFile = node.source !== undefined;
  const isExpanded = expanded.has(node.key);
  const count = node.source
    ? (annotationCounts.get(node.source.path) ?? 0)
    : 0;

  return (
    <li>
      <button
        type="button"
        onClick={() =>
          isFile ? select(node.source!.path) : toggle(node.key)
        }
        className={`source-tree-row ${node.source?.path === activePath ? "source-tree-row-active" : ""}`}
        style={{ paddingLeft: `${8 + depth * 13}px` }}
        title={node.source?.path ?? node.name}
      >
        {isFile ? (
          <FileCode2 size={12} className="source-tree-file-icon" />
        ) : (
          <>
            {isExpanded ? <ChevronDown size={11} /> : <ChevronRight size={11} />}
            {isExpanded ? <FolderOpen size={12} /> : <Folder size={12} />}
          </>
        )}
        <span className="truncate">{node.name}</span>
        {count > 0 && <span className="source-tree-count">{count}</span>}
      </button>
      {!isFile && isExpanded && (
        <ul>
          {node.children.map((child) => (
            <TreeEntry
              key={child.key}
              node={child}
              depth={depth + 1}
              expanded={expanded}
              toggle={toggle}
              select={select}
              activePath={activePath}
              annotationCounts={annotationCounts}
            />
          ))}
        </ul>
      )}
    </li>
  );
}

export function SourceExplorer() {
  const files = useAtomValue(librarySourcesAtom);
  const error = useAtomValue(librarySourcesErrorAtom);
  const annotations = useAtomValue(tokenReuseAnnotationsAtom);
  const [activePath, setActivePath] = useAtom(activeSourcePathAtom);
  const setReveal = useSetAtom(sourceRevealAtom);
  const [expanded, setExpanded] = useState(
    () => new Set<string>(["core", "std"]),
  );

  const trees = useMemo(
    () => [makeTree(files, "core"), makeTree(files, "std")],
    [files],
  );
  const annotationCounts = useMemo(() => {
    const idsByPath = new Map<string, Set<string>>();
    for (const annotation of annotations) {
      if (annotation.kind !== "reuse") continue;
      for (const span of [...annotation.sources, ...annotation.sinks]) {
        const ids = idsByPath.get(span.path) ?? new Set<string>();
        ids.add(annotation.id);
        idsByPath.set(span.path, ids);
      }
    }
    return new Map(
      [...idsByPath].map(([path, ids]) => [path, ids.size] as const),
    );
  }, [annotations]);

  useEffect(() => {
    if (activePath === "main.rr") return;
    const segments = activePath.split("/");
    const keys = [segments[0]!];
    for (let index = 2; index < segments.length - 1; index += 1) {
      keys.push(`${segments[0]}/${segments.slice(2, index + 1).join("/")}`);
    }
    setExpanded((current) => {
      const next = new Set(current);
      keys.forEach((key) => next.add(key));
      return next;
    });
  }, [activePath]);

  const select = (path: string) => {
    setActivePath(path);
    const firstReuse = annotations
      .filter((annotation) => annotation.kind === "reuse")
      .flatMap((annotation) => [...annotation.sources, ...annotation.sinks])
      .find((span) => span.path === path);
    setReveal(
      firstReuse
        ? {
            path,
            line: firstReuse.start.line,
            column: firstReuse.start.column,
          }
        : null,
    );
  };
  const toggle = (key: string) => {
    setExpanded((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  return (
    <nav className="source-tree" aria-label="Reussir sources">
      <button
        type="button"
        onClick={() => select("main.rr")}
        className={`source-tree-row source-tree-main ${activePath === "main.rr" ? "source-tree-row-active" : ""}`}
        title="Editable playground source"
      >
        <PencilLine size={12} className="text-accent" />
        <span className="truncate">main.rr</span>
        {(annotationCounts.get("main.rr") ?? 0) > 0 && (
          <span className="source-tree-count">
            {annotationCounts.get("main.rr")}
          </span>
        )}
      </button>

      {files.length === 0 ? (
        <p className="px-2 py-3 text-[10px] leading-relaxed text-text-secondary">
          {error ? `Sources unavailable: ${error}` : "Loading core/std sources…"}
        </p>
      ) : (
        <ul className="mt-1">
          {trees.map((tree) => (
            <TreeEntry
              key={tree.key}
              node={tree}
              depth={0}
              expanded={expanded}
              toggle={toggle}
              select={select}
              activePath={activePath}
              annotationCounts={annotationCounts}
            />
          ))}
        </ul>
      )}
    </nav>
  );
}

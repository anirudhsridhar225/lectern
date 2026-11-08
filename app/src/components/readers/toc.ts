export interface TocItem {
  id: string;
  label: string;
  children: TocItem[];
}

/** Depth-first flatten. */
export function flattenToc(items: TocItem[], out: TocItem[] = []): TocItem[] {
  for (const it of items) {
    out.push(it);
    flattenToc(it.children, out);
  }
  return out;
}

/** Debounce with flush(), used for progress saving. */
export function debounced<A extends unknown[]>(fn: (...a: A) => unknown, ms: number) {
  let t: ReturnType<typeof setTimeout> | undefined;
  let last: A | null = null;
  const run = () => {
    t = undefined;
    const a = last;
    last = null;
    return a ? fn(...a) : undefined;
  };
  return {
    call(...a: A) {
      last = a;
      if (t) clearTimeout(t);
      t = setTimeout(run, ms);
    },
    flush() {
      if (t) clearTimeout(t);
      return run();
    },
    cancel() {
      if (t) clearTimeout(t);
      t = undefined;
      last = null;
    },
  };
}

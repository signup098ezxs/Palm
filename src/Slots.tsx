import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { shownList } from "./ui";
import type { Listed } from "./api";

/** How far beyond the window entries are built already, so scrolling meets no empty places. */
const AHEAD = "900px 0px";

type Watch = { eye: IntersectionObserver; told: Map<Element, (on: boolean) => void>; near: Set<number> };
/** What the entries of one view take up at one width of the list. Kept, so Back lands on the very same spot. */
type Heights = { width: number; usual: number; each: Map<string, number> };
const heights: Record<string, Heights> = {};

type Shared = { /** Only once the list is on the page: it watches the area the list scrolls in. */ watch: (el: Element) => Watch; high: Heights };

function Slot({ i, id, shared, children }: { i: number; id: string; shared: Shared; children: () => ReactNode }) {
  const [on, setOn] = useState(i >= shownList.from && i <= shownList.to);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = box.current!;
    const { eye, told, near } = shared.watch(el);
    told.set(el, (now) => {
      // Before it goes, what it takes up is noted: entries differ a little in height.
      if (!now && el.firstElementChild) shared.high.each.set(id, el.offsetHeight);
      if (now) near.add(i);
      else near.delete(i);
      setOn(now);
    });
    eye.observe(el);
    return () => {
      eye.unobserve(el);
      told.delete(el);
      near.delete(i);
    };
  }, [i, id, shared]);
  return (
    <div ref={box} className="place" style={on ? undefined : { height: shared.high.each.get(id) ?? "var(--slot)" }}>
      {on && children()}
    </div>
  );
}

/** A long list of mods of which only those near the window are built. The others hold their place, so the
 * scroll bar and Back stay right. With a thousand mods this is what keeps the page quick. */
export function Slots({ mods, className, children }: { mods: Listed[]; className: string; children: (m: Listed) => ReactNode }) {
  const list = useRef<HTMLDivElement>(null);
  const watch = useRef<Watch | null>(null);
  const [shared] = useState<Shared>(() => ({
    high: (heights[className] ??= { width: 0, usual: 0, each: new Map() }),
    watch: (el) => {
      if (watch.current) return watch.current;
      const told: Watch["told"] = new Map();
      const near: Watch["near"] = new Set();
      const eye = new IntersectionObserver(
        (seen) => {
          for (const e of seen) told.get(e.target)?.(e.isIntersecting);
          if (near.size) [shownList.from, shownList.to] = [Math.min(...near), Math.max(...near)];
        },
        { root: el.closest("main"), rootMargin: AHEAD },
      );
      return (watch.current = { eye, told, near });
    },
  }));
  useEffect(() => () => {
    watch.current?.eye.disconnect();
    watch.current = null;
  }, []);
  // An entry's height follows from the width of the list, so a built one says what the others take up.
  useLayoutEffect(() => {
    const el = list.current!;
    const { high } = shared;
    const fit = () => {
      if (el.offsetWidth !== high.width || !high.usual) {
        const one = [...el.children].find((c) => c.firstElementChild) as HTMLElement | undefined;
        Object.assign(high, { width: el.offsetWidth, usual: one?.offsetHeight ?? 0 });
        high.each.clear();
        for (const c of el.children) if (!c.firstElementChild) (c as HTMLElement).style.height = "var(--slot)";
      }
      el.style.setProperty("--slot", `${high.usual || 300}px`);
    };
    fit();
    const size = new ResizeObserver(fit);
    size.observe(el);
    return () => size.disconnect();
  }, [shared]);
  return (
    <div ref={list} className={className}>
      {mods.map((m, i) => (
        <Slot key={m.uid} i={i} id={m.uid} shared={shared}>
          {() => children(m)}
        </Slot>
      ))}
    </div>
  );
}

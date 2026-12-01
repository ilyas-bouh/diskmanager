// Squarified treemap (Bruls, Huizing & van Wijk, 2000).
//
// Squarified rather than slice-and-dice because it keeps tiles close to
// square, so small items stay clickable and sizes are easier to compare.
// Rendered as positioned <div>s instead of canvas: a few hundred tiles is
// cheap for the DOM, and we get hover, focus and text layout for free.

import { h, clear } from "../dom";
import { bytes, percent } from "../format";

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface TreemapItem {
  key: string;
  size: number;
  label: string;
  /** Dimmed, non-interactive tiles (e.g. the "N more items" bucket). */
  muted?: boolean;
  /** Folder tiles get a palette colour and can be clicked to drill in. */
  drillable: boolean;
}

export type Placed<T> = T & Rect;

function worst(areas: number[], side: number): number {
  let sum = 0;
  let max = 0;
  let min = Infinity;
  for (const a of areas) {
    sum += a;
    if (a > max) max = a;
    if (a < min) min = a;
  }
  const s2 = sum * sum;
  const side2 = side * side;
  return Math.max((side2 * max) / s2, s2 / (side2 * min));
}

/** Items must be sorted by size, descending. Zero-size items are dropped. */
export function squarify<T extends { size: number }>(items: T[], bounds: Rect): Placed<T>[] {
  const visible = items.filter((i) => i.size > 0);
  const total = visible.reduce((s, i) => s + i.size, 0);
  if (total === 0 || bounds.w <= 0 || bounds.h <= 0) return [];

  const scale = (bounds.w * bounds.h) / total;
  const out: Placed<T>[] = [];
  const free: Rect = { ...bounds };
  let row: T[] = [];
  let rowAreas: number[] = [];

  const flush = (): void => {
    const rowArea = rowAreas.reduce((s, a) => s + a, 0);
    if (rowArea <= 0) return;
    if (free.w >= free.h) {
      // Lay the row out as a column along the left edge.
      const colW = rowArea / free.h;
      let y = free.y;
      row.forEach((item, i) => {
        const hgt = (rowAreas[i] ?? 0) / colW;
        out.push({ ...item, x: free.x, y, w: colW, h: hgt });
        y += hgt;
      });
      free.x += colW;
      free.w -= colW;
    } else {
      const rowH = rowArea / free.w;
      let x = free.x;
      row.forEach((item, i) => {
        const wid = (rowAreas[i] ?? 0) / rowH;
        out.push({ ...item, x, y: free.y, w: wid, h: rowH });
        x += wid;
      });
      free.y += rowH;
      free.h -= rowH;
    }
    row = [];
    rowAreas = [];
  };

  for (const item of visible) {
    const area = item.size * scale;
    const side = Math.min(free.w, free.h);
    if (rowAreas.length === 0 || worst([...rowAreas, area], side) <= worst(rowAreas, side)) {
      row.push(item);
      rowAreas.push(area);
    } else {
      flush();
      row.push(item);
      rowAreas.push(area);
    }
  }
  flush();
  return out;
}

export interface TreemapOptions {
  onOpen: (key: string) => void;
  onHover?: (key: string | null) => void;
}

const PALETTE_SIZE = 8;

export class Treemap {
  private items: TreemapItem[] = [];
  private total = 0;
  private readonly observer: ResizeObserver;
  private frame = 0;

  constructor(
    private readonly host: HTMLElement,
    private readonly opts: TreemapOptions,
  ) {
    host.classList.add("treemap");
    host.setAttribute("role", "list");
    // Layout depends on the host's size, so re-run it whenever the panel is
    // resized; coalesced to one layout per animation frame.
    this.observer = new ResizeObserver(() => this.schedule());
    this.observer.observe(host);
  }

  set(items: TreemapItem[], total: number): void {
    this.items = items;
    this.total = total;
    this.schedule();
  }

  destroy(): void {
    this.observer.disconnect();
    cancelAnimationFrame(this.frame);
  }

  private schedule(): void {
    cancelAnimationFrame(this.frame);
    this.frame = requestAnimationFrame(() => this.render());
  }

  private render(): void {
    const { clientWidth: w, clientHeight: hgt } = this.host;
    clear(this.host);
    if (this.items.length === 0) {
      this.host.append(h("div", { class: "treemap-empty", text: "Nothing to show here" }));
      return;
    }
    const placed = squarify(this.items, { x: 0, y: 0, w, h: hgt });
    let colour = 0;
    for (const p of placed) {
      if (p.w < 1 || p.h < 1) continue;
      const tone = p.muted ? "muted" : p.drillable ? `c${colour++ % PALETTE_SIZE}` : "file";
      const tile = h(
        p.drillable ? "button" : "div",
        {
          class: `tile tile-${tone}`,
          role: "listitem",
          title: `${p.label}\n${bytes(p.size)} · ${percent(p.size, this.total)}`,
          style: `left:${p.x}px;top:${p.y}px;width:${p.w}px;height:${p.h}px`,
          type: p.drillable ? "button" : undefined,
        },
        // Only label tiles that can actually fit a readable line of text.
        p.w > 64 && p.h > 34
          ? h("span", { class: "tile-label" }, h("strong", { text: p.label }), h("small", { text: bytes(p.size) }))
          : null,
      );
      if (p.drillable && !p.muted) tile.addEventListener("click", () => this.opts.onOpen(p.key));
      if (this.opts.onHover) {
        tile.addEventListener("mouseenter", () => this.opts.onHover?.(p.key));
        tile.addEventListener("mouseleave", () => this.opts.onHover?.(null));
      }
      this.host.append(tile);
    }
  }
}

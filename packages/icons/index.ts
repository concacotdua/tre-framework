import glyphs from "./glyphs.json" with { type: "json" };

export interface IconDef {
  readonly viewBox?: string;
  readonly body: string;
}

export type IconRegistry = Record<string, IconDef>;

export const BUILTIN_ICONS = Object.fromEntries(
  Object.entries(glyphs).map(([name, shapes]) => [name, {
    body: shapes.map((shape) => {
      const attrs = Object.entries(shape.attrs).map(([key, value]) =>
        ` ${key}="${escapeAttr(String(value))}"`).join("");
      return `<${shape.tag}${attrs}/>`;
    }).join(""),
  }]),
) as Readonly<Record<keyof typeof glyphs, IconDef>>;

export type BuiltinIconName = keyof typeof BUILTIN_ICONS;

export interface IconProps {
  name: BuiltinIconName;
  size?: number;
  label?: string;
  className?: string;
}

/** Tre compiles this component to a sprite reference before serving the route. */
export function Icon(_props: IconProps): never {
  throw new Error("@tre/icons Icon requires the Tre TSX compiler");
}

export interface RenderIconOptions {
  size?: number;
  className?: string;
  label?: string;
  sprite?: boolean;
}

function escapeAttr(value: string): string {
  return value.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
}

export function defineIcons<T extends IconRegistry>(custom: T = {} as T) {
  const registry: IconRegistry = { ...BUILTIN_ICONS, ...custom };
  type Name = BuiltinIconName | keyof T;

  function renderIcon(name: Name, options: RenderIconOptions = {}): string {
    const key = String(name);
    const def = registry[key];
    if (!def) {
      throw new Error(`Unknown Tre icon: "${key}"`);
    }
    const size = options.size ?? 18;
    const viewBox = def.viewBox ?? "0 0 24 24";
    const cls = options.className ? ` class="${escapeAttr(options.className)}"` : "";
    const a11y = options.label
      ? ` role="img" aria-label="${escapeAttr(options.label)}"`
      : ' aria-hidden="true"';
    const inner = options.sprite
      ? `<use href="#tre-icon-${escapeAttr(key)}"/>`
      : def.body;
    return `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="${escapeAttr(viewBox)}" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"${cls}${a11y}>${inner}</svg>`;
  }

  function renderSprite(used: readonly Name[]): string {
    const unique = Array.from(new Set(used.map(String)));
    const symbols = unique
      .filter((key) => key in registry)
      .map((key) => {
        const def = registry[key];
        const viewBox = def.viewBox ?? "0 0 24 24";
        return `<symbol id="tre-icon-${escapeAttr(key)}" viewBox="${escapeAttr(viewBox)}">${def.body}</symbol>`;
      })
      .join("");
    return `<svg xmlns="http://www.w3.org/2000/svg" style="display:none" aria-hidden="true">${symbols}</svg>`;
  }

  return { registry, renderIcon, renderSprite };
}

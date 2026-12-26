export interface ParamCodec<T> {
  readonly defaultValue: T;
  parse(raw: string | string[] | null): T;
  serialize(value: T): string | string[] | null;
  isDefault(value: T): boolean;
}

export type ParamSchema = Record<string, ParamCodec<any>>;

export type InferParams<S extends ParamSchema> = {
  [K in keyof S]: S[K] extends ParamCodec<infer T> ? T : never;
};

export interface IntOptions {
  min?: number;
  max?: number;
}

export function string(defaultValue = "", options?: { trim?: boolean; maxLength?: number }): ParamCodec<string> {
  const trim = options?.trim ?? true;
  const maxLength = options?.maxLength;
  return {
    defaultValue,
    parse(raw) {
      const first = Array.isArray(raw) ? raw[0] : raw;
      if (first == null) return defaultValue;
      let next = trim ? first.trim() : first;
      if (maxLength !== undefined && next.length > maxLength) {
        next = next.slice(0, maxLength);
      }
      return next;
    },
    serialize(value) {
      return value === defaultValue ? null : value;
    },
    isDefault(value) {
      return value === defaultValue;
    },
  };
}

export function int(defaultValue: number, options?: IntOptions): ParamCodec<number> {
  const min = options?.min;
  const max = options?.max;
  return {
    defaultValue,
    parse(raw) {
      const first = Array.isArray(raw) ? raw[0] : raw;
      if (first == null || first.trim() === "") return defaultValue;
      const n = Number(first);
      if (!Number.isInteger(n)) return defaultValue;
      if (min !== undefined && n < min) return min;
      if (max !== undefined && n > max) return max;
      return n;
    },
    serialize(value) {
      return value === defaultValue ? null : String(value);
    },
    isDefault(value) {
      return value === defaultValue;
    },
  };
}

export function bool(defaultValue = false): ParamCodec<boolean> {
  return {
    defaultValue,
    parse(raw) {
      const first = (Array.isArray(raw) ? raw[0] : raw)?.trim().toLowerCase();
      if (first == null || first === "") return defaultValue;
      if (first === "1" || first === "true" || first === "yes" || first === "on") return true;
      if (first === "0" || first === "false" || first === "no" || first === "off") return false;
      return defaultValue;
    },
    serialize(value) {
      if (value === defaultValue) return null;
      return value ? "1" : "0";
    },
    isDefault(value) {
      return value === defaultValue;
    },
  };
}

export function oneOf<const T extends readonly [string, ...string[]]>(
  allowed: T,
  defaultValue: T[number] = allowed[0],
): ParamCodec<T[number]> {
  const set = new Set<string>(allowed);
  return {
    defaultValue,
    parse(raw) {
      const first = Array.isArray(raw) ? raw[0] : raw;
      if (first != null && set.has(first)) return first as T[number];
      return defaultValue;
    },
    serialize(value) {
      return value === defaultValue ? null : value;
    },
    isDefault(value) {
      return value === defaultValue;
    },
  };
}

export function list(options?: { maxItems?: number }): ParamCodec<string[]> {
  const maxItems = options?.maxItems;
  return {
    defaultValue: [],
    parse(raw) {
      if (raw == null) return [];
      const arr = (Array.isArray(raw) ? raw : [raw])
        .map((item) => item.trim())
        .filter(Boolean);
      const unique = Array.from(new Set(arr));
      return maxItems !== undefined ? unique.slice(0, maxItems) : unique;
    },
    serialize(value) {
      return value.length === 0 ? null : value;
    },
    isDefault(value) {
      return value.length === 0;
    },
  };
}

type QueryEntry = readonly [string, string];
export type ParamInput = URL | URLSearchParams | string | readonly QueryEntry[] |
  Record<string, string | string[] | undefined>;

function toEntries(input: ParamInput): readonly QueryEntry[] {
  if (Array.isArray(input)) return input;
  if (typeof URL !== "undefined" && input instanceof URL) return [...input.searchParams];
  if (typeof URLSearchParams !== "undefined" && input instanceof URLSearchParams) return [...input];
  if (typeof input === "string") {
    const qIndex = input.indexOf("?");
    const query = qIndex >= 0 ? input.slice(qIndex + 1) : input;
    return [...new URLSearchParams(query.split("#", 1)[0])];
  }
  return Object.entries(input).flatMap(([key, value]) =>
    value === undefined ? [] : Array.isArray(value)
      ? value.map((entry): QueryEntry => [key, entry])
      : [[key, value] as const]);
}

function encode(value: string): string {
  const clean = value.replace(/[\uD800-\uDBFF][\uDC00-\uDFFF]|[\uD800-\uDFFF]/g,
    (char) => char.length === 2 ? char : "\uFFFD");
  return encodeURIComponent(clean).replace(/%20/g, "+").replace(/[!'()~]/g,
    (char) => "%" + char.charCodeAt(0).toString(16).toUpperCase());
}

export function defineParams<S extends ParamSchema>(schema: S) {
  type Values = InferParams<S>;

  function parse(input: ParamInput): Values {
    const groups = new Map<string, string[]>();
    for (const [key, value] of toEntries(input)) {
      const group = groups.get(key);
      if (group) group.push(value);
      else groups.set(key, [value]);
    }
    const out: Record<string, unknown> = {};
    for (const [key, codec] of Object.entries(schema)) {
      const all = groups.get(key) ?? [];
      const raw = all.length === 0 ? null : all.length === 1 ? all[0] : all;
      Object.defineProperty(out, key, { value: codec.parse(raw), enumerable: true, writable: true, configurable: true });
    }
    return out as Values;
  }

  function queryEntries(values: Partial<Values>): Array<[string, string]> {
    const entries: Array<[string, string]> = [];
    for (const [key, codec] of Object.entries(schema)) {
      const value = Object.hasOwn(values, key) ? (values as Record<string, unknown>)[key] : codec.defaultValue;
      if (value === undefined) continue;
      const candidate = codec.serialize(value);
      if (candidate === null) continue;
      const normalized = codec.parse(candidate);
      if (codec.isDefault(normalized)) continue;
      const serialized = codec.serialize(normalized);
      if (serialized === null) continue;
      for (const item of Array.isArray(serialized) ? serialized : [serialized]) entries.push([key, item]);
    }
    return entries;
  }

  function toQuery(values: Partial<Values>): URLSearchParams {
    return new URLSearchParams(queryEntries(values));
  }

  function href(basePath: string, current: Values, patch: Partial<Values> = {}): string {
    const merged = { ...current, ...patch };
    const qs = queryEntries(merged).map(([key, value]) => `${encode(key)}=${encode(value)}`).join("&");
    return qs ? `${basePath}?${qs}` : basePath;
  }

  function hiddenFields(
    current: Values,
    omit: readonly (keyof S)[] = [],
  ): Array<{ name: string; value: string }> {
    const omitSet = new Set<string>(omit as readonly string[]);
    const fields: Array<{ name: string; value: string }> = [];
    for (const [name, value] of queryEntries(current)) {
      if (!omitSet.has(name)) fields.push({ name, value });
    }
    return fields;
  }

  return { schema, parse, toQuery, href, hiddenFields };
}

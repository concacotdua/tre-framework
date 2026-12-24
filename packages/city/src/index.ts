import { createSignal, type Signal } from "../../core/src/index.ts";

export interface ProblemJson {
  type?: string;
  status: number;
  code: string;
  title: string;
  detail: string;
  fix?: string;
  request_id?: string;
  field_errors?: Record<string, string>;
}

export class TreHttpError extends Error {
  constructor(public readonly problem: ProblemJson) {
    super(`[${problem.code}] ${problem.title}: ${problem.detail}`);
  }
}

export function useSignal<T>(initial: T): Signal<T> {
  return createSignal(initial);
}

export function signal<T>(initial: T): Signal<T> {
  return createSignal(initial);
}

export function live<T = string>(_topic: string, initial?: T): Signal<T> {
  return createSignal(initial as T);
}

export interface GiongPgClient {
  query<Row = Record<string, unknown>>(sql: string, params?: unknown[]): Promise<Row[]>;
  queryOne<Row = Record<string, unknown>>(sql: string, params?: unknown[]): Promise<Row | null>;
  execute(sql: string, params?: unknown[]): Promise<{ rowsAffected: number }>;
}

export interface GiongCtx {
  path: string;
  route: string;
  params: Record<string, string>;
  query: Record<string, string>;
  fields?: Record<string, string>;
  form: {
    text(key: string, opts?: { min?: number; max?: number; trim?: boolean }): string;
    all(): Record<string, string>;
  };
  pg: GiongPgClient;
  live: { publish(topic: string, value: unknown): Promise<boolean> };
  redirect(url: string, status?: number): { redirect: string; status: number };
  json<T>(data: T, status?: number): { __treJson: T; status: number };
  fail(status: number, error: string): { status: number; error: string };
}

export type PropsOf<F extends (...args: never[]) => unknown> = Awaited<ReturnType<F>>;

export function tool<TInput = Record<string, unknown>, TOut = unknown>(
  name: string,
  spec: {
    description?: string;
    schema?: Record<string, unknown>;
    parameters?: Record<string, unknown>;
    inputSchema?: Record<string, unknown>;
    input?: TInput;
    run: (ctx: GiongCtx, input: TInput) => Promise<TOut> | TOut;
  },
) {
  return { name, ...spec };
}

export function component$<P extends object>(fn: (props: P) => unknown): (props: P) => unknown {
  return fn;
}

export function $<T extends (...args: never[]) => unknown>(fn: T): T {
  return fn;
}

export function wasm$<T extends (...args: never[]) => unknown>(fn: T): T {
  return fn;
}

export async function treActionFetch<T = unknown>(
  url: string,
  payload: Record<string, unknown>,
  fetcher: typeof fetch = fetch,
): Promise<T> {
  const res = await fetcher(url, {
    method: "POST",
    headers: {
      "content-type": "application/json",
      "x-tre-rpc": "1",
    },
    body: JSON.stringify(payload),
  });
  const data = (await res.json()) as ProblemJson | T;
  if (!res.ok) {
    throw new TreHttpError(data as ProblemJson);
  }
  return data as T;
}

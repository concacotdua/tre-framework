/// <reference lib="es2022" />
/// <reference lib="dom" />

declare namespace JSX {
  type Element = unknown;

  interface ElementChildrenAttribute {
    children: {};
  }

  interface IntrinsicAttributes {
    key?: string | number;
  }

  interface HTMLAttributes extends IntrinsicAttributes {
    id?: string;
    class?: string;
    style?: string;
    title?: string;
    role?: string;
    tabindex?: number | string;
    hidden?: boolean;
    dir?: "ltr" | "rtl" | "auto";
    lang?: string;
    slot?: string;
    "tre:nav"?: boolean;
    "tre:enhance"?: boolean;
    children?: unknown;
    [attr: `aria-${string}`]: string | number | boolean | undefined;
    [attr: `data-${string}`]: string | number | boolean | undefined;
    [attr: `tre:${string}`]: string | number | boolean | undefined;
    [attr: string]: unknown;
  }

  interface IntrinsicElements {
    [elemName: string]: HTMLAttributes;
  }
}

declare function Slot(props?: { name?: string; children?: unknown }): JSX.Element;

declare module "*.css" {}

declare module "@tre/ui" {
  export function AppShell(props: { id: string; children?: unknown }): JSX.Element;
  export function Navigation(props: { label: string; children?: unknown }): JSX.Element;
  export function Button(props: {
    type?: "button" | "submit" | "reset";
    variant?: "primary" | "secondary" | "outline" | "ghost" | "danger" | (string & {});
    disabled?: boolean;
    children?: unknown;
  }): JSX.Element;
  export function Field(props: {
    id?: string;
    label: string;
    name?: string;
    required?: boolean;
    maxLength?: number;
    value?: string;
    as?: "input" | "textarea";
    rows?: number;
    placeholder?: string;
    preserveDraft?: boolean;
    children?: unknown;
  }): JSX.Element;
  export function Input(props: {
    id: string;
    name: string;
    placeholder?: string;
    required?: boolean;
    maxLength?: number;
    describedBy?: string;
    invalid?: "true" | "false";
    value?: string;
  }): JSX.Element;
  export function Textarea(props: {
    id: string;
    name: string;
    placeholder?: string;
    required?: boolean;
    maxLength?: number;
    describedBy?: string;
    invalid?: "true" | "false";
    rows?: number;
    value?: string;
  }): JSX.Element;
  export function Card(props: {
    labelledBy?: string;
    title?: string;
    children?: unknown;
  }): JSX.Element;
  export function DataTable(props: { caption: string; children?: unknown }): JSX.Element;
  export function Dialog(props: {
    id: string;
    title: string;
    closeLabel: string;
    open?: boolean;
    children?: unknown;
  }): JSX.Element;
  export function Popover(props: {
    id: string;
    label: string;
    children?: unknown;
  }): JSX.Element;
  export function Tabs(props: { label: string; children?: unknown }): JSX.Element;
  export function Tab(props: {
    href: string;
    current?: boolean;
    children?: unknown;
  }): JSX.Element;
  export function Toast(props: {
    message?: string;
    closeLabel?: string;
    duration?: number;
  }): JSX.Element;
  export function ConfirmAction(props: {
    href: string;
    dialogId: string;
    children?: unknown;
  }): JSX.Element;
  export function SmartForm(props: {
    action: string;
    labelledBy: string;
    children?: unknown;
  }): JSX.Element;
  export function Form(props: {
    action?: string;
    id?: string;
    formKey?: string | number;
    labelledBy?: string;
    label?: string;
    native?: boolean;
    children?: unknown;
  }): JSX.Element;
}

declare module "@tre/live" {
  export interface LiveDeltaResult {
    topic: string;
    seq: number;
    value: unknown;
  }

  export function decodeLiveDeltaPayload(dataLine: string): LiveDeltaResult;

  export class LiveSignalRegistry {
    getOrCreate(topic: string, initial?: unknown): unknown;
    applyDeltaPayload(dataLine: string): LiveDeltaResult;
    connect(topics: readonly string[], url?: string): () => void;
  }

  export function LiveRegion(props: {
    id: string;
    topic: string;
    fallbackRefresh?: number;
    children?: unknown;
  }): JSX.Element;
}

declare module "@tre/params" {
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

  export type ParamInput =
    | URL
    | URLSearchParams
    | string
    | readonly (readonly [string, string])[]
    | Record<string, string | string[] | undefined>;

  export function string(
    defaultValue?: string,
    options?: { trim?: boolean; maxLength?: number },
  ): ParamCodec<string>;
  export function int(defaultValue: number, options?: IntOptions): ParamCodec<number>;
  export function bool(defaultValue?: boolean): ParamCodec<boolean>;
  export function oneOf<const T extends readonly [string, ...string[]]>(
    allowed: T,
    defaultValue?: T[number],
  ): ParamCodec<T[number]>;
  export function list(options?: { maxItems?: number }): ParamCodec<string[]>;
  export function defineParams<S extends ParamSchema>(schema: S): {
    schema: S;
    parse(input: ParamInput): InferParams<S>;
    toQuery(values: Partial<InferParams<S>>): URLSearchParams;
    href(
      basePath: string,
      current: InferParams<S>,
      patch?: Partial<InferParams<S>>,
    ): string;
    hiddenFields(
      current: InferParams<S>,
      omit?: readonly (keyof S)[],
    ): Array<{ name: string; value: string }>;
  };
}

declare module "@tre/icons" {
  export interface IconDef {
    readonly viewBox?: string;
    readonly body: string;
  }

  export type IconRegistry = Record<string, IconDef>;

  export type BuiltinIconName =
    | "search"
    | "plus"
    | "x"
    | "check"
    | "chevron-right"
    | "arrow-up-right"
    | "trash"
    | "copy"
    | "menu"
    | "lock"
    | "bolt";

  export function Icon(props: {
    name: BuiltinIconName;
    size?: number;
    label?: string;
    className?: string;
  }): JSX.Element;

  export const BUILTIN_ICONS: Readonly<Record<BuiltinIconName, IconDef>>;

  export interface RenderIconOptions {
    size?: number;
    className?: string;
    label?: string;
    sprite?: boolean;
  }

  export function defineIcons<T extends IconRegistry>(custom?: T): {
    registry: IconRegistry;
    renderIcon(name: BuiltinIconName | keyof T, options?: RenderIconOptions): string;
    renderSprite(used: readonly (BuiltinIconName | keyof T)[]): string;
  };
}

declare module "@tre/auth" {
  export type SessionPolicy = "login" | "required" | "logout";

  export interface SessionContext {
    user: { id: string };
  }

  export interface SessionOptions {
    secret: string;
    cookieName?: string;
    maxAgeSeconds?: number;
    secure?: boolean;
    sameSite?: "Lax" | "Strict" | "None";
    path?: string;
  }

  export function createSessionCodec<T extends Record<string, unknown>>(
    options: SessionOptions,
  ): {
    sign(payload: T, nowSeconds?: number): Promise<string>;
    verify(token: string | null | undefined, nowSeconds?: number): Promise<T | null>;
    setCookie(token: string): string;
    clearCookie(): string;
    readCookie(cookieHeader: string | null | undefined): string | null;
  };
}

declare module "@tre/motion" {}
declare module "@tre/motion/motion.css" {}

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
export declare function string(defaultValue?: string, options?: {
    trim?: boolean;
    maxLength?: number;
}): ParamCodec<string>;
export declare function int(defaultValue: number, options?: IntOptions): ParamCodec<number>;
export declare function bool(defaultValue?: boolean): ParamCodec<boolean>;
export declare function oneOf<const T extends readonly [string, ...string[]]>(allowed: T, defaultValue?: T[number]): ParamCodec<T[number]>;
export declare function list(options?: {
    maxItems?: number;
}): ParamCodec<string[]>;
type QueryEntry = readonly [string, string];
export type ParamInput = URL | URLSearchParams | string | readonly QueryEntry[] | Record<string, string | string[] | undefined>;
export declare function defineParams<S extends ParamSchema>(schema: S): {
    schema: S;
    parse: (input: ParamInput) => InferParams<S>;
    toQuery: (values: Partial<InferParams<S>>) => URLSearchParams;
    href: (basePath: string, current: InferParams<S>, patch?: Partial<InferParams<S>>) => string;
    hiddenFields: (current: InferParams<S>, omit?: readonly (keyof S)[]) => Array<{
        name: string;
        value: string;
    }>;
};
export {};

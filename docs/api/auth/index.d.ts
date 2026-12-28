/** Opt in to the built-in database session for a page route. */
export type SessionPolicy = "login" | "required" | "logout";
/** Request context on a route exporting session = "required". */
export interface SessionContext {
    user: {
        id: string;
    };
}
export interface SessionOptions {
    secret: string;
    cookieName?: string;
    maxAgeSeconds?: number;
    secure?: boolean;
    sameSite?: "Lax" | "Strict" | "None";
    path?: string;
}
export declare function createSessionCodec<T extends Record<string, unknown>>(options: SessionOptions): {
    cookieName: string;
    sign: (payload: T, nowSeconds?: number) => Promise<string>;
    verify: (token: string | null | undefined, nowSeconds?: number) => Promise<T | null>;
    parseCookieHeader: (header: string | null | undefined) => string | null;
    setCookieHeader: (payload: T) => Promise<string>;
    clearCookieHeader: () => string;
};
export declare function createCsrf(secret: string): {
    generate: (sessionId: string) => Promise<string>;
    verify: (sessionId: string, token: string | null | undefined) => Promise<boolean>;
};

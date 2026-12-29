import glyphs from "./glyphs.json";
export interface IconDef {
    readonly viewBox?: string;
    readonly body: string;
}
export type IconRegistry = Record<string, IconDef>;
export declare const BUILTIN_ICONS: Readonly<Record<keyof typeof glyphs, IconDef>>;
export type BuiltinIconName = keyof typeof BUILTIN_ICONS;
export interface IconProps {
    name: BuiltinIconName;
    size?: number;
    label?: string;
    className?: string;
}
/** Tre compiles this component to a sprite reference before serving the route. */
export declare function Icon(_props: IconProps): never;
export interface RenderIconOptions {
    size?: number;
    className?: string;
    label?: string;
    sprite?: boolean;
}
export declare function defineIcons<T extends IconRegistry>(custom?: T): {
    registry: IconRegistry;
    renderIcon: (name: "search" | "x" | "plus" | "check" | "chevron-right" | "arrow-up-right" | "trash" | "copy" | "menu" | "lock" | "bolt" | keyof T, options?: RenderIconOptions) => string;
    renderSprite: (used: readonly ("search" | "x" | "plus" | "check" | "chevron-right" | "arrow-up-right" | "trash" | "copy" | "menu" | "lock" | "bolt" | keyof T)[]) => string;
};

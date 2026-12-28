declare namespace JSX {
  type Element = unknown;
  interface IntrinsicElements {
    [element: string]: Record<string, unknown>;
  }
}

declare function Slot(props?: { name?: string; children?: unknown }): JSX.Element;
declare module "*.css" {}

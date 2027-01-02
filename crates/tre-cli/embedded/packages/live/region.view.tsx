// The Tre compiler recognizes this import and emits a LiveRegion operation.
export function LiveRegion(props: { id: string; topic: string; fallbackRefresh?: number; children?: unknown }) {
  return <section id={props.id}><Slot /></section>;
}

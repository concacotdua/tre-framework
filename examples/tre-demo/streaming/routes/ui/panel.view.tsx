import { PanelHeading } from "./heading.view.tsx";
import "./panel.css";

export function Panel(props: { title: string; headingId: string; children?: unknown }) {
  return (
    <section class="order-panel" aria-labelledby={props.headingId}>
      <PanelHeading title={props.title} id={props.headingId} />
      {props.children}
    </section>
  );
}

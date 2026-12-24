export function PanelHeading(props: { title: string; id: string }) {
  return <h2 id={props.id}>{props.title}</h2>;
}

export function Icon(props: { name: string; size?: number; label?: string; className?: string }) {
  return <svg aria-label={props.label} class={props.className} width={props.size} height={props.size}>
    <use href={props.name}></use>
  </svg>;
}
